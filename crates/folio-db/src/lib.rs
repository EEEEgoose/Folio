pub mod academic_repo;
pub mod error;
pub mod ledger_io;
pub mod migrations;
pub mod paths;
pub mod peripheral_repo;
pub mod seed;
pub mod sync_repo;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDate, Utc};
use folio_core::{
    decide_sync_action, map_writing_stage, normalize_issn, parse_quick_shorthand,
    CustomJournalInput, DeadlineType, GlobalSearchHit, Hlc, Idea, IdeaComment, Journal,
    JournalCatalogVersion, JournalLabIntelligence, JournalTip, LedgerStage, NavRoute,
    NewIdeaInput, NewResearchLogInput, NewTodoInput, QuickCaptureMode, ResearchLog,
    ScholarProfile, ScoreSummary, SearchEntityKind, SyncMutation, SyncOp, ThemeMode, Todo,
    TodoPriority, TodoStatus, TrashItem, UpdateIdeaInput, UpdateTodoInput, Visibility, Writing,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use uuid::Uuid;

pub use error::{DbError, DbResult};
pub use paths::{detect_cloud_synced_path, FolioPaths, APP_BUNDLE_ID};
pub use seed::{SeedReport, DEFAULT_CATALOG_ID, DEFAULT_LOCAL_USER_ID};
pub use sync_repo::{ApplyPullReport, AuditLogEntry};

/// 未来 14 天单日节点雷达条（用于今日工作台紧迫态势 Hero Bento）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyRadarSlot {
    pub date: String,
    pub day_label: String,
    pub official_count: usize,
    pub internal_count: usize,
}

/// 近 21 天单日科研活跃度单元（用于推进热力图）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityHeatCell {
    pub date: String,
    pub score: usize,
    pub level: u8, // 0..=4
    pub is_today: bool,
}

/// 今日工作台完整状态快照
#[derive(Debug, Clone)]
pub struct WorkbenchSnapshot {
    pub today: String,
    pub official_14d_count: usize,
    pub internal_14d_count: usize,
    pub within_3d_count: usize,
    pub overdue_count: usize,
    pub open_todo_count: usize,
    pub high_priority_open_count: usize,
    pub done_todo_count: usize,
    pub active_idea_count: usize,
    pub weekly_log_count: usize,
    pub weekly_word_delta: i32,
    pub streak_days: usize,
    pub rep_journal_count: usize,
    pub total_journal_count: usize,
    pub outbox_pending_count: usize,
    // 里程碑 2 核心科研四件套驾驶舱聚合指标
    pub project_count: usize,
    pub active_project_count: usize,
    pub writing_count: usize,
    pub in_review_writing_count: usize,
    pub total_writing_words: i32,
    pub wip_writings: Vec<Writing>,
    pub achievement_count: usize,
    pub score_summary: ScoreSummary,
    pub radar_14d: Vec<DailyRadarSlot>,
    pub heatmap_21d: Vec<ActivityHeatCell>,
    pub focus_todos: Vec<Todo>,
    pub all_todos: Vec<Todo>,
    pub nearest_deadlines: Vec<(Todo, i64)>, // (todo, days_left)
    pub recent_ideas: Vec<Idea>,
    pub recent_logs: Vec<ResearchLog>,
}

#[derive(Debug, Clone)]
pub enum QuickCaptureOutcome {
    Todo(Todo),
    Idea(Idea),
    ResearchLog(ResearchLog),
}

pub struct FolioDb {
    conn: Connection,
    hlc: std::cell::RefCell<Hlc>,
    user_id: String,
    cloud_actor_id: String,
    seed_report: SeedReport,
}

impl FolioDb {
    /// 打开或初始化标准本地目录（或指定覆盖目录）下的 `folio.db`
    pub fn open_with_paths(override_dir: Option<PathBuf>) -> DbResult<(Self, FolioPaths)> {
        let paths = FolioPaths::resolve(override_dir)?;
        let db = Self::open(&paths.db_path)?;
        Ok((db, paths))
    }

    /// 打开指定路径的 SQLite 数据库，自动运行迁移并幂等灌入 678 本校定期刊等种子数据
    pub fn open(db_path: &Path) -> DbResult<Self> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(db_path)?;
        Self::init_from_connection(conn)
    }

    /// 内存数据库（供高速单元测试使用）
    pub fn open_in_memory() -> DbResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_from_connection(conn)
    }

    fn init_from_connection(mut conn: Connection) -> DbResult<Self> {
        migrations::configure_connection(&conn)?;
        migrations::run_migrations(&mut conn)?;
        let seed_report = seed::ensure_seeded(&mut conn)?;
        let (cloud_actor_id, hlc_node_id) =
            sync_repo::ensure_device_sync_identity(&conn, DEFAULT_LOCAL_USER_ID)?;
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        let hlc = std::cell::RefCell::new(Hlc::new(now_ms, 0, hlc_node_id));
        Ok(Self {
            conn,
            hlc,
            user_id: DEFAULT_LOCAL_USER_ID.to_string(),
            cloud_actor_id,
            seed_report,
        })
    }

    pub fn seed_report(&self) -> &SeedReport {
        &self.seed_report
    }

    pub fn current_user_id(&self) -> &str {
        &self.user_id
    }

    /// 读取 SQLite WAL `PRAGMA data_version`（当外部 `--mcp-stdio` 或内嵌 HTTP MCP 进程提交写入时自动递增）
    pub fn sqlite_data_version(&self) -> i64 {
        self.conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub(crate) fn next_hlc(&self) -> String {
        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
        let next = self.hlc.borrow().tick(now_ms);
        let encoded = next.encode();
        *self.hlc.borrow_mut() = next;
        encoded
    }

    /// 显式重跑种子灌库（验证幂等性）
    pub fn reseed_idempotent(&mut self) -> DbResult<SeedReport> {
        let report = seed::ensure_seeded(&mut self.conn)?;
        self.seed_report = report.clone();
        Ok(report)
    }

    // ========================================================================
    // 学者档案与本地主题/协同偏好
    // ========================================================================

    pub fn scholar_profile(&self) -> DbResult<ScholarProfile> {
        self.conn
            .query_row(
                "SELECT id, email, name, role, is_system_admin, title, education, affiliation, research_interests
                 FROM users WHERE id = ?1",
                params![self.user_id],
                |row| {
                    Ok(ScholarProfile {
                        id: row.get(0)?,
                        email: row.get(1)?,
                        name: row.get(2)?,
                        role: row.get(3)?,
                        is_system_admin: row.get::<_, i64>(4)? != 0,
                        title: row.get(5)?,
                        education: row.get(6)?,
                        affiliation: row.get(7)?,
                        research_interests: row.get(8)?,
                    })
                },
            )
            .map_err(DbError::from)
    }

    pub fn update_scholar_profile(
        &self,
        name: &str,
        role: &str,
        title: &str,
        education: &str,
        affiliation: &str,
        research_interests: &str,
    ) -> DbResult<ScholarProfile> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("学者姓名不能为空".to_string()));
        }
        let clean_role = if role == "student" { "student" } else { "faculty" };
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE users
             SET name = ?1, role = ?2, title = ?3, education = ?4, affiliation = ?5, research_interests = ?6, updated_at = ?7
             WHERE id = ?8",
            params![
                clean_name,
                clean_role,
                title.trim(),
                education.trim(),
                affiliation.trim(),
                research_interests.trim(),
                now,
                self.user_id
            ],
        )?;
        self.scholar_profile()
    }

    pub fn theme_mode(&self) -> DbResult<ThemeMode> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT theme FROM user_preferences WHERE user_id = ?1",
                params![self.user_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|s| s.parse::<ThemeMode>().ok())
            .unwrap_or(ThemeMode::Light))
    }

    pub fn set_theme_mode(&self, mode: ThemeMode) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO user_preferences (user_id, theme, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(user_id) DO UPDATE SET theme = excluded.theme, updated_at = excluded.updated_at",
            params![self.user_id, mode.as_str(), now],
        )?;
        Ok(())
    }

    pub fn sync_worker_url(&self) -> DbResult<String> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT sync_worker_url FROM user_preferences WHERE user_id = ?1",
                params![self.user_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.unwrap_or_default())
    }

    pub fn set_sync_worker_url(&self, url: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE user_preferences SET sync_worker_url = ?1, updated_at = ?2 WHERE user_id = ?3",
            params![url.trim(), now, self.user_id],
        )?;
        Ok(())
    }

    // ========================================================================
    // 期刊目录（678 本校定 2025 目录 + 双语核心库 + 课题组选刊情报共建）
    // ========================================================================

    pub fn count_rep_journals(&self) -> DbResult<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM journals WHERE id LIKE 'rep2025-%'",
            [],
            |row| row.get(0),
        )?;
        Ok(n as usize)
    }

    pub fn count_all_journals(&self) -> DbResult<usize> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM journals", [], |row| row.get(0))?;
        Ok(n as usize)
    }

    pub fn catalog_version(&self) -> DbResult<JournalCatalogVersion> {
        self.conn.query_row(
            "SELECT id, version_code, name, effective_year, is_default, notes, groups_json, categories_json
             FROM journal_catalog_versions
             WHERE id = ?1",
            params![DEFAULT_CATALOG_ID],
            |row| {
                let groups_str: String = row.get(6)?;
                let cats_str: String = row.get(7)?;
                let groups = serde_json::from_str(&groups_str).unwrap_or_default();
                let categories = serde_json::from_str(&cats_str).unwrap_or_default();
                Ok(JournalCatalogVersion {
                    id: row.get(0)?,
                    version_code: row.get(1)?,
                    name: row.get(2)?,
                    effective_year: row.get(3)?,
                    is_default: row.get::<_, i64>(4)? != 0,
                    notes: row.get(5)?,
                    groups,
                    categories,
                })
            },
        ).map_err(DbError::from)
    }

    pub fn list_journals(&self) -> DbResult<Vec<Journal>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                j.id, j.catalog_version_id, j.catalog_seq, j.name, j.name_zh, j.language,
                j.issn, j.e_issn, j.publisher, j.jcr_quartile, j.cas_partition, j.official_url,
                j.tier, j.discipline_group_id, j.discipline_group_name, j.category_id,
                j.category_name, j.category_short, j.sub_discipline, j.cross_categories,
                j.region, j.flags, j.external_indexes, j.cnki_url, j.lab_intelligence,
                COALESCE(s.is_pinned, 0), j.updated_at
             FROM journals j
             LEFT JOIN user_entity_states s
               ON s.user_id = ?1 AND s.entity_type = 'journal' AND s.entity_id = j.id
             ORDER BY j.catalog_seq ASC",
        )?;

        let rows = stmt.query_map(params![self.user_id], Self::map_journal_row)?;
        let mut out = Vec::with_capacity(900);
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_journal(&self, journal_id: &str) -> DbResult<Journal> {
        self.conn
            .query_row(
                "SELECT
                    j.id, j.catalog_version_id, j.catalog_seq, j.name, j.name_zh, j.language,
                    j.issn, j.e_issn, j.publisher, j.jcr_quartile, j.cas_partition, j.official_url,
                    j.tier, j.discipline_group_id, j.discipline_group_name, j.category_id,
                    j.category_name, j.category_short, j.sub_discipline, j.cross_categories,
                    j.region, j.flags, j.external_indexes, j.cnki_url, j.lab_intelligence,
                    COALESCE(s.is_pinned, 0), j.updated_at
                 FROM journals j
                 LEFT JOIN user_entity_states s
                   ON s.user_id = ?1 AND s.entity_type = 'journal' AND s.entity_id = j.id
                 WHERE j.id = ?2",
                params![self.user_id, journal_id],
                Self::map_journal_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("期刊不存在: {journal_id}")))
    }

    fn map_journal_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Journal> {
        let cross_str: String = row.get(19)?;
        let flags_str: String = row.get(21)?;
        let idx_str: String = row.get(22)?;
        let intel_str: String = row.get(24)?;

        Ok(Journal {
            id: row.get(0)?,
            catalog_version_id: row.get(1)?,
            catalog_seq: row.get(2)?,
            name: row.get(3)?,
            name_zh: row.get(4)?,
            language: row.get(5)?,
            issn: row.get(6)?,
            e_issn: row.get(7)?,
            publisher: row.get(8)?,
            jcr_quartile: row.get(9)?,
            cas_partition: row.get(10)?,
            official_url: row.get(11)?,
            tier: row.get(12)?,
            discipline_group_id: row.get(13)?,
            discipline_group_name: row.get(14)?,
            category_id: row.get(15)?,
            category_name: row.get(16)?,
            category_short: row.get(17)?,
            sub_discipline: row.get(18)?,
            cross_categories: serde_json::from_str(&cross_str).unwrap_or_default(),
            region: row.get(20)?,
            flags: serde_json::from_str(&flags_str).unwrap_or_default(),
            external_indexes: serde_json::from_str(&idx_str).unwrap_or_default(),
            cnki_url: row.get(23)?,
            lab_intelligence: serde_json::from_str(&intel_str).unwrap_or_default(),
            is_favorite: row.get::<_, i64>(25)? != 0,
            updated_at: row.get(26)?,
        })
    }

    pub fn toggle_journal_favorite(&self, journal_id: &str) -> DbResult<bool> {
        let now = Utc::now().to_rfc3339();
        let current: Option<i64> = self
            .conn
            .query_row(
                "SELECT is_pinned FROM user_entity_states
                 WHERE user_id = ?1 AND entity_type = 'journal' AND entity_id = ?2",
                params![self.user_id, journal_id],
                |r| r.get(0),
            )
            .optional()?;

        let next = current.unwrap_or(0) == 0;
        let state_id = format!("ues-{}-journal-{}", self.user_id, journal_id);
        self.conn.execute(
            "INSERT INTO user_entity_states (id, user_id, entity_type, entity_id, is_pinned, pinned_at, updated_at)
             VALUES (?1, ?2, 'journal', ?3, ?4, ?5, ?6)
             ON CONFLICT(user_id, entity_type, entity_id)
             DO UPDATE SET is_pinned = excluded.is_pinned, pinned_at = excluded.pinned_at, updated_at = excluded.updated_at",
            params![
                state_id,
                self.user_id,
                journal_id,
                if next { 1 } else { 0 },
                if next { Some(now.clone()) } else { None },
                now,
            ],
        )?;
        Ok(next)
    }

    /// 更新期刊选刊与投稿情报；若传入 `share_group_id`，则在同事务中追加 `sync_outbox`
    pub fn update_journal_intelligence(
        &mut self,
        journal_id: &str,
        mut intel: JournalLabIntelligence,
        new_tip: Option<&str>,
        today_ymd: &str,
        share_group_id: Option<&str>,
    ) -> DbResult<Journal> {
        let scholar = self.scholar_profile()?;
        if let Some(tip_text) = new_tip {
            let trimmed = tip_text.trim();
            if !trimmed.is_empty() {
                intel.tips.insert(
                    0,
                    JournalTip {
                        author_name: scholar.name,
                        date: today_ymd.to_string(),
                        content: trimmed.to_string(),
                    },
                );
            }
        }

        let existing = self.get_journal(journal_id)?;
        let next_official_url = if !intel.official_website.trim().is_empty() {
            intel.official_website.trim().to_string()
        } else {
            existing.official_url
        };

        let intel_json = serde_json::to_string(&intel)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE journals
             SET lab_intelligence = ?1, official_url = ?2, updated_at = ?3
             WHERE id = ?4",
            params![intel_json, next_official_url, now, journal_id],
        )?;

        if let Some(gid) = share_group_id {
            Self::append_outbox_tx(
                &tx,
                Some(gid),
                Visibility::LabShared,
                "journal_intelligence",
                journal_id,
                SyncOp::Upsert,
                &intel_json,
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_journal(journal_id)
    }

    /// 手动新增或合并自定义/外文期刊（基于 ISSN 或刊名去重合并）
    pub fn upsert_custom_journal(&self, input: &CustomJournalInput) -> DbResult<Journal> {
        let clean_name = input.name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("期刊名称不能为空".to_string()));
        }
        let norm_issn = if input.issn.trim().is_empty() {
            String::new()
        } else {
            normalize_issn(&input.issn)
        };

        // 按标准化 ISSN 或大小写无关刊名查找已存在期刊
        let matched_id: Option<String> = if !norm_issn.is_empty() {
            self.conn
                .query_row(
                    "SELECT id FROM journals
                     WHERE issn = ?1 OR e_issn = ?1 OR LOWER(TRIM(name)) = LOWER(?2)
                     LIMIT 1",
                    params![norm_issn, clean_name],
                    |r| r.get(0),
                )
                .optional()?
        } else {
            self.conn
                .query_row(
                    "SELECT id FROM journals WHERE LOWER(TRIM(name)) = LOWER(?1) LIMIT 1",
                    params![clean_name],
                    |r| r.get(0),
                )
                .optional()?
        };

        let now = Utc::now().to_rfc3339();

        if let Some(existing_id) = matched_id {
            let mut existing = self.get_journal(&existing_id)?;
            for idx in &input.external_indexes {
                if !idx.is_empty() && !existing.external_indexes.contains(idx) {
                    existing.external_indexes.push(idx.clone());
                }
            }
            if existing.issn.is_empty() && !norm_issn.is_empty() {
                existing.issn = norm_issn;
            }
            if existing.name_zh.is_empty() && !input.name_zh.trim().is_empty() {
                existing.name_zh = input.name_zh.trim().to_string();
            }
            if existing.publisher.is_empty() && !input.publisher.trim().is_empty() {
                existing.publisher = input.publisher.trim().to_string();
            }
            if !input.jcr_quartile.is_empty() {
                existing.jcr_quartile = input.jcr_quartile.clone();
            }
            if !input.cas_partition.is_empty() {
                existing.cas_partition = input.cas_partition.clone();
            }
            if !input.official_url.trim().is_empty() {
                existing.official_url = input.official_url.trim().to_string();
                if existing.lab_intelligence.official_website.is_empty() {
                    existing.lab_intelligence.official_website = existing.official_url.clone();
                }
            }

            self.conn.execute(
                "UPDATE journals
                 SET name_zh = ?1, issn = ?2, publisher = ?3, jcr_quartile = ?4, cas_partition = ?5,
                     official_url = ?6, external_indexes = ?7, lab_intelligence = ?8, updated_at = ?9
                 WHERE id = ?10",
                params![
                    existing.name_zh,
                    existing.issn,
                    existing.publisher,
                    existing.jcr_quartile,
                    existing.cas_partition,
                    existing.official_url,
                    serde_json::to_string(&existing.external_indexes)?,
                    serde_json::to_string(&existing.lab_intelligence)?,
                    now,
                    existing_id
                ],
            )?;
            return self.get_journal(&existing_id);
        }

        let max_seq: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(catalog_seq), 2200) FROM journals",
                [],
                |r| r.get(0),
            )
            .unwrap_or(2200);
        let next_seq = max_seq.max(2200) + 1;
        let prefix = if input.language == "en" {
            "foreign"
        } else {
            "custom"
        };
        let short_hex = &Uuid::new_v4().simple().to_string()[..8];
        let id = format!("{prefix}-{short_hex}");
        let intel = if !input.official_url.trim().is_empty() {
            JournalLabIntelligence {
                official_website: input.official_url.trim().to_string(),
                ..Default::default()
            }
        } else {
            JournalLabIntelligence::default()
        };
        let cnki_url = if input.language == "zh" {
            format!("https://navi.cnki.net/knavi/journals/search?q={clean_name}")
        } else {
            String::new()
        };

        self.conn.execute(
            "INSERT INTO journals (
                id, catalog_version_id, catalog_seq, name, name_zh, language,
                issn, e_issn, publisher, jcr_quartile, cas_partition, official_url,
                tier, discipline_group_id, discipline_group_name, category_id,
                category_name, category_short, sub_discipline, cross_categories,
                region, flags, external_indexes, cnki_url, lab_intelligence, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, '', ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, '[]',
                ?19, '[]', ?20, ?21, ?22, ?23
            )",
            params![
                id,
                DEFAULT_CATALOG_ID,
                next_seq,
                clean_name,
                input.name_zh.trim(),
                if input.language == "en" { "en" } else { "zh" },
                norm_issn,
                input.publisher.trim(),
                input.jcr_quartile,
                input.cas_partition,
                input.official_url.trim(),
                if input.tier.trim().is_empty() {
                    "核心收录"
                } else {
                    input.tier.trim()
                },
                input.discipline_group_id,
                input.discipline_group_name,
                input.category_id,
                input.category_name,
                input.category_short,
                input.sub_discipline.trim(),
                if input.language == "en" {
                    "国际"
                } else {
                    "中国大陆"
                },
                serde_json::to_string(&input.external_indexes)?,
                cnki_url,
                serde_json::to_string(&intel)?,
                now,
            ],
        )?;

        self.get_journal(&id)
    }

    // ========================================================================
    // 双轨截止待办（Dual-Track Todos）仓储与事务性 Outbox 同步
    // ========================================================================

    pub fn list_todos(&self, include_done: bool) -> DbResult<Vec<Todo>> {
        let tags_map = self.load_entity_tags_map("todo")?;
        let sql = if include_done {
            "SELECT
                id, title, description, module, linked_entity_type, linked_entity_id, linked_entity_title,
                assignee_id, priority, is_today_focus, planned_date, due_date, deadline_type,
                status, completed_at, visibility, group_id, created_by, created_at, updated_at, deleted_at
             FROM todos
             WHERE deleted_at IS NULL
             ORDER BY
                CASE WHEN status = 'open' THEN 0 ELSE 1 END ASC,
                is_today_focus DESC,
                CASE WHEN due_date IS NULL OR due_date = '' THEN 1 ELSE 0 END ASC,
                due_date ASC,
                CASE priority WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END ASC,
                created_at DESC"
        } else {
            "SELECT
                id, title, description, module, linked_entity_type, linked_entity_id, linked_entity_title,
                assignee_id, priority, is_today_focus, planned_date, due_date, deadline_type,
                status, completed_at, visibility, group_id, created_by, created_at, updated_at, deleted_at
             FROM todos
             WHERE deleted_at IS NULL AND status = 'open'
             ORDER BY
                is_today_focus DESC,
                CASE WHEN due_date IS NULL OR due_date = '' THEN 1 ELSE 0 END ASC,
                due_date ASC,
                CASE priority WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END ASC,
                created_at DESC"
        };

        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| Self::map_todo_row(row, &tags_map))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_todo_including_deleted(&self, id: &str) -> DbResult<Todo> {
        let tags_map = self.load_entity_tags_map("todo")?;
        self.conn
            .query_row(
                "SELECT
                    id, title, description, module, linked_entity_type, linked_entity_id, linked_entity_title,
                    assignee_id, priority, is_today_focus, planned_date, due_date, deadline_type,
                    status, completed_at, visibility, group_id, created_by, created_at, updated_at, deleted_at
                 FROM todos WHERE id = ?1",
                params![id],
                |row| Self::map_todo_row(row, &tags_map),
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("待办不存在: {id}")))
    }

    fn map_todo_row(
        row: &rusqlite::Row<'_>,
        tags_map: &HashMap<String, Vec<String>>,
    ) -> rusqlite::Result<Todo> {
        let id: String = row.get(0)?;
        let priority_str: String = row.get(8)?;
        let deadline_str: String = row.get(12)?;
        let status_str: String = row.get(13)?;
        let vis_str: String = row.get(15)?;
        Ok(Todo {
            tags: tags_map.get(&id).cloned().unwrap_or_default(),
            id,
            title: row.get(1)?,
            description: row.get(2)?,
            module: row.get(3)?,
            linked_entity_type: row.get(4)?,
            linked_entity_id: row.get(5)?,
            linked_entity_title: row.get(6)?,
            assignee_id: row.get(7)?,
            priority: priority_str.parse().unwrap_or(TodoPriority::Medium),
            is_today_focus: row.get::<_, i64>(9)? != 0,
            planned_date: normalize_opt_str(row.get(10)?),
            due_date: normalize_opt_str(row.get(11)?),
            deadline_type: deadline_str.parse().unwrap_or(DeadlineType::Internal),
            status: status_str.parse().unwrap_or(TodoStatus::Open),
            completed_at: normalize_opt_str(row.get(14)?),
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(16)?),
            created_by: row.get(17)?,
            created_at: row.get(18)?,
            updated_at: row.get(19)?,
            deleted_at: normalize_opt_str(row.get(20)?),
        })
    }

    pub fn create_todo(&mut self, input: &NewTodoInput) -> DbResult<Todo> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("待办标题不能为空".to_string()));
        }
        let id = format!("todo-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO todos (
                id, title, description, module, linked_entity_title, assignee_id,
                priority, is_today_focus, planned_date, due_date, deadline_type,
                status, visibility, group_id, created_by, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'open', ?12, ?13, ?14, ?15, ?15)",
            params![
                id,
                title,
                input.description.trim(),
                if input.module.trim().is_empty() {
                    "general"
                } else {
                    input.module.trim()
                },
                normalize_opt_ref(input.linked_entity_title.as_deref()),
                user_id,
                input.priority.as_str(),
                if input.is_today_focus { 1 } else { 0 },
                normalize_opt_ref(input.planned_date.as_deref()),
                normalize_opt_ref(input.due_date.as_deref()),
                input.deadline_type.as_str(),
                input.visibility.as_str(),
                normalize_opt_ref(input.group_id.as_deref()),
                user_id,
                now,
            ],
        )?;

        Self::bind_tags_tx(&tx, "todo", &id, &input.tags, &user_id, &now)?;

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            let payload = serde_json::json!({
                "id": id,
                "title": title,
                "priority": input.priority.as_str(),
                "due_date": input.due_date,
                "deadline_type": input.deadline_type.as_str(),
                "status": "open",
                "visibility": input.visibility.as_str(),
            });
            Self::append_outbox_tx(
                &tx,
                input.group_id.as_deref(),
                input.visibility,
                "todo",
                &id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_todo_including_deleted(&id)
    }

    pub fn update_todo(&mut self, id: &str, input: &UpdateTodoInput) -> DbResult<Todo> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("待办标题不能为空".to_string()));
        }
        let prev = self.get_todo_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE todos
             SET title = ?1, description = ?2, priority = ?3, is_today_focus = ?4,
                 planned_date = ?5, due_date = ?6, deadline_type = ?7, visibility = ?8, updated_at = ?9
             WHERE id = ?10",
            params![
                title,
                input.description.trim(),
                input.priority.as_str(),
                if input.is_today_focus { 1 } else { 0 },
                normalize_opt_ref(input.planned_date.as_deref()),
                normalize_opt_ref(input.due_date.as_deref()),
                input.deadline_type.as_str(),
                input.visibility.as_str(),
                now,
                id,
            ],
        )?;

        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            input.visibility,
            prev.deleted_at.is_some(),
            prev.deleted_at.is_some(),
        ) {
            let payload = serde_json::json!({
                "id": id,
                "title": title,
                "priority": input.priority.as_str(),
                "due_date": input.due_date,
                "deadline_type": input.deadline_type.as_str(),
                "status": prev.status.as_str(),
                "visibility": input.visibility.as_str(),
            });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "todo",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_todo_including_deleted(id)
    }

    pub fn toggle_todo_status(&mut self, id: &str) -> DbResult<Todo> {
        let prev = self.get_todo_including_deleted(id)?;
        let next_status = match prev.status {
            TodoStatus::Open => TodoStatus::Done,
            TodoStatus::Done => TodoStatus::Open,
        };
        let now = Utc::now().to_rfc3339();
        let completed_at = if next_status == TodoStatus::Done {
            Some(now.clone())
        } else {
            None
        };
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE todos SET status = ?1, completed_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![next_status.as_str(), completed_at, now, id],
        )?;

        if let Some(op) = decide_sync_action(Some(prev.visibility), prev.visibility, false, false) {
            let payload = serde_json::json!({
                "id": id,
                "status": next_status.as_str(),
                "completed_at": completed_at,
            });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                prev.visibility,
                "todo",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_todo_including_deleted(id)
    }

    /// 切换 Top 3 今日焦点标记（若已满 3 项 open 焦点待办且尝试新增第 4 项，返回友好提示）
    pub fn toggle_todo_focus(&self, id: &str) -> DbResult<Todo> {
        let prev = self.get_todo_including_deleted(id)?;
        let next_focus = !prev.is_today_focus;
        if next_focus {
            let current_focus_count: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM todos WHERE deleted_at IS NULL AND status = 'open' AND is_today_focus = 1",
                [],
                |r| r.get(0),
            )?;
            if current_focus_count >= 3 {
                return Err(DbError::Validation(
                    "「今日焦点」最多保留 Top 3 项，请先完成或取消一项现有焦点待办".to_string(),
                ));
            }
        }
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE todos SET is_today_focus = ?1, updated_at = ?2 WHERE id = ?3",
            params![if next_focus { 1 } else { 0 }, now, id],
        )?;
        self.get_todo_including_deleted(id)
    }

    /// 「完成并记日志」原子操作：将待办置为已完成，并自动插入一条今日科研推进日志
    pub fn complete_todo_with_log(
        &mut self,
        id: &str,
        today_ymd: &str,
    ) -> DbResult<(Todo, ResearchLog)> {
        let prev = self.get_todo_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();
        let log_id = format!("log-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let log_content = format!("已完成待办：{}", prev.title);

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE todos SET status = 'done', completed_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        tx.execute(
            "INSERT INTO research_logs (
                id, log_date, content, word_count_delta, linked_entity_type,
                linked_entity_id, linked_entity_title, visibility, group_id,
                created_by, created_at, updated_at
            ) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
            params![
                log_id,
                today_ymd,
                log_content,
                prev.linked_entity_type,
                prev.linked_entity_id,
                prev.linked_entity_title,
                prev.visibility.as_str(),
                prev.group_id,
                user_id,
                now,
            ],
        )?;

        if let Some(op) = decide_sync_action(Some(prev.visibility), prev.visibility, false, false) {
            let payload = serde_json::json!({
                "id": id,
                "status": "done",
                "completed_at": now,
            });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                prev.visibility,
                "todo",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        let todo = self.get_todo_including_deleted(id)?;
        let log = self.get_research_log_including_deleted(&log_id)?;
        Ok((todo, log))
    }

    pub fn soft_delete_todo(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_todo_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE todos SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            prev.visibility,
            prev.deleted_at.is_some(),
            true,
        ) {
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                prev.visibility,
                "todo",
                id,
                op,
                "{}",
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ========================================================================
    // 灵感速记（Ideas）与科研日志（Research Logs）仓储
    // ========================================================================

    pub fn list_ideas(&self) -> DbResult<Vec<Idea>> {
        let tags_map = self.load_entity_tags_map("idea")?;
        let mut stmt = self.conn.prepare(
            "SELECT
                i.id, i.title, i.problem_statement, i.feasibility_note, i.intended_output,
                i.source_note, i.maturity_stage, i.visibility, i.group_id,
                i.converted_project_id, i.converted_writing_id, i.comments_json,
                COALESCE(s.is_pinned, 0), i.created_by, i.created_at, i.updated_at, i.deleted_at
             FROM ideas i
             LEFT JOIN user_entity_states s
               ON s.user_id = ?1 AND s.entity_type = 'idea' AND s.entity_id = i.id
             WHERE i.deleted_at IS NULL
             ORDER BY COALESCE(s.is_pinned, 0) DESC, i.updated_at DESC",
        )?;

        let rows = stmt.query_map(params![self.user_id], |row| {
            Self::map_idea_row(row, &tags_map)
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_idea_including_deleted(&self, id: &str) -> DbResult<Idea> {
        let tags_map = self.load_entity_tags_map("idea")?;
        self.conn
            .query_row(
                "SELECT
                    i.id, i.title, i.problem_statement, i.feasibility_note, i.intended_output,
                    i.source_note, i.maturity_stage, i.visibility, i.group_id,
                    i.converted_project_id, i.converted_writing_id, i.comments_json,
                    COALESCE(s.is_pinned, 0), i.created_by, i.created_at, i.updated_at, i.deleted_at
                 FROM ideas i
                 LEFT JOIN user_entity_states s
                   ON s.user_id = ?1 AND s.entity_type = 'idea' AND s.entity_id = i.id
                 WHERE i.id = ?2",
                params![self.user_id, id],
                |row| Self::map_idea_row(row, &tags_map),
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("灵感不存在: {id}")))
    }

    fn map_idea_row(
        row: &rusqlite::Row<'_>,
        tags_map: &HashMap<String, Vec<String>>,
    ) -> rusqlite::Result<Idea> {
        let id: String = row.get(0)?;
        let vis_str: String = row.get(7)?;
        let comments_str: String = row.get(11)?;
        Ok(Idea {
            tags: tags_map.get(&id).cloned().unwrap_or_default(),
            id,
            title: row.get(1)?,
            problem_statement: row.get(2)?,
            feasibility_note: row.get(3)?,
            intended_output: row.get(4)?,
            source_note: row.get(5)?,
            maturity_stage: row.get(6)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(8)?),
            converted_project_id: normalize_opt_str(row.get(9)?),
            converted_writing_id: normalize_opt_str(row.get(10)?),
            comments: serde_json::from_str(&comments_str).unwrap_or_default(),
            is_pinned: row.get::<_, i64>(12)? != 0,
            created_by: row.get(13)?,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
            deleted_at: normalize_opt_str(row.get(16)?),
        })
    }

    pub fn create_idea(&mut self, input: &NewIdeaInput) -> DbResult<Idea> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("选题灵感标题不能为空".to_string()));
        }
        let id = format!("idea-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();
        let stage = if input.maturity_stage.trim().is_empty() {
            "灵光一现"
        } else {
            input.maturity_stage.trim()
        };
        let output = if input.intended_output.trim().is_empty() {
            "期刊论文"
        } else {
            input.intended_output.trim()
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO ideas (
                id, title, problem_statement, feasibility_note, intended_output,
                source_note, maturity_stage, visibility, group_id, comments_json,
                created_by, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '[]', ?10, ?11, ?11)",
            params![
                id,
                title,
                input.problem_statement.trim(),
                input.feasibility_note.trim(),
                output,
                input.source_note.trim(),
                stage,
                input.visibility.as_str(),
                normalize_opt_ref(input.group_id.as_deref()),
                user_id,
                now,
            ],
        )?;

        Self::bind_tags_tx(&tx, "idea", &id, &input.tags, &user_id, &now)?;

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            let payload = serde_json::json!({
                "id": id,
                "title": title,
                "problem_statement": input.problem_statement.trim(),
                "intended_output": output,
                "maturity_stage": stage,
                "visibility": input.visibility.as_str(),
            });
            Self::append_outbox_tx(
                &tx,
                input.group_id.as_deref(),
                input.visibility,
                "idea",
                &id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_idea_including_deleted(&id)
    }

    pub fn update_idea(&mut self, id: &str, input: &UpdateIdeaInput) -> DbResult<Idea> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("选题灵感标题不能为空".to_string()));
        }
        let prev = self.get_idea_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE ideas
             SET title = ?1, problem_statement = ?2, feasibility_note = ?3,
                 intended_output = ?4, source_note = ?5, maturity_stage = ?6,
                 visibility = ?7, updated_at = ?8
             WHERE id = ?9",
            params![
                title,
                input.problem_statement.trim(),
                input.feasibility_note.trim(),
                input.intended_output.trim(),
                input.source_note.trim(),
                input.maturity_stage.trim(),
                input.visibility.as_str(),
                now,
                id,
            ],
        )?;

        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            input.visibility,
            prev.deleted_at.is_some(),
            prev.deleted_at.is_some(),
        ) {
            let payload = serde_json::json!({
                "id": id,
                "title": title,
                "maturity_stage": input.maturity_stage.trim(),
                "visibility": input.visibility.as_str(),
            });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "idea",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        self.get_idea_including_deleted(id)
    }

    pub fn set_idea_stage(&mut self, id: &str, maturity_stage: &str) -> DbResult<Idea> {
        let prev = self.get_idea_including_deleted(id)?;
        self.update_idea(
            id,
            &UpdateIdeaInput {
                title: prev.title,
                problem_statement: prev.problem_statement,
                feasibility_note: prev.feasibility_note,
                intended_output: prev.intended_output,
                source_note: prev.source_note,
                maturity_stage: maturity_stage.to_string(),
                visibility: prev.visibility,
            },
        )
    }

    pub fn add_idea_comment(&self, id: &str, content: &str) -> DbResult<Idea> {
        let clean = content.trim();
        if clean.is_empty() {
            return Err(DbError::Validation("批注内容不能为空".to_string()));
        }
        let scholar = self.scholar_profile()?;
        let mut idea = self.get_idea_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        idea.comments.push(IdeaComment {
            id: format!("ic-{}", &Uuid::new_v4().simple().to_string()[..8]),
            user_id: scholar.id,
            user_name: scholar.name,
            content: clean.to_string(),
            created_at: now.clone(),
        });
        self.conn.execute(
            "UPDATE ideas SET comments_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![serde_json::to_string(&idea.comments)?, now, id],
        )?;
        self.get_idea_including_deleted(id)
    }

    pub fn toggle_idea_pin(&self, idea_id: &str) -> DbResult<bool> {
        let now = Utc::now().to_rfc3339();
        let current: Option<i64> = self
            .conn
            .query_row(
                "SELECT is_pinned FROM user_entity_states
                 WHERE user_id = ?1 AND entity_type = 'idea' AND entity_id = ?2",
                params![self.user_id, idea_id],
                |r| r.get(0),
            )
            .optional()?;
        let next = current.unwrap_or(0) == 0;
        let state_id = format!("ues-{}-idea-{}", self.user_id, idea_id);
        self.conn.execute(
            "INSERT INTO user_entity_states (id, user_id, entity_type, entity_id, is_pinned, pinned_at, updated_at)
             VALUES (?1, ?2, 'idea', ?3, ?4, ?5, ?6)
             ON CONFLICT(user_id, entity_type, entity_id)
             DO UPDATE SET is_pinned = excluded.is_pinned, pinned_at = excluded.pinned_at, updated_at = excluded.updated_at",
            params![
                state_id,
                self.user_id,
                idea_id,
                if next { 1 } else { 0 },
                if next { Some(now.clone()) } else { None },
                now,
            ],
        )?;
        Ok(next)
    }

    pub fn soft_delete_idea(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_idea_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE ideas SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            prev.visibility,
            prev.deleted_at.is_some(),
            true,
        ) {
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                prev.visibility,
                "idea",
                id,
                op,
                "{}",
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_research_logs(&self, limit: usize) -> DbResult<Vec<ResearchLog>> {
        let tags_map = self.load_entity_tags_map("research_log")?;
        let mut stmt = self.conn.prepare(
            "SELECT
                id, log_date, content, word_count_delta, linked_entity_type,
                linked_entity_id, linked_entity_title, visibility, group_id,
                created_by, created_at, updated_at, deleted_at
             FROM research_logs
             WHERE deleted_at IS NULL
             ORDER BY log_date DESC, created_at DESC
             LIMIT ?1",
        )?;

        let rows = stmt.query_map(params![limit as i64], |row| {
            Self::map_research_log_row(row, &tags_map)
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_research_log_including_deleted(&self, id: &str) -> DbResult<ResearchLog> {
        let tags_map = self.load_entity_tags_map("research_log")?;
        self.conn
            .query_row(
                "SELECT
                    id, log_date, content, word_count_delta, linked_entity_type,
                    linked_entity_id, linked_entity_title, visibility, group_id,
                    created_by, created_at, updated_at, deleted_at
                 FROM research_logs WHERE id = ?1",
                params![id],
                |row| Self::map_research_log_row(row, &tags_map),
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("科研日志不存在: {id}")))
    }

    fn map_research_log_row(
        row: &rusqlite::Row<'_>,
        tags_map: &HashMap<String, Vec<String>>,
    ) -> rusqlite::Result<ResearchLog> {
        let id: String = row.get(0)?;
        let vis_str: String = row.get(7)?;
        Ok(ResearchLog {
            tags: tags_map.get(&id).cloned().unwrap_or_default(),
            id,
            log_date: row.get(1)?,
            content: row.get(2)?,
            word_count_delta: row.get(3)?,
            linked_entity_type: normalize_opt_str(row.get(4)?),
            linked_entity_id: normalize_opt_str(row.get(5)?),
            linked_entity_title: normalize_opt_str(row.get(6)?),
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(8)?),
            created_by: row.get(9)?,
            created_at: row.get(10)?,
            updated_at: row.get(11)?,
            deleted_at: normalize_opt_str(row.get(12)?),
        })
    }

    pub fn create_research_log(&mut self, input: &NewResearchLogInput) -> DbResult<ResearchLog> {
        let content = input.content.trim();
        if content.is_empty() {
            return Err(DbError::Validation("科研日志内容不能为空".to_string()));
        }
        let id = format!("log-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO research_logs (
                id, log_date, content, word_count_delta, linked_entity_title,
                visibility, created_by, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                id,
                input.log_date.trim(),
                content,
                input.word_count_delta,
                normalize_opt_ref(input.linked_entity_title.as_deref()),
                input.visibility.as_str(),
                self.user_id,
                now,
            ],
        )?;
        Self::bind_tags_tx(&tx, "research_log", &id, &input.tags, &self.user_id, &now)?;
        tx.commit()?;

        self.get_research_log_including_deleted(&id)
    }

    pub fn soft_delete_research_log(&self, id: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE research_logs SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        Ok(())
    }

    // ========================================================================
    // 统一快速捕手（Quick Capture）与行内速记语法 `!日期 #标签 @关联`
    // ========================================================================

    pub fn quick_capture(
        &mut self,
        mode: QuickCaptureMode,
        raw_input: &str,
        default_deadline_type: DeadlineType,
        priority: TodoPriority,
        is_today_focus: bool,
        today_ymd: &str,
    ) -> DbResult<QuickCaptureOutcome> {
        let current_year = today_ymd
            .get(0..4)
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(2026);
        let parsed = parse_quick_shorthand(raw_input, current_year);
        if parsed.clean_text.is_empty() {
            return Err(DbError::Validation("请输入有效内容".to_string()));
        }

        let resolved_mention = parsed
            .mention
            .as_deref()
            .and_then(|kw| self.resolve_mention_target(kw).ok().flatten());
        let fallback_mention_title = resolved_mention
            .as_ref()
            .map(|(_, _, t)| t.clone())
            .or(parsed.mention);

        match mode {
            QuickCaptureMode::Todo => {
                let deadline_type = if parsed.force_official_deadline {
                    DeadlineType::Official
                } else {
                    default_deadline_type
                };
                let mut todo = self.create_todo(&NewTodoInput {
                    title: parsed.clean_text,
                    priority,
                    is_today_focus,
                    planned_date: parsed.date.clone(),
                    due_date: parsed.date,
                    deadline_type,
                    linked_entity_title: fallback_mention_title,
                    tags: parsed.tags,
                    ..Default::default()
                })?;
                if let Some((etype, eid, etitle)) = resolved_mention {
                    self.conn.execute(
                        "UPDATE todos SET linked_entity_type = ?1, linked_entity_id = ?2, linked_entity_title = ?3 WHERE id = ?4",
                        params![etype, eid, etitle, todo.id],
                    )?;
                    todo = self.get_todo_including_deleted(&todo.id)?;
                }
                Ok(QuickCaptureOutcome::Todo(todo))
            }
            QuickCaptureMode::Idea => {
                let source_note = fallback_mention_title
                    .map(|m| format!("关联线索：{m}"))
                    .unwrap_or_default();
                let idea = self.create_idea(&NewIdeaInput {
                    title: parsed.clean_text,
                    source_note,
                    tags: parsed.tags,
                    ..Default::default()
                })?;
                Ok(QuickCaptureOutcome::Idea(idea))
            }
            QuickCaptureMode::ResearchLog => {
                let log = self.create_research_log(&NewResearchLogInput {
                    log_date: parsed.date.unwrap_or_else(|| today_ymd.to_string()),
                    content: parsed.clean_text,
                    word_count_delta: 0,
                    linked_entity_title: fallback_mention_title,
                    visibility: Visibility::Private,
                    tags: parsed.tags,
                })?;
                Ok(QuickCaptureOutcome::ResearchLog(log))
            }
        }
    }

    fn resolve_mention_target(&self, kw: &str) -> DbResult<Option<(String, String, String)>> {
        let q = kw.trim();
        if q.is_empty() {
            return Ok(None);
        }
        let like_pat = format!("%{q}%");
        if let Some((id, title)) = self
            .conn
            .query_row(
                "SELECT id, title FROM writings
                 WHERE deleted_at IS NULL AND (UPPER(short_code) = UPPER(?1) OR title LIKE ?2)
                 ORDER BY CASE WHEN UPPER(short_code) = UPPER(?1) THEN 0 ELSE 1 END ASC
                 LIMIT 1",
                params![q, like_pat],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            return Ok(Some(("writing".to_string(), id, title)));
        }
        if let Some((id, title)) = self
            .conn
            .query_row(
                "SELECT id, title FROM projects
                 WHERE deleted_at IS NULL
                   AND (UPPER(short_code) = UPPER(?1) OR approval_number LIKE ?2 OR title LIKE ?2)
                 ORDER BY CASE WHEN UPPER(short_code) = UPPER(?1) THEN 0 ELSE 1 END ASC
                 LIMIT 1",
                params![q, like_pat],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            return Ok(Some(("project".to_string(), id, title)));
        }
        Ok(None)
    }

    // ========================================================================
    // Cmd+K 毫秒级本地全局搜索（跨模块导航 + 879 期刊 + 待办 + 灵感 + 日志 + 课题/稿件）
    // ========================================================================

    pub fn global_search(&self, query: &str, limit_per_group: usize) -> DbResult<Vec<GlobalSearchHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let q_lower = q.to_lowercase();
        let like_pat = format!("%{q}%");
        let cap = limit_per_group.max(1) as i64;
        let mut hits = Vec::new();

        // 1. 模块快速跳转（含全部保留的三大外围模块）
        for route in NavRoute::PRIMARY_GROUP
            .iter()
            .chain(NavRoute::GOVERNANCE_GROUP.iter())
        {
            let label = route.label_zh();
            let extra_kw = match route {
                NavRoute::Teaching => "教学 排课 课表 学生 指导",
                NavRoute::Feeds => "rss crossref 动态 订阅 征稿",
                NavRoute::Settings => "设置 mcp zotero 主题 备份 路径",
                NavRoute::Journals => "期刊 cssci ssci 核心 校定",
                NavRoute::Groups => "课题组 协同 cloudflare 同步",
                _ => "",
            };
            if label.to_lowercase().contains(&q_lower) || extra_kw.contains(&q_lower) {
                hits.push(GlobalSearchHit {
                    id: format!("nav-{label}"),
                    kind: SearchEntityKind::ModuleNav,
                    title: format!("前往「{label}」"),
                    subtitle: route
                        .milestone_badge()
                        .map(|m| format!("模块视图 · 完整深水区功能规划于 {m}"))
                        .unwrap_or_else(|| "已就绪本地交互模块".to_string()),
                    badge: route.milestone_badge().unwrap_or("模块").to_string(),
                    target_route: *route,
                    focus_query: None,
                });
            }
        }

        // 2. 课题项目（Projects）
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, short_code, title, category, approval_number, status
                 FROM projects
                 WHERE deleted_at IS NULL
                   AND (title LIKE ?1 OR short_code LIKE ?1 OR approval_number LIKE ?1
                        OR category LIKE ?1 OR core_question LIKE ?1)
                 ORDER BY updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let id: String = row.get(0)?;
                let code: String = row.get(1)?;
                let title: String = row.get(2)?;
                let cat: String = row.get(3)?;
                let app_no: String = row.get(4)?;
                let status: String = row.get(5)?;
                let display_title = if !code.is_empty() {
                    format!("[{code}] {title}")
                } else {
                    title
                };
                let subtitle = if !app_no.is_empty() {
                    format!("{cat} · 批准号 {app_no}")
                } else {
                    cat
                };
                Ok(GlobalSearchHit {
                    id: id.clone(),
                    kind: SearchEntityKind::Project,
                    title: display_title,
                    subtitle,
                    badge: status,
                    target_route: NavRoute::Projects,
                    focus_query: Some(id),
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 3. 写作稿件（Writings）
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, short_code, title, writing_type, venue_tier_note, status
                 FROM writings
                 WHERE deleted_at IS NULL
                   AND (title LIKE ?1 OR subtitle LIKE ?1 OR short_code LIKE ?1
                        OR abstract_draft LIKE ?1 OR venue_tier_note LIKE ?1)
                 ORDER BY updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let id: String = row.get(0)?;
                let code: String = row.get(1)?;
                let title: String = row.get(2)?;
                let wt_str: String = row.get(3)?;
                let tier_note: String = row.get(4)?;
                let status: String = row.get(5)?;
                let wt = wt_str
                    .parse::<folio_core::WritingType>()
                    .unwrap_or_default();
                let display_title = if !code.is_empty() {
                    format!("[{code}] {title}")
                } else {
                    title
                };
                let subtitle = if !tier_note.is_empty() {
                    format!("[{}] {} · {tier_note}", wt.gbt_code(), wt.label_zh())
                } else {
                    format!("[{}] {}", wt.gbt_code(), wt.label_zh())
                };
                Ok(GlobalSearchHit {
                    id: id.clone(),
                    kind: SearchEntityKind::Writing,
                    title: display_title,
                    subtitle,
                    badge: status,
                    target_route: NavRoute::Writings,
                    focus_query: Some(id),
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 4. 成果认定库（Achievements）
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, short_code, title, achievement_type, venue_name, journal_tier_snapshot
                 FROM achievements
                 WHERE deleted_at IS NULL
                   AND (title LIKE ?1 OR short_code LIKE ?1 OR venue_name LIKE ?1
                        OR authors_text LIKE ?1 OR doi LIKE ?1)
                 ORDER BY COALESCE(published_year, 0) DESC, updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let id: String = row.get(0)?;
                let code: String = row.get(1)?;
                let title: String = row.get(2)?;
                let atype: String = row.get(3)?;
                let venue: String = row.get(4)?;
                let tier: String = row.get(5)?;
                let display_title = if !code.is_empty() {
                    format!("[{code}] {title}")
                } else {
                    title.clone()
                };
                let badge = if !tier.is_empty() { tier } else { atype.clone() };
                Ok(GlobalSearchHit {
                    id,
                    kind: SearchEntityKind::Achievement,
                    title: display_title,
                    subtitle: format!("{atype} · {venue}"),
                    badge,
                    target_route: NavRoute::Achievements,
                    focus_query: Some(title),
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 5. 期刊目录（678 校定 + 双语核心刊）
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, name, name_zh, issn, language, tier, jcr_quartile, cas_partition,
                        category_name, sub_discipline, external_indexes
                 FROM journals
                 WHERE name LIKE ?1 OR name_zh LIKE ?1 OR issn LIKE ?1 OR publisher LIKE ?1
                    OR category_name LIKE ?1 OR sub_discipline LIKE ?1 OR tier LIKE ?1
                    OR external_indexes LIKE ?1
                 ORDER BY
                    CASE tier
                        WHEN '顶尖' THEN 0 WHEN '顶级' THEN 1 WHEN '一级' THEN 2
                        WHEN '二级' THEN 3 WHEN '三级' THEN 4 ELSE 5
                    END ASC,
                    catalog_seq ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let id: String = row.get(0)?;
                let name: String = row.get(1)?;
                let name_zh: String = row.get(2)?;
                let issn: String = row.get(3)?;
                let lang: String = row.get(4)?;
                let tier: String = row.get(5)?;
                let jcr: String = row.get(6)?;
                let cas: String = row.get(7)?;
                let cat: String = row.get(8)?;
                let sub: String = row.get(9)?;
                let idx_str: String = row.get(10)?;
                let indexes: Vec<String> = serde_json::from_str(&idx_str).unwrap_or_default();

                let title = if !name_zh.is_empty() {
                    format!("{name}（{name_zh}）")
                } else {
                    name.clone()
                };
                let mut sub_parts = vec![cat];
                if !sub.is_empty() {
                    sub_parts.push(sub);
                }
                if !issn.is_empty() {
                    sub_parts.push(format!("ISSN {issn}"));
                }
                let badge = if lang == "en" && tier == "核心收录" {
                    let head = indexes.first().map(|s| s.as_str()).unwrap_or("外文核心");
                    if !jcr.is_empty() {
                        format!("{head} {jcr}")
                    } else if !cas.is_empty() {
                        format!("{head} {cas}")
                    } else {
                        head.to_string()
                    }
                } else {
                    tier
                };
                Ok(GlobalSearchHit {
                    id,
                    kind: SearchEntityKind::Journal,
                    title,
                    subtitle: sub_parts.join(" · "),
                    badge,
                    target_route: NavRoute::Journals,
                    focus_query: Some(name),
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 3. 双轨待办
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, title, due_date, deadline_type, status
                 FROM todos
                 WHERE deleted_at IS NULL AND (title LIKE ?1 OR description LIKE ?1)
                 ORDER BY status ASC, updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                let due: Option<String> = normalize_opt_str(row.get(2)?);
                let dt_str: String = row.get(3)?;
                let status: String = row.get(4)?;
                let dt: DeadlineType = dt_str.parse().unwrap_or(DeadlineType::Internal);
                let subtitle = match due {
                    Some(d) => format!("{} · 截止 {d}", dt.label_zh()),
                    None => dt.label_zh().to_string(),
                };
                let badge = if status == "done" {
                    "已完成".to_string()
                } else if dt == DeadlineType::Official {
                    "红标硬截止".to_string()
                } else {
                    "内部节点".to_string()
                };
                Ok(GlobalSearchHit {
                    id,
                    kind: SearchEntityKind::Todo,
                    title,
                    subtitle,
                    badge,
                    target_route: NavRoute::Dashboard,
                    focus_query: None,
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 4. 选题灵感
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, title, intended_output, maturity_stage
                 FROM ideas
                 WHERE deleted_at IS NULL
                   AND (title LIKE ?1 OR problem_statement LIKE ?1 OR source_note LIKE ?1)
                 ORDER BY updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                Ok(GlobalSearchHit {
                    id: row.get(0)?,
                    kind: SearchEntityKind::Idea,
                    title: row.get(1)?,
                    subtitle: format!("目标产出：{}", row.get::<_, String>(2)?),
                    badge: row.get(3)?,
                    target_route: NavRoute::Ideas,
                    focus_query: None,
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        // 5. 科研日志
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, log_date, content
                 FROM research_logs
                 WHERE deleted_at IS NULL AND (content LIKE ?1 OR linked_entity_title LIKE ?1)
                 ORDER BY log_date DESC, created_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![like_pat, cap], |row| {
                let log_date: String = row.get(1)?;
                let content: String = row.get(2)?;
                let preview: String = content.chars().take(44).collect();
                Ok(GlobalSearchHit {
                    id: row.get(0)?,
                    kind: SearchEntityKind::ResearchLog,
                    title: preview,
                    subtitle: format!("科研日志 · {log_date}"),
                    badge: "日志".to_string(),
                    target_route: NavRoute::Ideas,
                    focus_query: Some("logs".to_string()),
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }

        Ok(hits)
    }

    // ========================================================================
    // 今日工作台（WorkbenchSnapshot）14 天雷达 + 21 天热力图计算
    // ========================================================================

    pub fn workbench_snapshot(&self, today_ymd: &str) -> DbResult<WorkbenchSnapshot> {
        let today = NaiveDate::parse_from_str(today_ymd, "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());
        let today_str = today.format("%Y-%m-%d").to_string();

        let all_todos = self.list_todos(true)?;
        let ideas = self.list_ideas()?;
        let logs = self.list_research_logs(60)?;
        let projects = self.list_projects()?;
        let writings = self.list_writings()?;
        let achievements = self.list_achievements()?;
        let ledger = self.ledger_overview(&today_str)?;

        let mut official_14d_count = 0usize;
        let mut internal_14d_count = 0usize;
        let mut within_3d_count = 0usize;
        let mut overdue_count = 0usize;
        let mut open_todo_count = 0usize;
        let mut high_priority_open_count = 0usize;
        let mut done_todo_count = 0usize;
        let mut nearest_deadlines: Vec<(Todo, i64)> = Vec::new();

        let mut daily_official: HashMap<String, usize> = HashMap::new();
        let mut daily_internal: HashMap<String, usize> = HashMap::new();
        let mut activity_scores: HashMap<String, usize> = HashMap::new();

        for t in &all_todos {
            match t.status {
                TodoStatus::Open => {
                    open_todo_count += 1;
                    if t.priority == TodoPriority::High {
                        high_priority_open_count += 1;
                    }
                    if let Some(due_str) = &t.due_date {
                        if let Ok(due_date) = NaiveDate::parse_from_str(due_str, "%Y-%m-%d") {
                            let days_left = (due_date - today).num_days();
                            if days_left < 0 {
                                overdue_count += 1;
                                nearest_deadlines.push((t.clone(), days_left));
                            } else if days_left <= 13 {
                                if days_left <= 3 {
                                    within_3d_count += 1;
                                }
                                match t.deadline_type {
                                    DeadlineType::Official => {
                                        official_14d_count += 1;
                                        *daily_official.entry(due_str.clone()).or_insert(0) += 1;
                                    }
                                    DeadlineType::Internal => {
                                        internal_14d_count += 1;
                                        *daily_internal.entry(due_str.clone()).or_insert(0) += 1;
                                    }
                                }
                                nearest_deadlines.push((t.clone(), days_left));
                            }
                        }
                    }
                }
                TodoStatus::Done => {
                    done_todo_count += 1;
                    if let Some(done_ts) = &t.completed_at {
                        if done_ts.len() >= 10 {
                            *activity_scores
                                .entry(done_ts[..10].to_string())
                                .or_insert(0) += 1;
                        }
                    }
                }
            }
        }

        // 将在研课题结项截止与写作稿件双轨截止一并汇入 14 天节点雷达
        for p in &projects {
            if matches!(p.status.as_str(), "已结项" | "已结项归档" | "未立项沉淀") {
                continue;
            }
            if let Some(ed) = p.effective_end_date() {
                if let Ok(due_date) = NaiveDate::parse_from_str(ed, "%Y-%m-%d") {
                    let days_left = (due_date - today).num_days();
                    if (0..=13).contains(&days_left) {
                        if days_left <= 3 {
                            within_3d_count += 1;
                        }
                        official_14d_count += 1;
                        *daily_official.entry(ed.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }
        for w in &writings {
            let st = map_writing_stage(&w.status);
            if matches!(st, LedgerStage::Done | LedgerStage::Hold) {
                continue;
            }
            if let Some(od) = &w.official_deadline {
                if let Ok(due_date) = NaiveDate::parse_from_str(od, "%Y-%m-%d") {
                    let days_left = (due_date - today).num_days();
                    if (0..=13).contains(&days_left) {
                        if days_left <= 3 {
                            within_3d_count += 1;
                        }
                        official_14d_count += 1;
                        *daily_official.entry(od.clone()).or_insert(0) += 1;
                    }
                }
            }
            if let Some(id_dt) = &w.internal_target_date {
                if let Ok(due_date) = NaiveDate::parse_from_str(id_dt, "%Y-%m-%d") {
                    let days_left = (due_date - today).num_days();
                    if (0..=13).contains(&days_left) {
                        if days_left <= 3 {
                            within_3d_count += 1;
                        }
                        internal_14d_count += 1;
                        *daily_internal.entry(id_dt.clone()).or_insert(0) += 1;
                    }
                }
            }
        }

        nearest_deadlines.sort_by(|(a, da), (b, db)| {
            da.cmp(db).then_with(|| {
                let ra = if a.deadline_type == DeadlineType::Official {
                    0
                } else {
                    1
                };
                let rb = if b.deadline_type == DeadlineType::Official {
                    0
                } else {
                    1
                };
                ra.cmp(&rb)
            })
        });

        let mut radar_14d = Vec::with_capacity(14);
        for offset in 0..14 {
            let d = today + Duration::days(offset);
            let ds = d.format("%Y-%m-%d").to_string();
            radar_14d.push(DailyRadarSlot {
                day_label: d.format("%d").to_string(),
                official_count: *daily_official.get(&ds).unwrap_or(&0),
                internal_count: *daily_internal.get(&ds).unwrap_or(&0),
                date: ds,
            });
        }

        let week_start = today - Duration::days(6);
        let mut weekly_log_count = 0usize;
        let mut weekly_word_delta = 0i32;
        for l in &logs {
            *activity_scores.entry(l.log_date.clone()).or_insert(0) += 2;
            if let Ok(ld) = NaiveDate::parse_from_str(&l.log_date, "%Y-%m-%d") {
                if ld >= week_start && ld <= today {
                    weekly_log_count += 1;
                    weekly_word_delta += l.word_count_delta;
                }
            }
        }
        for idea in &ideas {
            if idea.created_at.len() >= 10 {
                *activity_scores
                    .entry(idea.created_at[..10].to_string())
                    .or_insert(0) += 1;
            }
        }

        let mut heatmap_21d = Vec::with_capacity(21);
        for offset in (0..21).rev() {
            let d = today - Duration::days(offset);
            let ds = d.format("%Y-%m-%d").to_string();
            let score = *activity_scores.get(&ds).unwrap_or(&0);
            let level = match score {
                0 => 0,
                1 => 1,
                2 => 2,
                3..=4 => 3,
                _ => 4,
            };
            heatmap_21d.push(ActivityHeatCell {
                date: ds,
                score,
                level,
                is_today: offset == 0,
            });
        }

        let mut streak_days = 0usize;
        for offset in 0..365 {
            let d = today - Duration::days(offset);
            let ds = d.format("%Y-%m-%d").to_string();
            if *activity_scores.get(&ds).unwrap_or(&0) > 0 {
                streak_days += 1;
            } else {
                break;
            }
        }

        let focus_todos: Vec<Todo> = all_todos
            .iter()
            .filter(|t| t.status == TodoStatus::Open && t.is_today_focus)
            .take(3)
            .cloned()
            .collect();

        let active_project_count = projects
            .iter()
            .filter(|p| {
                matches!(
                    p.status.as_str(),
                    "在研推进" | "中期检查" | "结项准备" | "结项审核中" | "已申报待立项"
                )
            })
            .count();
        let in_review_writing_count = writings
            .iter()
            .filter(|w| map_writing_stage(&w.status) == LedgerStage::Wait)
            .count();
        let total_writing_words: i32 = writings.iter().map(|w| w.current_words).sum();
        let mut wip_writings: Vec<Writing> = writings
            .iter()
            .filter(|w| {
                let st = map_writing_stage(&w.status);
                w.is_active_focus || st == LedgerStage::Todo
            })
            .cloned()
            .collect();
        wip_writings.sort_by_key(|b| std::cmp::Reverse(b.is_active_focus));
        wip_writings.truncate(3);

        let active_idea_count = ideas.iter().filter(|i| i.is_active_pool()).count();
        let recent_ideas = ideas.into_iter().take(6).collect();
        let recent_logs = logs.into_iter().take(8).collect();
        let rep_journal_count = self.count_rep_journals()?;
        let total_journal_count = self.count_all_journals()?;
        let outbox_pending_count = self.count_sync_outbox()?;

        Ok(WorkbenchSnapshot {
            today: today_str,
            official_14d_count,
            internal_14d_count,
            within_3d_count,
            overdue_count,
            open_todo_count,
            high_priority_open_count,
            done_todo_count,
            active_idea_count,
            weekly_log_count,
            weekly_word_delta,
            streak_days,
            rep_journal_count,
            total_journal_count,
            outbox_pending_count,
            project_count: projects.len(),
            active_project_count,
            writing_count: writings.len(),
            in_review_writing_count,
            total_writing_words,
            wip_writings,
            achievement_count: achievements.len(),
            score_summary: ledger.score_summary,
            radar_14d,
            heatmap_21d,
            focus_todos,
            all_todos,
            nearest_deadlines,
            recent_ideas,
            recent_logs,
        })
    }

    // ========================================================================
    // 回收站（软删除恢复与彻底清理）与 Outbox 诊断
    // ========================================================================

    pub fn list_trash_items(&self) -> DbResult<Vec<TrashItem>> {
        let mut items = Vec::new();
        let queries = [
            (
                "project",
                "课题项目",
                "SELECT id, title, deleted_at FROM projects WHERE deleted_at IS NOT NULL",
            ),
            (
                "writing",
                "写作稿件",
                "SELECT id, title, deleted_at FROM writings WHERE deleted_at IS NOT NULL",
            ),
            (
                "achievement",
                "成果认定",
                "SELECT id, title, deleted_at FROM achievements WHERE deleted_at IS NOT NULL",
            ),
            (
                "todo",
                "双轨待办",
                "SELECT id, title, deleted_at FROM todos WHERE deleted_at IS NOT NULL",
            ),
            (
                "idea",
                "选题灵感",
                "SELECT id, title, deleted_at FROM ideas WHERE deleted_at IS NOT NULL",
            ),
            (
                "research_log",
                "科研日志",
                "SELECT id, content, deleted_at FROM research_logs WHERE deleted_at IS NOT NULL",
            ),
            (
                "meeting",
                "学术会议",
                "SELECT id, title, deleted_at FROM meetings WHERE deleted_at IS NOT NULL",
            ),
            (
                "course",
                "课程排课",
                "SELECT id, name, deleted_at FROM courses WHERE deleted_at IS NOT NULL",
            ),
            (
                "student",
                "学生档案",
                "SELECT id, name, deleted_at FROM students WHERE deleted_at IS NOT NULL",
            ),
        ];

        for (etype, label, sql) in queries {
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt.query_map([], |row| {
                let raw_title: String = row.get(1)?;
                let title: String = raw_title.chars().take(60).collect();
                Ok(TrashItem {
                    id: row.get(0)?,
                    entity_type: etype.to_string(),
                    entity_label_zh: label.to_string(),
                    title,
                    deleted_at: row.get(2)?,
                })
            })?;
            for r in rows {
                items.push(r?);
            }
        }
        items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
        Ok(items)
    }

    pub fn restore_trash_item(&self, entity_type: &str, id: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        let table = match entity_type {
            "project" => "projects",
            "writing" => "writings",
            "achievement" => "achievements",
            "todo" => "todos",
            "idea" => "ideas",
            "research_log" => "research_logs",
            "meeting" => "meetings",
            "course" => "courses",
            "student" => "students",
            other => return Err(DbError::Validation(format!("不支持恢复的实体类型: {other}"))),
        };
        let sql = format!("UPDATE {table} SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2");
        self.conn.execute(&sql, params![now, id])?;
        self.refresh_shared_parent_outbox(entity_type, id, SyncOp::Restore)?;
        Ok(())
    }

    pub fn purge_trash_item(&self, entity_type: &str, id: &str) -> DbResult<()> {
        let table = match entity_type {
            "project" => "projects",
            "writing" => "writings",
            "achievement" => "achievements",
            "todo" => "todos",
            "idea" => "ideas",
            "research_log" => "research_logs",
            "meeting" => "meetings",
            "course" => "courses",
            "student" => "students",
            other => return Err(DbError::Validation(format!("不支持彻底删除的实体类型: {other}"))),
        };
        let sql = format!("DELETE FROM {table} WHERE id = ?1");
        self.conn.execute(&sql, params![id])?;
        Ok(())
    }

    pub fn count_sync_outbox(&self) -> DbResult<usize> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    pub fn list_sync_outbox(&self) -> DbResult<Vec<SyncMutation>> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, group_id, visibility, entity_type, entity_id, op, payload_json, hlc, actor_id, created_at
             FROM sync_outbox ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let vis_str: String = row.get(2)?;
            let op_str: String = row.get(5)?;
            Ok(SyncMutation {
                seq: row.get(0)?,
                group_id: normalize_opt_str(row.get(1)?),
                visibility: vis_str.parse().unwrap_or(Visibility::LabShared),
                entity_type: row.get(3)?,
                entity_id: row.get(4)?,
                op: op_str.parse().unwrap_or(SyncOp::Upsert),
                payload_json: row.get(6)?,
                hlc: row.get(7)?,
                actor_id: row.get(8)?,
                created_at: row.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // ========================================================================
    // 内部事务辅助（标签绑定与 sync_outbox 写入）
    // ========================================================================

    fn load_entity_tags_map(&self, entity_type: &str) -> DbResult<HashMap<String, Vec<String>>> {
        let mut stmt = self.conn.prepare(
            "SELECT et.entity_id, t.name
             FROM entity_tags et
             JOIN tags t ON t.id = et.tag_id
             WHERE et.entity_type = ?1
             ORDER BY et.created_at ASC",
        )?;
        let rows = stmt.query_map(params![entity_type], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for r in rows {
            let (eid, name) = r?;
            map.entry(eid).or_default().push(name);
        }
        Ok(map)
    }

    fn bind_tags_tx(
        tx: &Transaction<'_>,
        entity_type: &str,
        entity_id: &str,
        tags: &[String],
        user_id: &str,
        now: &str,
    ) -> DbResult<()> {
        for raw_tag in tags {
            let name = raw_tag.trim();
            if name.is_empty() {
                continue;
            }
            let existing_id: Option<String> = tx
                .query_row(
                    "SELECT id FROM tags WHERE name = ?1 AND scope = 'personal' LIMIT 1",
                    params![name],
                    |r| r.get(0),
                )
                .optional()?;

            let tag_id = match existing_id {
                Some(id) => id,
                None => {
                    let new_id = format!("tag-{}", &Uuid::new_v4().simple().to_string()[..10]);
                    tx.execute(
                        "INSERT INTO tags (id, name, scope, color, created_by, created_at)
                         VALUES (?1, ?2, 'personal', '#9e5256', ?3, ?4)",
                        params![new_id, name, user_id, now],
                    )?;
                    new_id
                }
            };

            let link_id = format!("etag-{}", &Uuid::new_v4().simple().to_string()[..12]);
            tx.execute(
                "INSERT OR IGNORE INTO entity_tags (id, tag_id, entity_type, entity_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![link_id, tag_id, entity_type, entity_id, now],
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_outbox_tx(
        tx: &Transaction<'_>,
        group_id: Option<&str>,
        visibility: Visibility,
        entity_type: &str,
        entity_id: &str,
        op: SyncOp,
        payload_json: &str,
        hlc: &str,
        actor_id: &str,
        created_at: &str,
    ) -> DbResult<()> {
        Self::append_outbox_conn(
            tx,
            group_id,
            visibility,
            entity_type,
            entity_id,
            op,
            payload_json,
            hlc,
            actor_id,
            created_at,
        )
    }
}

pub(crate) fn normalize_opt_str(opt: Option<String>) -> Option<String> {
    opt.and_then(|s| {
        let t = s.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    })
}

pub(crate) fn normalize_opt_ref(opt: Option<&str>) -> Option<&str> {
    opt.and_then(|s| {
        let t = s.trim();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::{filter_journals, JournalFilter};

    #[test]
    fn seeds_678_rep_journals_idempotently_and_filters_fast() {
        let mut db = FolioDb::open_in_memory().expect("open in-memory db");
        assert_eq!(db.count_rep_journals().unwrap(), 678);
        assert_eq!(db.count_all_journals().unwrap(), 879);

        // 二次重跑种子：插入数为 0，总数仍严格为 678 / 879
        let second = db.reseed_idempotent().unwrap();
        assert_eq!(second.rep_inserted, 0);
        assert_eq!(second.supplement_inserted, 0);
        assert_eq!(second.foreign_inserted, 0);
        assert_eq!(second.rep_journals_in_db, 678);
        assert_eq!(second.total_journals_in_db, 879);

        let catalog = db.catalog_version().unwrap();
        assert_eq!(catalog.groups.len(), 5);
        assert_eq!(catalog.categories.len(), 21);

        let journals = db.list_journals().unwrap();
        let rep_only = filter_journals(
            &journals,
            &JournalFilter {
                selected_indexes: vec!["校定目录".to_string()],
                ..Default::default()
            },
        );
        assert_eq!(rep_only.len(), 678);
        assert_eq!(rep_only[0].name, "中国社会科学");
        assert_eq!(rep_only[0].tier, "顶尖");
    }

    #[test]
    fn persists_todos_ideas_theme_across_reopen_and_enforces_outbox_privacy() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "folio-rs-m1-test-{}",
            Uuid::new_v4().simple()
        ));
        let db_path = tmp_dir.join("folio.db");

        let todo_id: String;
        let shared_idea_id: String;
        {
            let mut db = FolioDb::open(&db_path).expect("open file db");
            db.set_theme_mode(ThemeMode::Dark).unwrap();

            // 1. 私密双轨待办（绝对不进 sync_outbox）
            let outcome = db
                .quick_capture(
                    QuickCaptureMode::Todo,
                    "提交国社科结项鉴定材料 !2026-12-12 !硬 #国社科 @江南赋役",
                    DeadlineType::Internal,
                    TodoPriority::High,
                    true,
                    "2026-12-10",
                )
                .unwrap();
            let QuickCaptureOutcome::Todo(todo) = outcome else {
                panic!("expected todo");
            };
            todo_id = todo.id.clone();
            assert_eq!(todo.deadline_type, DeadlineType::Official);
            assert_eq!(todo.due_date.as_deref(), Some("2026-12-12"));
            assert_eq!(todo.tags, vec!["国社科".to_string()]);
            assert_eq!(db.count_sync_outbox().unwrap(), 0);

            // 2. 课题组共享灵感 -> 进入 sync_outbox；随后改回 private -> 产生 tombstone_revoke
            let idea = db
                .create_idea(&NewIdeaInput {
                    title: "数字人文视角下的明清契约文书数据库".to_string(),
                    problem_statement: "传统契约整理缺乏空间计量维度".to_string(),
                    visibility: Visibility::LabShared,
                    tags: vec!["数字人文".to_string()],
                    ..Default::default()
                })
                .unwrap();
            shared_idea_id = idea.id.clone();
            assert_eq!(db.count_sync_outbox().unwrap(), 1);

            db.update_idea(
                &shared_idea_id,
                &UpdateIdeaInput {
                    title: idea.title.clone(),
                    problem_statement: idea.problem_statement.clone(),
                    feasibility_note: "先在个人库沉淀史料".to_string(),
                    intended_output: idea.intended_output.clone(),
                    source_note: idea.source_note.clone(),
                    maturity_stage: "文献摸底中".to_string(),
                    visibility: Visibility::Private,
                },
            )
            .unwrap();

            let outbox = db.list_sync_outbox().unwrap();
            assert_eq!(outbox.len(), 2);
            assert_eq!(outbox[0].op, SyncOp::Upsert);
            assert_eq!(outbox[1].op, SyncOp::TombstoneRevoke);
        }

        // 3. 模拟客户端重启后重新打开同一 SQLite 文件，校验全量持久化与全局搜索
        {
            let mut db = FolioDb::open(&db_path).expect("reopen file db");
            assert_eq!(db.theme_mode().unwrap(), ThemeMode::Dark);
            assert_eq!(db.count_rep_journals().unwrap(), 678);

            let snap = db.workbench_snapshot("2026-12-10").unwrap();
            assert_eq!(snap.official_14d_count, 1);
            assert_eq!(snap.within_3d_count, 1);
            assert_eq!(snap.focus_todos.len(), 1);
            assert_eq!(snap.active_idea_count, 1);

            // 完成并记日志
            let (done_todo, log) = db.complete_todo_with_log(&todo_id, "2026-12-10").unwrap();
            assert_eq!(done_todo.status, TodoStatus::Done);
            assert!(log.content.contains("提交国社科结项鉴定材料"));

            // Cmd+K 全局搜索覆盖期刊、灵感、待办与外围模块导航
            let hits_j = db.global_search("历史研究", 5).unwrap();
            assert!(hits_j.iter().any(|h| h.kind == SearchEntityKind::Journal));

            let hits_i = db.global_search("契约文书", 5).unwrap();
            assert!(hits_i.iter().any(|h| h.kind == SearchEntityKind::Idea));

            let hits_teaching = db.global_search("教学", 5).unwrap();
            assert!(hits_teaching
                .iter()
                .any(|h| h.target_route == NavRoute::Teaching));
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

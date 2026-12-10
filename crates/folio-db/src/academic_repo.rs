use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{NaiveDate, Utc};
use folio_core::{
    compute_score_bucket, decide_sync_action, evaluate_project_closing, group_topic_notes,
    map_project_stage, map_writing_stage, parse_flexible_ymd, parse_related_codes,
    sort_timeline_events, strip_book_marks, Achievement, AssessmentHardCondition,
    AssessmentProfile, AssessmentScoringRule, BookChapter, BundleAssessmentProfile, Idea,
    LedgerEntityType, LedgerItem, LedgerOverview, LedgerStage, LedgerTimelineEvent,
    NewAchievementInput, NewBookChapterInput, NewIdeaInput, NewProjectInput,
    NewSubmissionRoundInput, NewWritingInput, Project, ProjectAchievementLink,
    ProjectClosingEvaluation, ProjectClosingRequirement, ProjectFundingOverview, ProjectMember,
    ProjectProposalIteration, ProjectSubtask, ProjectTimeCard, ResearchLineDef, ScoreSummary,
    SubmissionRound, SyncOp, TopicNote, TopicNoteGroup, Visibility, Writing, WritingAuthorEntry,
    WritingFundingLink, WritingOutlineItem, WritingType, WritingTypeMeta, PROJECT_CATEGORIES,
};
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::{normalize_opt_ref, normalize_opt_str, FolioDb};

type AchievementProjectLinksMap = HashMap<String, Vec<(String, String, i32)>>;

impl FolioDb {
    // ========================================================================
    // 1. 研究主线与自定义课题类别（user_preferences）
    // ========================================================================

    pub fn research_lines(&self) -> DbResult<Vec<ResearchLineDef>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT research_lines FROM user_preferences WHERE user_id = ?1",
                params![self.user_id],
                |r| r.get(0),
            )
            .optional()?;
        let lines: Vec<ResearchLineDef> = raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Ok(lines)
    }

    pub fn set_research_lines(&self, lines: &[ResearchLineDef]) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE user_preferences SET research_lines = ?1, updated_at = ?2 WHERE user_id = ?3",
            params![serde_json::to_string(lines)?, now, self.user_id],
        )?;
        Ok(())
    }

    pub fn custom_project_categories(&self) -> DbResult<Vec<String>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT custom_project_categories FROM user_preferences WHERE user_id = ?1",
                params![self.user_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    pub fn set_custom_project_categories(&self, cats: &[String]) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE user_preferences SET custom_project_categories = ?1, updated_at = ?2 WHERE user_id = ?3",
            params![serde_json::to_string(cats)?, now, self.user_id],
        )?;
        Ok(())
    }

    pub fn all_project_categories(&self) -> DbResult<Vec<String>> {
        let mut all: Vec<String> = PROJECT_CATEGORIES.iter().map(|s| (*s).to_string()).collect();
        for c in self.custom_project_categories()? {
            if !c.trim().is_empty() && !all.iter().any(|x| x == c.trim()) {
                all.push(c.trim().to_string());
            }
        }
        Ok(all)
    }

    // ========================================================================
    // 2. 课题项目管理（Projects + 子任务 + 结项硬指标自动核验）
    // ========================================================================

    pub fn list_projects(&self) -> DbResult<Vec<Project>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                p.id, p.title, p.approval_number, p.category, p.level, p.discipline,
                p.status, p.visibility, p.group_id, p.pi_user_id, p.pi_name, p.members_json,
                p.proposal_year, p.start_date, p.official_end_date, p.is_extended, p.extended_end_date,
                p.core_question, p.framework_summary, p.expected_output_form, p.exemption_rule_note,
                p.closing_requirements, p.proposal_history, p.funding_overview, p.source_idea_id,
                p.zotero_collection_key, p.evaluation_grade, p.short_code, p.research_line,
                p.assessment_points, p.points_confirmed, p.related_codes, p.events_json,
                COALESCE(s.is_pinned, 0), p.created_by, p.created_at, p.updated_at, p.deleted_at
             FROM projects p
             LEFT JOIN user_entity_states s
               ON s.user_id = ?1 AND s.entity_type = 'project' AND s.entity_id = p.id
             WHERE p.deleted_at IS NULL
             ORDER BY COALESCE(s.is_pinned, 0) DESC,
                      CASE WHEN p.short_code = '' THEN 1 ELSE 0 END ASC,
                      p.short_code ASC,
                      p.updated_at DESC",
        )?;
        let rows = stmt.query_map(params![self.user_id], Self::map_project_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_project_including_deleted(&self, id: &str) -> DbResult<Project> {
        self.conn
            .query_row(
                "SELECT
                    p.id, p.title, p.approval_number, p.category, p.level, p.discipline,
                    p.status, p.visibility, p.group_id, p.pi_user_id, p.pi_name, p.members_json,
                    p.proposal_year, p.start_date, p.official_end_date, p.is_extended, p.extended_end_date,
                    p.core_question, p.framework_summary, p.expected_output_form, p.exemption_rule_note,
                    p.closing_requirements, p.proposal_history, p.funding_overview, p.source_idea_id,
                    p.zotero_collection_key, p.evaluation_grade, p.short_code, p.research_line,
                    p.assessment_points, p.points_confirmed, p.related_codes, p.events_json,
                    COALESCE(s.is_pinned, 0), p.created_by, p.created_at, p.updated_at, p.deleted_at
                 FROM projects p
                 LEFT JOIN user_entity_states s
                   ON s.user_id = ?1 AND s.entity_type = 'project' AND s.entity_id = p.id
                 WHERE p.id = ?2",
                params![self.user_id, id],
                Self::map_project_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("课题项目不存在: {id}")))
    }

    fn map_project_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
        let vis_str: String = row.get(7)?;
        let members_str: String = row.get(11)?;
        let closing_str: String = row.get(21)?;
        let prop_str: String = row.get(22)?;
        let fund_str: String = row.get(23)?;
        let pts_f: f64 = row.get(29)?;
        let events_str: String = row.get(32)?;

        let members: Vec<ProjectMember> = serde_json::from_str(&members_str).unwrap_or_default();
        let closing_requirements: Vec<ProjectClosingRequirement> =
            if closing_str.trim() == "{}" || closing_str.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str(&closing_str).unwrap_or_default()
            };
        let proposal_history: Vec<ProjectProposalIteration> =
            serde_json::from_str(&prop_str).unwrap_or_default();
        let funding_overview: ProjectFundingOverview =
            serde_json::from_str(&fund_str).unwrap_or_default();
        let events: Vec<LedgerTimelineEvent> =
            serde_json::from_str(&events_str).unwrap_or_default();

        Ok(Project {
            id: row.get(0)?,
            title: row.get(1)?,
            approval_number: row.get(2)?,
            category: row.get(3)?,
            level: row.get(4)?,
            discipline: row.get(5)?,
            status: row.get(6)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(8)?),
            pi_user_id: normalize_opt_str(row.get(9)?),
            pi_name: row.get(10)?,
            members,
            proposal_year: row.get(12)?,
            start_date: normalize_opt_str(row.get(13)?),
            official_end_date: normalize_opt_str(row.get(14)?),
            is_extended: row.get::<_, i64>(15)? != 0,
            extended_end_date: normalize_opt_str(row.get(16)?),
            core_question: row.get(17)?,
            framework_summary: row.get(18)?,
            expected_output_form: row.get(19)?,
            exemption_rule_note: row.get(20)?,
            closing_requirements,
            proposal_history,
            funding_overview,
            source_idea_id: normalize_opt_str(row.get(24)?),
            zotero_collection_key: row.get(25)?,
            evaluation_grade: row.get(26)?,
            short_code: row.get(27)?,
            research_line: row.get(28)?,
            assessment_points: pts_f.round() as i32,
            points_confirmed: row.get::<_, i64>(30)? != 0,
            related_codes: row.get(31)?,
            events,
            is_pinned: row.get::<_, i64>(33)? != 0,
            created_by: row.get(34)?,
            created_at: row.get(35)?,
            updated_at: row.get(36)?,
            deleted_at: normalize_opt_str(row.get(37)?),
        })
    }

    pub fn create_project(&mut self, input: &NewProjectInput) -> DbResult<Project> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("课题名称不能为空".to_string()));
        }
        let scholar = self.scholar_profile()?;
        let id = format!("proj-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let short_code = if input.short_code.trim().is_empty() {
            self.next_auto_short_code("projects", "J")?
        } else {
            input.short_code.trim().to_uppercase()
        };

        let mut members = input.members.clone();
        if !members.iter().any(|m| m.name == scholar.name) {
            members.insert(
                0,
                ProjectMember {
                    user_id: Some(scholar.id.clone()),
                    name: scholar.name.clone(),
                    role: "主持人".to_string(),
                    subtopic: None,
                },
            );
        }

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO projects (
                id, title, approval_number, category, level, discipline, status, visibility,
                pi_user_id, pi_name, members_json, proposal_year, start_date, official_end_date,
                core_question, framework_summary, expected_output_form, exemption_rule_note,
                closing_requirements, funding_overview, short_code, research_line,
                assessment_points, points_confirmed, related_codes, events_json,
                created_by, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18,
                ?19, ?20, ?21, ?22,
                ?23, ?24, ?25, ?26,
                ?27, ?28, ?28
            )",
            params![
                id,
                title,
                input.approval_number.trim(),
                input.category.trim(),
                input.level.trim(),
                input.discipline.trim(),
                input.status.trim(),
                input.visibility.as_str(),
                user_id,
                scholar.name,
                serde_json::to_string(&members)?,
                input.proposal_year,
                normalize_opt_ref(input.start_date.as_deref()),
                normalize_opt_ref(input.official_end_date.as_deref()),
                input.core_question.trim(),
                input.framework_summary.trim(),
                input.expected_output_form.trim(),
                input.exemption_rule_note.trim(),
                serde_json::to_string(&input.closing_requirements)?,
                serde_json::to_string(&input.funding_overview)?,
                short_code,
                input.research_line.trim(),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                serde_json::to_string(&input.events)?,
                user_id,
                now,
            ],
        )?;

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            let payload = serde_json::json!({ "id": id, "title": title, "status": input.status });
            Self::append_outbox_tx(
                &tx,
                None,
                input.visibility,
                "project",
                &id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_project_including_deleted(&id)
    }

    pub fn update_project(&mut self, id: &str, input: &NewProjectInput) -> DbResult<Project> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("课题名称不能为空".to_string()));
        }
        let prev = self.get_project_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE projects SET
                short_code = ?1, title = ?2, approval_number = ?3, category = ?4, level = ?5,
                discipline = ?6, status = ?7, proposal_year = ?8, start_date = ?9,
                official_end_date = ?10, core_question = ?11, framework_summary = ?12,
                expected_output_form = ?13, exemption_rule_note = ?14, closing_requirements = ?15,
                funding_overview = ?16, members_json = ?17, research_line = ?18,
                assessment_points = ?19, points_confirmed = ?20, related_codes = ?21,
                events_json = ?22, visibility = ?23, updated_at = ?24
             WHERE id = ?25",
            params![
                input.short_code.trim().to_uppercase(),
                title,
                input.approval_number.trim(),
                input.category.trim(),
                input.level.trim(),
                input.discipline.trim(),
                input.status.trim(),
                input.proposal_year,
                normalize_opt_ref(input.start_date.as_deref()),
                normalize_opt_ref(input.official_end_date.as_deref()),
                input.core_question.trim(),
                input.framework_summary.trim(),
                input.expected_output_form.trim(),
                input.exemption_rule_note.trim(),
                serde_json::to_string(&input.closing_requirements)?,
                serde_json::to_string(&input.funding_overview)?,
                serde_json::to_string(&input.members)?,
                input.research_line.trim(),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                serde_json::to_string(&input.events)?,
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
            let payload = serde_json::json!({ "id": id, "title": title, "status": input.status });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "project",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_project_including_deleted(id)
    }

    pub fn soft_delete_project(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_project_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE projects SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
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
                "project",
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

    pub fn toggle_entity_pin(&self, entity_type: &str, entity_id: &str) -> DbResult<bool> {
        let now = Utc::now().to_rfc3339();
        let current: Option<i64> = self
            .conn
            .query_row(
                "SELECT is_pinned FROM user_entity_states
                 WHERE user_id = ?1 AND entity_type = ?2 AND entity_id = ?3",
                params![self.user_id, entity_type, entity_id],
                |r| r.get(0),
            )
            .optional()?;
        let next = current.unwrap_or(0) == 0;
        let state_id = format!("ues-{}-{entity_type}-{entity_id}", self.user_id);
        self.conn.execute(
            "INSERT INTO user_entity_states (id, user_id, entity_type, entity_id, is_pinned, pinned_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(user_id, entity_type, entity_id)
             DO UPDATE SET is_pinned = excluded.is_pinned, pinned_at = excluded.pinned_at, updated_at = excluded.updated_at",
            params![
                state_id,
                self.user_id,
                entity_type,
                entity_id,
                if next { 1 } else { 0 },
                if next { Some(now.clone()) } else { None },
                now,
            ],
        )?;
        Ok(next)
    }

    pub fn list_project_subtasks(&self, project_id: &str) -> DbResult<Vec<ProjectSubtask>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, title, assignee_id, assignee_name, status, due_date, notes, sort_order, created_at
             FROM project_subtasks
             WHERE project_id = ?1
             ORDER BY sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |r| {
            Ok(ProjectSubtask {
                id: r.get(0)?,
                project_id: r.get(1)?,
                title: r.get(2)?,
                assignee_id: normalize_opt_str(r.get(3)?),
                assignee_name: r.get(4)?,
                status: r.get(5)?,
                due_date: normalize_opt_str(r.get(6)?),
                notes: r.get(7)?,
                sort_order: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn add_project_subtask(
        &self,
        project_id: &str,
        title: &str,
        due_date: Option<&str>,
    ) -> DbResult<ProjectSubtask> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(DbError::Validation("子任务标题不能为空".to_string()));
        }
        let scholar = self.scholar_profile()?;
        let id = format!("psub-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        let next_order: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM project_subtasks WHERE project_id = ?1",
                params![project_id],
                |r| r.get(0),
            )
            .unwrap_or(1);

        self.conn.execute(
            "INSERT INTO project_subtasks (
                id, project_id, title, assignee_id, assignee_name, status, due_date, notes, sort_order, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, '待启动', ?6, '', ?7, ?8)",
            params![
                id,
                project_id,
                clean,
                scholar.id,
                scholar.name,
                normalize_opt_ref(due_date),
                next_order,
                now,
            ],
        )?;
        self.refresh_shared_parent_outbox("project", project_id, SyncOp::Upsert)?;
        Ok(ProjectSubtask {
            id,
            project_id: project_id.to_string(),
            title: clean.to_string(),
            assignee_id: Some(scholar.id),
            assignee_name: scholar.name,
            status: "待启动".to_string(),
            due_date: normalize_opt_ref(due_date).map(|s| s.to_string()),
            notes: String::new(),
            sort_order: next_order,
            created_at: now,
        })
    }

    pub fn cycle_project_subtask_status(&self, subtask_id: &str) -> DbResult<()> {
        let (project_id, cur): (String, String) = self.conn.query_row(
            "SELECT project_id, status FROM project_subtasks WHERE id = ?1",
            params![subtask_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let next = match cur.as_str() {
            "待启动" => "进行中",
            "进行中" => "已完成",
            _ => "待启动",
        };
        self.conn.execute(
            "UPDATE project_subtasks SET status = ?1 WHERE id = ?2",
            params![next, subtask_id],
        )?;
        self.refresh_shared_parent_outbox("project", &project_id, SyncOp::Upsert)?;
        Ok(())
    }

    pub fn delete_project_subtask(&self, subtask_id: &str) -> DbResult<()> {
        let project_id: Option<String> = self
            .conn
            .query_row(
                "SELECT project_id FROM project_subtasks WHERE id = ?1",
                params![subtask_id],
                |r| r.get(0),
            )
            .optional()?;
        self.conn.execute(
            "DELETE FROM project_subtasks WHERE id = ?1",
            params![subtask_id],
        )?;
        if let Some(pid) = project_id {
            self.refresh_shared_parent_outbox("project", &pid, SyncOp::Upsert)?;
        }
        Ok(())
    }

    /// 课题结项硬指标实时对账（聚合关联成果、在审/在写稿件与投审稿轮次）
    pub fn evaluate_project_closing_db(
        &self,
        project_id: &str,
    ) -> DbResult<ProjectClosingEvaluation> {
        let project = self.get_project_including_deleted(project_id)?;
        let all_achievements = self.list_achievements()?;
        let ach_by_id: HashMap<String, Achievement> = all_achievements
            .into_iter()
            .map(|a| (a.id.clone(), a))
            .collect();

        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, achievement_id, funding_rank, note, created_at
             FROM project_achievements WHERE project_id = ?1",
        )?;
        let link_rows = stmt.query_map(params![project_id], |r| {
            Ok(ProjectAchievementLink {
                id: r.get(0)?,
                project_id: r.get(1)?,
                achievement_id: r.get(2)?,
                funding_rank: r.get(3)?,
                note: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        let mut linked_achievements = Vec::new();
        for lr in link_rows {
            let link = lr?;
            if let Some(ach) = ach_by_id.get(&link.achievement_id) {
                linked_achievements.push((link, ach.clone()));
            }
        }

        let linked_writings: Vec<Writing> = self
            .list_writings()?
            .into_iter()
            .filter(|w| w.funding_links.iter().any(|f| f.project_id == project_id))
            .collect();

        let rounds_map = self.list_all_submission_rounds_map()?;
        Ok(evaluate_project_closing(
            &project,
            &linked_achievements,
            &linked_writings,
            &rounds_map,
        ))
    }

    // ========================================================================
    // 3. 写作管理（Writings + 投审稿轮次 + 专著章节 + 话题想法流）
    // ========================================================================

    pub fn list_writings(&self) -> DbResult<Vec<Writing>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                w.id, w.title, w.subtitle, w.writing_type, w.status, w.visibility, w.group_id,
                w.language, w.target_words, w.current_words, w.lead_author_id, w.lead_author_name,
                w.co_authors, w.funding_links, w.source_idea_id, w.zotero_collection_key,
                w.abstract_draft, w.outline_items, w.current_blocker, w.next_action,
                w.internal_target_date, w.official_deadline, w.external_doc_url, w.type_meta,
                w.promoted_achievement_id, w.short_code, w.research_line, w.is_active_focus,
                w.estimated_weeks, w.assessment_points, w.points_confirmed, w.related_codes,
                w.venue_tier_note, w.events_json, COALESCE(s.is_pinned, 0),
                w.created_by, w.created_at, w.updated_at, w.deleted_at
             FROM writings w
             LEFT JOIN user_entity_states s
               ON s.user_id = ?1 AND s.entity_type = 'writing' AND s.entity_id = w.id
             WHERE w.deleted_at IS NULL
             ORDER BY COALESCE(s.is_pinned, 0) DESC,
                      w.is_active_focus DESC,
                      w.updated_at DESC",
        )?;
        let rows = stmt.query_map(params![self.user_id], Self::map_writing_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_writing_including_deleted(&self, id: &str) -> DbResult<Writing> {
        self.conn
            .query_row(
                "SELECT
                    w.id, w.title, w.subtitle, w.writing_type, w.status, w.visibility, w.group_id,
                    w.language, w.target_words, w.current_words, w.lead_author_id, w.lead_author_name,
                    w.co_authors, w.funding_links, w.source_idea_id, w.zotero_collection_key,
                    w.abstract_draft, w.outline_items, w.current_blocker, w.next_action,
                    w.internal_target_date, w.official_deadline, w.external_doc_url, w.type_meta,
                    w.promoted_achievement_id, w.short_code, w.research_line, w.is_active_focus,
                    w.estimated_weeks, w.assessment_points, w.points_confirmed, w.related_codes,
                    w.venue_tier_note, w.events_json, COALESCE(s.is_pinned, 0),
                    w.created_by, w.created_at, w.updated_at, w.deleted_at
                 FROM writings w
                 LEFT JOIN user_entity_states s
                   ON s.user_id = ?1 AND s.entity_type = 'writing' AND s.entity_id = w.id
                 WHERE w.id = ?2",
                params![self.user_id, id],
                Self::map_writing_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("写作稿件不存在: {id}")))
    }

    fn map_writing_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Writing> {
        let wt_str: String = row.get(3)?;
        let vis_str: String = row.get(5)?;
        let co_str: String = row.get(12)?;
        let fund_str: String = row.get(13)?;
        let outline_str: String = row.get(17)?;
        let meta_str: String = row.get(23)?;
        let pts_f: f64 = row.get(29)?;
        let events_str: String = row.get(33)?;

        let co_authors: Vec<WritingAuthorEntry> =
            serde_json::from_str(&co_str).unwrap_or_default();
        let funding_links: Vec<WritingFundingLink> =
            serde_json::from_str(&fund_str).unwrap_or_default();
        let outline_items: Vec<WritingOutlineItem> =
            serde_json::from_str(&outline_str).unwrap_or_default();
        let type_meta: WritingTypeMeta = serde_json::from_str(&meta_str).unwrap_or_default();
        let events: Vec<LedgerTimelineEvent> =
            serde_json::from_str(&events_str).unwrap_or_default();

        Ok(Writing {
            id: row.get(0)?,
            title: row.get(1)?,
            subtitle: row.get(2)?,
            writing_type: wt_str.parse().unwrap_or(WritingType::JournalPaper),
            status: row.get(4)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(6)?),
            language: row.get(7)?,
            target_words: row.get(8)?,
            current_words: row.get(9)?,
            lead_author_id: normalize_opt_str(row.get(10)?),
            lead_author_name: row.get(11)?,
            co_authors,
            funding_links,
            source_idea_id: normalize_opt_str(row.get(14)?),
            zotero_collection_key: row.get(15)?,
            abstract_draft: row.get(16)?,
            outline_items,
            current_blocker: row.get(18)?,
            next_action: row.get(19)?,
            internal_target_date: normalize_opt_str(row.get(20)?),
            official_deadline: normalize_opt_str(row.get(21)?),
            external_doc_url: row.get(22)?,
            type_meta,
            promoted_achievement_id: normalize_opt_str(row.get(24)?),
            short_code: row.get(25)?,
            research_line: row.get(26)?,
            is_active_focus: row.get::<_, i64>(27)? != 0,
            estimated_weeks: row.get(28)?,
            assessment_points: pts_f.round() as i32,
            points_confirmed: row.get::<_, i64>(30)? != 0,
            related_codes: row.get(31)?,
            venue_tier_note: row.get(32)?,
            events,
            is_pinned: row.get::<_, i64>(34)? != 0,
            created_by: row.get(35)?,
            created_at: row.get(36)?,
            updated_at: row.get(37)?,
            deleted_at: normalize_opt_str(row.get(38)?),
        })
    }

    pub fn create_writing(&mut self, input: &NewWritingInput) -> DbResult<Writing> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("写作稿件标题不能为空".to_string()));
        }
        if input.is_active_focus {
            self.enforce_wip_focus_limit(None)?;
        }
        let scholar = self.scholar_profile()?;
        let id = format!("wrt-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let short_code = if input.short_code.trim().is_empty() {
            self.next_auto_short_code("writings", input.writing_type.gbt_code())?
        } else {
            input.short_code.trim().to_uppercase()
        };

        let mut co_authors = input.co_authors.clone();
        if co_authors.is_empty() {
            co_authors.push(WritingAuthorEntry {
                user_id: Some(scholar.id.clone()),
                name: scholar.name.clone(),
                order: 1,
                is_corresponding: true,
                contribution: Some("独立作者".to_string()),
            });
        }

        let status = if input.status.trim().is_empty() {
            input.writing_type.statuses()[0]
        } else {
            input.status.trim()
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO writings (
                id, title, subtitle, writing_type, status, visibility, language,
                target_words, current_words, lead_author_id, lead_author_name,
                co_authors, funding_links, abstract_draft, current_blocker, next_action,
                internal_target_date, official_deadline, type_meta, short_code, research_line,
                is_active_focus, estimated_weeks, assessment_points, points_confirmed,
                related_codes, venue_tier_note, events_json, created_by, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20, ?21,
                ?22, ?23, ?24, ?25,
                ?26, ?27, ?28, ?29, ?30, ?30
            )",
            params![
                id,
                title,
                input.subtitle.trim(),
                input.writing_type.as_str(),
                status,
                input.visibility.as_str(),
                if input.language.trim().is_empty() {
                    "中文"
                } else {
                    input.language.trim()
                },
                input.target_words.max(0),
                input.current_words.max(0),
                user_id,
                scholar.name,
                serde_json::to_string(&co_authors)?,
                serde_json::to_string(&input.funding_links)?,
                input.abstract_draft.trim(),
                input.current_blocker.trim(),
                input.next_action.trim(),
                normalize_opt_ref(input.internal_target_date.as_deref()),
                normalize_opt_ref(input.official_deadline.as_deref()),
                serde_json::to_string(&input.type_meta)?,
                short_code,
                input.research_line.trim(),
                if input.is_active_focus { 1 } else { 0 },
                input.estimated_weeks.max(0),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                input.venue_tier_note.trim(),
                serde_json::to_string(&input.events)?,
                user_id,
                now,
            ],
        )?;

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            let payload = serde_json::json!({ "id": id, "title": title, "status": status });
            Self::append_outbox_tx(
                &tx,
                None,
                input.visibility,
                "writing",
                &id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_writing_including_deleted(&id)
    }

    pub fn update_writing(&mut self, id: &str, input: &NewWritingInput) -> DbResult<Writing> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("写作稿件标题不能为空".to_string()));
        }
        let prev = self.get_writing_including_deleted(id)?;
        if input.is_active_focus && !prev.is_active_focus {
            self.enforce_wip_focus_limit(Some(id))?;
        }
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE writings SET
                short_code = ?1, title = ?2, subtitle = ?3, writing_type = ?4, status = ?5,
                language = ?6, target_words = ?7, current_words = ?8, co_authors = ?9,
                funding_links = ?10, abstract_draft = ?11, current_blocker = ?12,
                next_action = ?13, internal_target_date = ?14, official_deadline = ?15,
                type_meta = ?16, research_line = ?17, is_active_focus = ?18,
                estimated_weeks = ?19, assessment_points = ?20, points_confirmed = ?21,
                related_codes = ?22, venue_tier_note = ?23, events_json = ?24,
                visibility = ?25, updated_at = ?26
             WHERE id = ?27",
            params![
                input.short_code.trim().to_uppercase(),
                title,
                input.subtitle.trim(),
                input.writing_type.as_str(),
                input.status.trim(),
                input.language.trim(),
                input.target_words.max(0),
                input.current_words.max(0),
                serde_json::to_string(&input.co_authors)?,
                serde_json::to_string(&input.funding_links)?,
                input.abstract_draft.trim(),
                input.current_blocker.trim(),
                input.next_action.trim(),
                normalize_opt_ref(input.internal_target_date.as_deref()),
                normalize_opt_ref(input.official_deadline.as_deref()),
                serde_json::to_string(&input.type_meta)?,
                input.research_line.trim(),
                if input.is_active_focus { 1 } else { 0 },
                input.estimated_weeks.max(0),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                input.venue_tier_note.trim(),
                serde_json::to_string(&input.events)?,
                input.visibility.as_str(),
                now,
                id,
            ],
        )?;

        // 若已晋升为成果，同步更新对应成果的事件、分值与项目资助排位
        if let Some(ach_id) = &prev.promoted_achievement_id {
            tx.execute(
                "UPDATE achievements SET
                    short_code = ?1, research_line = ?2, assessment_points = ?3,
                    points_confirmed = ?4, related_codes = ?5, events_json = ?6, updated_at = ?7
                 WHERE id = ?8",
                params![
                    input.short_code.trim().to_uppercase(),
                    input.research_line.trim(),
                    input.assessment_points as f64,
                    if input.points_confirmed { 1 } else { 0 },
                    input.related_codes.trim(),
                    serde_json::to_string(&input.events)?,
                    now,
                    ach_id,
                ],
            )?;
            tx.execute(
                "DELETE FROM project_achievements WHERE achievement_id = ?1",
                params![ach_id],
            )?;
            for fl in &input.funding_links {
                let pa_id = format!("pa-{}", &Uuid::new_v4().simple().to_string()[..12]);
                tx.execute(
                    "INSERT OR IGNORE INTO project_achievements (id, project_id, achievement_id, funding_rank, note, created_at)
                     VALUES (?1, ?2, ?3, ?4, '', ?5)",
                    params![pa_id, fl.project_id, ach_id, fl.rank, now],
                )?;
            }
        }

        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            input.visibility,
            prev.deleted_at.is_some(),
            prev.deleted_at.is_some(),
        ) {
            let payload = serde_json::json!({ "id": id, "title": title, "status": input.status });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "writing",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;

        // 若状态刚切换为终态发表/归档且尚未转入成果认定库，自动幂等晋升（学位论文除外）
        if prev.promoted_achievement_id.is_none()
            && matches!(
                input.status.trim(),
                "正式发表" | "付印出版" | "认定归档" | "已宣读/收入论文集"
            )
        {
            let _ = self.promote_writing_to_achievement(id, None, None)?;
        }

        self.get_writing_including_deleted(id)
    }

    pub fn toggle_writing_active_focus(&self, id: &str) -> DbResult<Writing> {
        let w = self.get_writing_including_deleted(id)?;
        let next = !w.is_active_focus;
        if next {
            self.enforce_wip_focus_limit(Some(id))?;
        }
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE writings SET is_active_focus = ?1, updated_at = ?2 WHERE id = ?3",
            params![if next { 1 } else { 0 }, now, id],
        )?;
        self.get_writing_including_deleted(id)
    }

    fn enforce_wip_focus_limit(&self, exclude_id: Option<&str>) -> DbResult<()> {
        let active: Vec<Writing> = self
            .list_writings()?
            .into_iter()
            .filter(|w| {
                if Some(w.id.as_str()) == exclude_id || !w.is_active_focus {
                    return false;
                }
                let st = map_writing_stage(&w.status);
                !matches!(st, LedgerStage::Done | LedgerStage::Wait)
            })
            .collect();
        if active.len() >= 2 {
            let names: Vec<String> = active
                .iter()
                .map(|w| {
                    if !w.short_code.is_empty() {
                        format!("[{}] {}", w.short_code, w.title)
                    } else {
                        w.title.clone()
                    }
                })
                .collect();
            return Err(DbError::Validation(format!(
                "主攻在写稿件（WIP）上限为 2 篇，当前已有：{}",
                names.join("、")
            )));
        }
        Ok(())
    }

    pub fn soft_delete_writing(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_writing_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE writings SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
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
                "writing",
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

    // 投审稿轮次
    pub fn list_submission_rounds(&self, writing_id: &str) -> DbResult<Vec<SubmissionRound>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, writing_id, round_number, journal_id, journal_name, journal_tier_snapshot,
                target_column, submitted_at, submission_channel, manuscript_code, review_stage,
                peer_reviewer_count, result, revision_deadline, decision_date,
                reviewer_comments, response_letter, fee_note, created_at, updated_at
             FROM writing_submission_rounds
             WHERE writing_id = ?1
             ORDER BY round_number ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![writing_id], Self::map_submission_round_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_all_submission_rounds_map(&self) -> DbResult<BTreeMap<String, Vec<SubmissionRound>>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                id, writing_id, round_number, journal_id, journal_name, journal_tier_snapshot,
                target_column, submitted_at, submission_channel, manuscript_code, review_stage,
                peer_reviewer_count, result, revision_deadline, decision_date,
                reviewer_comments, response_letter, fee_note, created_at, updated_at
             FROM writing_submission_rounds
             ORDER BY round_number ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], Self::map_submission_round_row)?;
        let mut map: BTreeMap<String, Vec<SubmissionRound>> = BTreeMap::new();
        for r in rows {
            let sr = r?;
            map.entry(sr.writing_id.clone()).or_default().push(sr);
        }
        Ok(map)
    }

    fn map_submission_round_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SubmissionRound> {
        Ok(SubmissionRound {
            id: row.get(0)?,
            writing_id: row.get(1)?,
            round_number: row.get(2)?,
            journal_id: normalize_opt_str(row.get(3)?),
            journal_name: row.get(4)?,
            journal_tier_snapshot: row.get(5)?,
            target_column: row.get(6)?,
            submitted_at: normalize_opt_str(row.get(7)?),
            submission_channel: row.get(8)?,
            manuscript_code: row.get(9)?,
            review_stage: row.get(10)?,
            peer_reviewer_count: row.get(11)?,
            result: row.get(12)?,
            revision_deadline: normalize_opt_str(row.get(13)?),
            decision_date: normalize_opt_str(row.get(14)?),
            reviewer_comments: row.get(15)?,
            response_letter: row.get(16)?,
            fee_note: row.get(17)?,
            created_at: row.get(18)?,
            updated_at: row.get(19)?,
        })
    }

    pub fn add_submission_round(
        &mut self,
        writing_id: &str,
        input: &NewSubmissionRoundInput,
    ) -> DbResult<SubmissionRound> {
        let clean_name = strip_book_marks(&input.journal_name);
        if clean_name.is_empty() && input.journal_id.is_none() {
            return Err(DbError::Validation("投稿期刊名称不能为空".to_string()));
        }

        // 自动匹配本地 879 期刊目录以快照校定级别
        let matched_journal = if let Some(jid) = &input.journal_id {
            self.get_journal(jid).ok()
        } else {
            self.find_journal_by_name(&clean_name)?
        };

        let resolved_jid = matched_journal.as_ref().map(|j| j.id.clone());
        let resolved_name = matched_journal
            .as_ref()
            .map(|j| j.name.clone())
            .unwrap_or(clean_name);
        let resolved_tier = if !input.journal_tier_snapshot.trim().is_empty() {
            input.journal_tier_snapshot.trim().to_string()
        } else if let Some(j) = &matched_journal {
            j.display_badge()
        } else {
            String::new()
        };

        let next_round: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(round_number), 0) + 1 FROM writing_submission_rounds WHERE writing_id = ?1",
                params![writing_id],
                |r| r.get(0),
            )
            .unwrap_or(1);

        let id = format!("sround-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let now = Utc::now().to_rfc3339();
        let stage = if input.review_stage.trim().is_empty() {
            "收稿确认"
        } else {
            input.review_stage.trim()
        };
        let result = if input.result.trim().is_empty() {
            "审稿中"
        } else {
            input.result.trim()
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO writing_submission_rounds (
                id, writing_id, round_number, journal_id, journal_name, journal_tier_snapshot,
                target_column, submitted_at, submission_channel, manuscript_code, review_stage,
                result, revision_deadline, decision_date, reviewer_comments, response_letter,
                created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16,
                ?17, ?17
            )",
            params![
                id,
                writing_id,
                next_round,
                resolved_jid,
                resolved_name,
                resolved_tier,
                input.target_column.trim(),
                normalize_opt_ref(input.submitted_at.as_deref()),
                input.submission_channel.trim(),
                input.manuscript_code.trim(),
                stage,
                result,
                normalize_opt_ref(input.revision_deadline.as_deref()),
                normalize_opt_ref(input.decision_date.as_deref()),
                input.reviewer_comments.trim(),
                input.response_letter.trim(),
                now,
            ],
        )?;

        // 自动联动父稿件状态与官方退修红标截止日
        let synced_status = match result {
            "外审大修" | "外审小修" => Some("退修"),
            "拟录用" | "正式录用" => Some("录用待刊"),
            "审稿中" => Some("审稿中"),
            _ => None,
        };
        if let Some(st) = synced_status {
            tx.execute(
                "UPDATE writings SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![st, now, writing_id],
            )?;
        }
        if let Some(rev_due) = normalize_opt_ref(input.revision_deadline.as_deref()) {
            tx.execute(
                "UPDATE writings SET official_deadline = ?1, updated_at = ?2 WHERE id = ?3",
                params![rev_due, now, writing_id],
            )?;
        }
        tx.commit()?;
        self.refresh_shared_parent_outbox("writing", writing_id, SyncOp::Upsert)?;

        let rounds = self.list_submission_rounds(writing_id)?;
        rounds
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn delete_submission_round(&mut self, round_id: &str) -> DbResult<()> {
        let writing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT writing_id FROM writing_submission_rounds WHERE id = ?1",
                params![round_id],
                |r| r.get(0),
            )
            .optional()?;

        let Some(wid) = writing_id else {
            return Ok(());
        };
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM writing_submission_rounds WHERE id = ?1",
            params![round_id],
        )?;
        let remaining_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM writing_submission_rounds
                 WHERE writing_id = ?1 ORDER BY round_number ASC, created_at ASC",
            )?;
            let rows = stmt.query_map(params![wid], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for r in rows {
                ids.push(r?);
            }
            ids
        };
        for (idx, rid) in remaining_ids.iter().enumerate() {
            tx.execute(
                "UPDATE writing_submission_rounds SET round_number = ?1 WHERE id = ?2",
                params![(idx + 1) as i32, rid],
            )?;
        }
        tx.commit()?;
        self.refresh_shared_parent_outbox("writing", &wid, SyncOp::Upsert)?;
        Ok(())
    }
    pub fn list_book_chapters(&self, writing_id: &str) -> DbResult<Vec<BookChapter>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, writing_id, chapter_number, title, author_name, planned_words, actual_words, status, updated_at
             FROM writing_book_chapters
             WHERE writing_id = ?1
             ORDER BY chapter_number ASC",
        )?;
        let rows = stmt.query_map(params![writing_id], |r| {
            Ok(BookChapter {
                id: r.get(0)?,
                writing_id: r.get(1)?,
                chapter_number: r.get(2)?,
                title: r.get(3)?,
                author_name: r.get(4)?,
                planned_words: r.get(5)?,
                actual_words: r.get(6)?,
                status: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn add_book_chapter(
        &self,
        writing_id: &str,
        input: &NewBookChapterInput,
    ) -> DbResult<BookChapter> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("章节标题不能为空".to_string()));
        }
        let id = format!("bchap-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        let status = if input.status.trim().is_empty() {
            "未开始"
        } else {
            input.status.trim()
        };

        self.conn.execute(
            "INSERT INTO writing_book_chapters (
                id, writing_id, chapter_number, title, author_name, planned_words, actual_words, status, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                writing_id,
                input.chapter_number,
                title,
                input.author_name.trim(),
                input.planned_words.max(0),
                input.actual_words.max(0),
                status,
                now,
            ],
        )?;
        self.rollup_book_chapter_words(writing_id)?;
        self.refresh_shared_parent_outbox("writing", writing_id, SyncOp::Upsert)?;

        Ok(BookChapter {
            id,
            writing_id: writing_id.to_string(),
            chapter_number: input.chapter_number,
            title: title.to_string(),
            author_name: input.author_name.trim().to_string(),
            planned_words: input.planned_words.max(0),
            actual_words: input.actual_words.max(0),
            status: status.to_string(),
            updated_at: now,
        })
    }

    pub fn update_book_chapter(
        &self,
        chapter_id: &str,
        planned_words: i32,
        actual_words: i32,
        status: &str,
    ) -> DbResult<()> {
        let writing_id: String = self.conn.query_row(
            "SELECT writing_id FROM writing_book_chapters WHERE id = ?1",
            params![chapter_id],
            |r| r.get(0),
        )?;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE writing_book_chapters
             SET planned_words = ?1, actual_words = ?2, status = ?3, updated_at = ?4
             WHERE id = ?5",
            params![planned_words.max(0), actual_words.max(0), status, now, chapter_id],
        )?;
        self.rollup_book_chapter_words(&writing_id)?;
        self.refresh_shared_parent_outbox("writing", &writing_id, SyncOp::Upsert)?;
        Ok(())
    }

    pub fn delete_book_chapter(&self, chapter_id: &str) -> DbResult<()> {
        let writing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT writing_id FROM writing_book_chapters WHERE id = ?1",
                params![chapter_id],
                |r| r.get(0),
            )
            .optional()?;
        self.conn.execute(
            "DELETE FROM writing_book_chapters WHERE id = ?1",
            params![chapter_id],
        )?;
        if let Some(wid) = writing_id {
            self.rollup_book_chapter_words(&wid)?;
            self.refresh_shared_parent_outbox("writing", &wid, SyncOp::Upsert)?;
        }
        Ok(())
    }

    fn rollup_book_chapter_words(&self, writing_id: &str) -> DbResult<()> {
        let (sum_planned, sum_actual): (i32, i32) = self.conn.query_row(
            "SELECT COALESCE(SUM(planned_words), 0), COALESCE(SUM(actual_words), 0)
             FROM writing_book_chapters WHERE writing_id = ?1",
            params![writing_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let now = Utc::now().to_rfc3339();
        if sum_planned > 0 {
            self.conn.execute(
                "UPDATE writings SET target_words = ?1, current_words = ?2, updated_at = ?3 WHERE id = ?4",
                params![sum_planned, sum_actual, now, writing_id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE writings SET current_words = ?1, updated_at = ?2 WHERE id = ?3",
                params![sum_actual, now, writing_id],
            )?;
        }
        Ok(())
    }

    // 话题想法流（entity_topic_notes）
    pub fn list_topic_note_groups(
        &self,
        entity_type: &str,
        entity_id: &str,
    ) -> DbResult<Vec<TopicNoteGroup>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_type, entity_id, topic, content, is_adopted,
                    promoted_idea_id, author_id, author_name, created_at, updated_at
             FROM entity_topic_notes
             WHERE entity_type = ?1 AND entity_id = ?2
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![entity_type, entity_id], |r| {
            Ok(TopicNote {
                id: r.get(0)?,
                entity_type: r.get(1)?,
                entity_id: r.get(2)?,
                topic: r.get(3)?,
                content: r.get(4)?,
                is_adopted: r.get::<_, i64>(5)? != 0,
                promoted_idea_id: normalize_opt_str(r.get(6)?),
                author_id: r.get(7)?,
                author_name: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        let mut notes = Vec::new();
        for r in rows {
            notes.push(r?);
        }
        Ok(group_topic_notes(notes))
    }

    pub fn append_topic_note(
        &self,
        entity_type: &str,
        entity_id: &str,
        topic: &str,
        content: &str,
    ) -> DbResult<TopicNote> {
        let clean_content = content.trim();
        if clean_content.is_empty() {
            return Err(DbError::Validation("延伸思考内容不能为空".to_string()));
        }
        let clean_topic = if topic.trim().is_empty() {
            "通用延伸思考"
        } else {
            topic.trim()
        };
        let scholar = self.scholar_profile()?;
        let id = format!("tnote-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO entity_topic_notes (
                id, entity_type, entity_id, topic, content, is_adopted,
                author_id, author_name, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?8)",
            params![
                id,
                entity_type,
                entity_id,
                clean_topic,
                clean_content,
                scholar.id,
                scholar.name,
                now
            ],
        )?;
        self.enqueue_topic_note_sync(entity_type, entity_id, &id, SyncOp::Upsert)?;
        Ok(TopicNote {
            id,
            entity_type: entity_type.to_string(),
            entity_id: entity_id.to_string(),
            topic: clean_topic.to_string(),
            content: clean_content.to_string(),
            is_adopted: false,
            promoted_idea_id: None,
            author_id: scholar.id,
            author_name: scholar.name,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn toggle_topic_note_adopted(&self, note_id: &str) -> DbResult<bool> {
        let (et, eid, cur): (String, String, i64) = self.conn.query_row(
            "SELECT entity_type, entity_id, is_adopted FROM entity_topic_notes WHERE id = ?1",
            params![note_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let next = cur == 0;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE entity_topic_notes SET is_adopted = ?1, updated_at = ?2 WHERE id = ?3",
            params![if next { 1 } else { 0 }, now, note_id],
        )?;
        self.enqueue_topic_note_sync(&et, &eid, note_id, SyncOp::Upsert)?;
        Ok(next)
    }

    pub fn delete_topic_note(&self, note_id: &str) -> DbResult<()> {
        let parent: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT entity_type, entity_id FROM entity_topic_notes WHERE id = ?1",
                params![note_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        self.conn.execute(
            "DELETE FROM entity_topic_notes WHERE id = ?1",
            params![note_id],
        )?;
        if let Some((et, eid)) = parent {
            self.enqueue_topic_note_sync(&et, &eid, note_id, SyncOp::SoftDelete)?;
        }
        Ok(())
    }

    /// 将单条话题想法流一键孵化为「选题灵感池」记录（幂等）
    pub fn promote_topic_note_to_idea(&mut self, note_id: &str) -> DbResult<Idea> {
        let note: TopicNote = self
            .conn
            .query_row(
                "SELECT id, entity_type, entity_id, topic, content, is_adopted,
                        promoted_idea_id, author_id, author_name, created_at, updated_at
                 FROM entity_topic_notes WHERE id = ?1",
                params![note_id],
                |r| {
                    Ok(TopicNote {
                        id: r.get(0)?,
                        entity_type: r.get(1)?,
                        entity_id: r.get(2)?,
                        topic: r.get(3)?,
                        content: r.get(4)?,
                        is_adopted: r.get::<_, i64>(5)? != 0,
                        promoted_idea_id: normalize_opt_str(r.get(6)?),
                        author_id: r.get(7)?,
                        author_name: r.get(8)?,
                        created_at: r.get(9)?,
                        updated_at: r.get(10)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("话题思考记录不存在: {note_id}")))?;

        if let Some(existing_idea_id) = &note.promoted_idea_id {
            if let Ok(existing) = self.get_idea_including_deleted(existing_idea_id) {
                if existing.deleted_at.is_none() {
                    return Ok(existing);
                }
            }
        }

        let parent_title = if note.entity_type == "project" {
            self.get_project_including_deleted(&note.entity_id)
                .map(|p| p.title)
                .unwrap_or_else(|_| "关联课题".to_string())
        } else {
            self.get_writing_including_deleted(&note.entity_id)
                .map(|w| w.title)
                .unwrap_or_else(|_| "关联稿件".to_string())
        };

        let first_line = note.content.lines().next().unwrap_or("").trim();
        let short_line = if first_line.chars().count() > 28 {
            format!("{}…", first_line.chars().take(28).collect::<String>())
        } else {
            first_line.to_string()
        };
        let idea_title = format!("【{}】{}", note.topic, short_line);
        let intended_output = if note.entity_type == "project" {
            "国家社科申报选题"
        } else {
            "期刊论文"
        };
        let parent_kind_zh = if note.entity_type == "project" {
            "课题项目"
        } else {
            "写作任务"
        };
        let source_note = format!(
            "衍生自{parent_kind_zh}《{parent_title}》· 话题「{}」（由 {} 记录）",
            note.topic, note.author_name
        );

        let idea = self.create_idea(&NewIdeaInput {
            title: idea_title,
            problem_statement: note.content,
            feasibility_note: String::new(),
            intended_output: intended_output.to_string(),
            source_note,
            maturity_stage: "灵光一现".to_string(),
            visibility: Visibility::Private,
            group_id: None,
            tags: vec![note.topic],
        })?;

        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE entity_topic_notes SET promoted_idea_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![idea.id, now, note_id],
        )?;
        Ok(idea)
    }

    // ========================================================================
    // 4. 成果认定库（Achievements + 从写作一键晋升 + CSV 导出）
    // ========================================================================

    pub fn list_achievements(&self) -> DbResult<Vec<Achievement>> {
        let project_links_map = self.load_achievement_project_links_map()?;
        let mut stmt = self.conn.prepare(
            "SELECT
                id, title, achievement_type, visibility, group_id, authors_text,
                first_affiliation, journal_id, venue_name, journal_tier_snapshot,
                published_date, published_year, volume_issue_pages, doi, notes,
                source_writing_id, short_code, research_line, assessment_points,
                points_confirmed, related_codes, events_json, created_by, created_at,
                updated_at, deleted_at
             FROM achievements
             WHERE deleted_at IS NULL
             ORDER BY COALESCE(published_year, 0) DESC,
                      COALESCE(published_date, '') DESC,
                      updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| Self::map_achievement_row(r, &project_links_map))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_achievement_including_deleted(&self, id: &str) -> DbResult<Achievement> {
        let project_links_map = self.load_achievement_project_links_map()?;
        self.conn
            .query_row(
                "SELECT
                    id, title, achievement_type, visibility, group_id, authors_text,
                    first_affiliation, journal_id, venue_name, journal_tier_snapshot,
                    published_date, published_year, volume_issue_pages, doi, notes,
                    source_writing_id, short_code, research_line, assessment_points,
                    points_confirmed, related_codes, events_json, created_by, created_at,
                    updated_at, deleted_at
                 FROM achievements WHERE id = ?1",
                params![id],
                |r| Self::map_achievement_row(r, &project_links_map),
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("成果不存在: {id}")))
    }

    fn load_achievement_project_links_map(&self) -> DbResult<AchievementProjectLinksMap> {
        let mut stmt = self.conn.prepare(
            "SELECT pa.achievement_id, pa.project_id, p.title, pa.funding_rank
             FROM project_achievements pa
             JOIN projects p ON p.id = pa.project_id
             WHERE p.deleted_at IS NULL
             ORDER BY pa.funding_rank ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i32>(3)?,
            ))
        })?;
        let mut map: HashMap<String, Vec<(String, String, i32)>> = HashMap::new();
        for r in rows {
            let (aid, pid, ptitle, rank) = r?;
            map.entry(aid).or_default().push((pid, ptitle, rank));
        }
        Ok(map)
    }

    fn map_achievement_row(
        row: &rusqlite::Row<'_>,
        links_map: &AchievementProjectLinksMap,
    ) -> rusqlite::Result<Achievement> {
        let id: String = row.get(0)?;
        let vis_str: String = row.get(3)?;
        let pts_f: f64 = row.get(18)?;
        let events_str: String = row.get(21)?;
        Ok(Achievement {
            project_links: links_map.get(&id).cloned().unwrap_or_default(),
            id,
            title: row.get(1)?,
            achievement_type: row.get(2)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(4)?),
            authors_text: row.get(5)?,
            first_affiliation: row.get(6)?,
            journal_id: normalize_opt_str(row.get(7)?),
            venue_name: row.get(8)?,
            journal_tier_snapshot: row.get(9)?,
            published_date: normalize_opt_str(row.get(10)?),
            published_year: row.get(11)?,
            volume_issue_pages: row.get(12)?,
            doi: row.get(13)?,
            notes: row.get(14)?,
            source_writing_id: normalize_opt_str(row.get(15)?),
            short_code: row.get(16)?,
            research_line: row.get(17)?,
            assessment_points: pts_f.round() as i32,
            points_confirmed: row.get::<_, i64>(19)? != 0,
            related_codes: row.get(20)?,
            events: serde_json::from_str(&events_str).unwrap_or_default(),
            created_by: row.get(22)?,
            created_at: row.get(23)?,
            updated_at: row.get(24)?,
            deleted_at: normalize_opt_str(row.get(25)?),
        })
    }

    pub fn create_achievement(&mut self, input: &NewAchievementInput) -> DbResult<Achievement> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("成果标题不能为空".to_string()));
        }
        let scholar = self.scholar_profile()?;
        let clean_venue = strip_book_marks(&input.venue_name);
        let matched_j = if let Some(jid) = &input.journal_id {
            self.get_journal(jid).ok()
        } else if input.achievement_type == "期刊论文" && !clean_venue.is_empty() {
            self.find_journal_by_name(&clean_venue)?
        } else {
            None
        };

        let resolved_jid = matched_j.as_ref().map(|j| j.id.clone());
        let resolved_venue = if !clean_venue.is_empty() {
            clean_venue
        } else {
            matched_j
                .as_ref()
                .map(|j| j.name.clone())
                .unwrap_or_default()
        };
        let resolved_tier = if !input.journal_tier_snapshot.trim().is_empty() {
            input.journal_tier_snapshot.trim().to_string()
        } else {
            matched_j
                .as_ref()
                .map(|j| j.tier.clone())
                .unwrap_or_default()
        };
        let authors = if input.authors_text.trim().is_empty() {
            scholar.name
        } else {
            input.authors_text.trim().to_string()
        };
        let pub_year = input.published_year.or_else(|| {
            input
                .published_date
                .as_deref()
                .and_then(|d| d.get(0..4))
                .and_then(|y| y.parse().ok())
        });

        let id = format!("ach-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO achievements (
                id, title, achievement_type, visibility, authors_text, first_affiliation,
                journal_id, venue_name, journal_tier_snapshot, published_date, published_year,
                volume_issue_pages, doi, notes, short_code, research_line, assessment_points,
                points_confirmed, related_codes, events_json, created_by, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?22
            )",
            params![
                id,
                title,
                input.achievement_type.trim(),
                input.visibility.as_str(),
                authors,
                if input.first_affiliation.trim().is_empty() {
                    "示例高校"
                } else {
                    input.first_affiliation.trim()
                },
                resolved_jid,
                resolved_venue,
                resolved_tier,
                normalize_opt_ref(input.published_date.as_deref()),
                pub_year,
                input.volume_issue_pages.trim(),
                input.doi.trim(),
                input.notes.trim(),
                input.short_code.trim().to_uppercase(),
                input.research_line.trim(),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                serde_json::to_string(&input.events)?,
                user_id,
                now,
            ],
        )?;

        for (pid, rank) in &input.project_funding_links {
            let pa_id = format!("pa-{}", &Uuid::new_v4().simple().to_string()[..12]);
            tx.execute(
                "INSERT INTO project_achievements (id, project_id, achievement_id, funding_rank, note, created_at)
                 VALUES (?1, ?2, ?3, ?4, '', ?5)
                 ON CONFLICT(project_id, achievement_id) DO UPDATE SET funding_rank = excluded.funding_rank",
                params![pa_id, pid, id, rank, now],
            )?;
        }

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            let payload = serde_json::json!({ "id": id, "title": title });
            Self::append_outbox_tx(
                &tx,
                None,
                input.visibility,
                "achievement",
                &id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_achievement_including_deleted(&id)
    }

    pub fn update_achievement(
        &mut self,
        id: &str,
        input: &NewAchievementInput,
    ) -> DbResult<Achievement> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("成果标题不能为空".to_string()));
        }
        let prev = self.get_achievement_including_deleted(id)?;
        let pub_year = input.published_year.or_else(|| {
            input
                .published_date
                .as_deref()
                .and_then(|d| d.get(0..4))
                .and_then(|y| y.parse().ok())
        });
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE achievements SET
                short_code = ?1, title = ?2, achievement_type = ?3, authors_text = ?4,
                first_affiliation = ?5, venue_name = ?6, journal_tier_snapshot = ?7,
                published_date = ?8, published_year = ?9, volume_issue_pages = ?10,
                doi = ?11, notes = ?12, research_line = ?13, assessment_points = ?14,
                points_confirmed = ?15, related_codes = ?16, events_json = ?17,
                visibility = ?18, updated_at = ?19
             WHERE id = ?20",
            params![
                input.short_code.trim().to_uppercase(),
                title,
                input.achievement_type.trim(),
                input.authors_text.trim(),
                input.first_affiliation.trim(),
                strip_book_marks(&input.venue_name),
                input.journal_tier_snapshot.trim(),
                normalize_opt_ref(input.published_date.as_deref()),
                pub_year,
                input.volume_issue_pages.trim(),
                input.doi.trim(),
                input.notes.trim(),
                input.research_line.trim(),
                input.assessment_points as f64,
                if input.points_confirmed { 1 } else { 0 },
                input.related_codes.trim(),
                serde_json::to_string(&input.events)?,
                input.visibility.as_str(),
                now,
                id,
            ],
        )?;
        tx.execute(
            "DELETE FROM project_achievements WHERE achievement_id = ?1",
            params![id],
        )?;
        for (pid, rank) in &input.project_funding_links {
            let pa_id = format!("pa-{}", &Uuid::new_v4().simple().to_string()[..12]);
            tx.execute(
                "INSERT OR IGNORE INTO project_achievements (id, project_id, achievement_id, funding_rank, note, created_at)
                 VALUES (?1, ?2, ?3, ?4, '', ?5)",
                params![pa_id, pid, id, rank, now],
            )?;
        }

        if let Some(op) = decide_sync_action(
            Some(prev.visibility),
            input.visibility,
            prev.deleted_at.is_some(),
            prev.deleted_at.is_some(),
        ) {
            let payload = serde_json::json!({ "id": id, "title": title });
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "achievement",
                id,
                op,
                &payload.to_string(),
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_achievement_including_deleted(id)
    }

    pub fn soft_delete_achievement(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_achievement_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE achievements SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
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
                "achievement",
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

    /// 将已录用/发表的写作稿件一键幂等晋升为「成果认定库」记录
    pub fn promote_writing_to_achievement(
        &mut self,
        writing_id: &str,
        venue_override: Option<&str>,
        published_date_override: Option<&str>,
    ) -> DbResult<Achievement> {
        let w = self.get_writing_including_deleted(writing_id)?;
        if let Some(existing_ach_id) = &w.promoted_achievement_id {
            if let Ok(existing) = self.get_achievement_including_deleted(existing_ach_id) {
                if existing.deleted_at.is_none() {
                    return Ok(existing);
                }
            }
        }

        let rounds = self.list_submission_rounds(writing_id)?;
        let latest_round = rounds.last();

        let venue = venue_override
            .and_then(|s| {
                let t = strip_book_marks(s);
                if t.is_empty() {
                    None
                } else {
                    Some(t)
                }
            })
            .or_else(|| {
                latest_round.and_then(|r| {
                    if r.journal_name.is_empty() {
                        None
                    } else {
                        Some(r.journal_name.clone())
                    }
                })
            })
            .or_else(|| w.type_meta.publisher.clone())
            .or_else(|| w.type_meta.target_channel.clone())
            .unwrap_or_else(|| "待补录载体".to_string());

        let tier = latest_round
            .and_then(|r| {
                if r.journal_tier_snapshot.is_empty() {
                    None
                } else {
                    Some(r.journal_tier_snapshot.clone())
                }
            })
            .or_else(|| {
                if w.venue_tier_note.is_empty() {
                    None
                } else {
                    Some(w.venue_tier_note.clone())
                }
            })
            .or_else(|| w.type_meta.instruction_level.clone())
            .unwrap_or_default();

        let mut sorted_authors = w.co_authors.clone();
        sorted_authors.sort_by_key(|a| a.order);
        let authors_text = if sorted_authors.is_empty() {
            w.lead_author_name.clone()
        } else {
            sorted_authors
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join("，")
        };

        let pub_date = published_date_override
            .map(|s| s.to_string())
            .or_else(|| latest_round.and_then(|r| r.decision_date.clone()));
        let pub_year = pub_date
            .as_deref()
            .and_then(|d| d.get(0..4))
            .and_then(|y| y.parse::<i32>().ok());

        let project_funding_links: Vec<(String, i32)> = w
            .funding_links
            .iter()
            .map(|fl| (fl.project_id.clone(), fl.rank))
            .collect();

        let ach = self.create_achievement(&NewAchievementInput {
            short_code: w.short_code.clone(),
            title: w.title.clone(),
            achievement_type: w.writing_type.default_achievement_type().to_string(),
            authors_text,
            first_affiliation: "示例高校".to_string(),
            journal_id: latest_round.and_then(|r| r.journal_id.clone()),
            venue_name: venue,
            journal_tier_snapshot: tier,
            published_date: pub_date,
            published_year: pub_year,
            volume_issue_pages: String::new(),
            doi: String::new(),
            notes: w.abstract_draft.clone(),
            research_line: w.research_line.clone(),
            assessment_points: w.assessment_points,
            points_confirmed: w.points_confirmed,
            related_codes: w.related_codes.clone(),
            events: w.events.clone(),
            project_funding_links,
            visibility: w.visibility,
        })?;

        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE achievements SET source_writing_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![writing_id, now, ach.id],
        )?;
        self.conn.execute(
            "UPDATE writings SET promoted_achievement_id = ?1, status = ?2, updated_at = ?3 WHERE id = ?4",
            params![ach.id, w.writing_type.terminal_status(), now, writing_id],
        )?;

        self.get_achievement_including_deleted(&ach.id)
    }

    pub fn export_achievements_csv(&self) -> DbResult<String> {
        let items = self.list_achievements()?;
        let mut out = String::from("\u{FEFF}序号,编号,成果名称,成果类型,全部作者,第一署名单位,发表载体/期刊,校定等级/批示层级,发表日期,卷期页码,DOI,资助项目及标注位次,考核分值,分值状态\n");
        for (idx, a) in items.iter().enumerate() {
            let funding_txt = a
                .project_links
                .iter()
                .map(|(_, ptitle, rank)| format!("{ptitle}(第{rank}标注)"))
                .collect::<Vec<_>>()
                .join("；");
            let cols = [
                (idx + 1).to_string(),
                a.short_code.clone(),
                a.title.clone(),
                a.achievement_type.clone(),
                a.authors_text.clone(),
                a.first_affiliation.clone(),
                a.venue_name.clone(),
                a.journal_tier_snapshot.clone(),
                a.published_date.clone().unwrap_or_default(),
                a.volume_issue_pages.clone(),
                a.doi.clone(),
                funding_txt,
                a.assessment_points.to_string(),
                if a.points_confirmed {
                    "已认定".to_string()
                } else {
                    "待认定".to_string()
                },
            ];
            let escaped: Vec<String> = cols
                .iter()
                .map(|c| format!("\"{}\"", c.replace('"', "\"\"")))
                .collect();
            out.push_str(&escaped.join(","));
            out.push('\n');
        }
        Ok(out)
    }

    // ========================================================================
    // 5. 科研总账（Ledger Overview + 时间轴节点增删 + 考核画像与硬条件核验）
    // ========================================================================

    pub fn active_assessment_profile(&self) -> DbResult<Option<AssessmentProfile>> {
        self.conn
            .query_row(
                "SELECT
                    id, user_id, name, is_active, metric_unit, pass_threshold, good_threshold,
                    COALESCE(deadline_date, ''), deadline_label, COALESCE(period_end_date, ''),
                    rule_summary, scoring_rules_json, hard_conditions_json,
                    COALESCE(configured_by, 'desktop'), created_at, updated_at
                 FROM assessment_profiles
                 WHERE user_id = ?1
                 ORDER BY is_active DESC, updated_at DESC
                 LIMIT 1",
                params![self.user_id],
                |r| {
                    let pass_f: f64 = r.get(5)?;
                    let good_f: f64 = r.get(6)?;
                    let rules_str: String = r.get(11)?;
                    let hard_str: String = r.get(12)?;
                    Ok(AssessmentProfile {
                        id: r.get(0)?,
                        user_id: r.get(1)?,
                        name: r.get(2)?,
                        is_active: r.get::<_, i64>(3)? != 0,
                        metric_unit: r.get(4)?,
                        pass_threshold: pass_f.round() as i32,
                        good_threshold: good_f.round() as i32,
                        deadline_date: r.get(7)?,
                        deadline_label: r.get(8)?,
                        period_end_date: r.get(9)?,
                        rule_summary: r.get(10)?,
                        scoring_rules: serde_json::from_str(&rules_str).unwrap_or_default(),
                        hard_conditions: serde_json::from_str(&hard_str).unwrap_or_default(),
                        configured_by: r.get(13)?,
                        created_at: r.get(14)?,
                        updated_at: r.get(15)?,
                    })
                },
            )
            .optional()
            .map_err(DbError::from)
    }

    /// 创建或同名幂等更新个人职称/聘期考核画像（纯本机绝对私有，永不写入 sync_outbox）
    pub fn upsert_assessment_profile(
        &self,
        input: &BundleAssessmentProfile,
    ) -> DbResult<AssessmentProfile> {
        let clean_name = input.name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("考核方案名称不能为空".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        if input.is_active {
            self.conn.execute(
                "UPDATE assessment_profiles SET is_active = 0, updated_at = ?1 WHERE user_id = ?2",
                params![now, self.user_id],
            )?;
        }

        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM assessment_profiles WHERE user_id = ?1 AND name = ?2 LIMIT 1",
                params![self.user_id, clean_name],
                |r| r.get(0),
            )
            .optional()?;

        let rules: Vec<AssessmentScoringRule> = input
            .scoring_rules
            .iter()
            .enumerate()
            .map(|(i, r)| AssessmentScoringRule {
                id: if r.id.trim().is_empty() {
                    format!("rule-{}", i + 1)
                } else {
                    r.id.clone()
                },
                ..r.clone()
            })
            .collect();
        let hard: Vec<AssessmentHardCondition> = input
            .hard_conditions
            .iter()
            .enumerate()
            .map(|(i, h)| AssessmentHardCondition {
                id: if h.id.trim().is_empty() {
                    format!("hard-{}", i + 1)
                } else {
                    h.id.clone()
                },
                ..h.clone()
            })
            .collect();

        if let Some(pid) = existing_id {
            self.conn.execute(
                "UPDATE assessment_profiles SET
                    is_active = ?1, metric_unit = ?2, pass_threshold = ?3, good_threshold = ?4,
                    deadline_date = ?5, deadline_label = ?6, period_end_date = ?7,
                    rule_summary = ?8, scoring_rules_json = ?9, hard_conditions_json = ?10,
                    updated_at = ?11
                 WHERE id = ?12",
                params![
                    if input.is_active { 1 } else { 0 },
                    input.metric_unit.trim(),
                    input.pass_threshold as f64,
                    input.good_threshold as f64,
                    input.deadline_date.trim(),
                    input.deadline_label.trim(),
                    input.period_end_date.trim(),
                    input.rule_summary.trim(),
                    serde_json::to_string(&rules)?,
                    serde_json::to_string(&hard)?,
                    now,
                    pid,
                ],
            )?;
        } else {
            let pid = format!("aprofile-{}", &Uuid::new_v4().simple().to_string()[..12]);
            self.conn.execute(
                "INSERT INTO assessment_profiles (
                    id, user_id, name, is_active, metric_unit, pass_threshold, good_threshold,
                    deadline_date, deadline_label, period_end_date, rule_summary,
                    scoring_rules_json, hard_conditions_json, configured_by, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'desktop', ?14, ?14)",
                params![
                    pid,
                    self.user_id,
                    clean_name,
                    if input.is_active { 1 } else { 0 },
                    input.metric_unit.trim(),
                    input.pass_threshold as f64,
                    input.good_threshold as f64,
                    input.deadline_date.trim(),
                    input.deadline_label.trim(),
                    input.period_end_date.trim(),
                    input.rule_summary.trim(),
                    serde_json::to_string(&rules)?,
                    serde_json::to_string(&hard)?,
                    now,
                ],
            )?;
        }

        self.active_assessment_profile()?
            .ok_or_else(|| DbError::NotFound("考核画像保存后读取失败".to_string()))
    }

    pub fn toggle_hard_condition(&self, profile_id: &str, cond_id: &str) -> DbResult<()> {
        let Some(mut profile) = self.active_assessment_profile()? else {
            return Ok(());
        };
        if profile.id != profile_id {
            return Ok(());
        }
        for h in &mut profile.hard_conditions {
            if h.id == cond_id {
                h.met = !h.met;
            }
        }
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE assessment_profiles SET hard_conditions_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![serde_json::to_string(&profile.hard_conditions)?, now, profile_id],
        )?;
        Ok(())
    }

    /// 为课题 / 写作 / 成果追加一条时间轴节点（若设置提醒则自动赋予 `tev_` ID，并双向同步已晋升成果）
    pub fn append_timeline_event(
        &self,
        entity_type: LedgerEntityType,
        entity_id: &str,
        mut event: LedgerTimelineEvent,
    ) -> DbResult<()> {
        if event.d.trim().is_empty() {
            return Err(DbError::Validation("时间轴节点日期不能为空".to_string()));
        }
        if event.id.is_none() {
            event.id = Some(format!("tev_{}", &Uuid::new_v4().simple().to_string()[..10]));
        }
        let table = match entity_type {
            LedgerEntityType::Project => "projects",
            LedgerEntityType::Writing => "writings",
            LedgerEntityType::Achievement => "achievements",
        };
        let cur_json: String = self.conn.query_row(
            &format!("SELECT events_json FROM {table} WHERE id = ?1"),
            params![entity_id],
            |r| r.get(0),
        )?;
        let mut events: Vec<LedgerTimelineEvent> =
            serde_json::from_str(&cur_json).unwrap_or_default();
        events.push(event);
        sort_timeline_events(&mut events);

        let next_json = serde_json::to_string(&events)?;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            &format!("UPDATE {table} SET events_json = ?1, updated_at = ?2 WHERE id = ?3"),
            params![next_json, now, entity_id],
        )?;

        if entity_type == LedgerEntityType::Writing {
            self.conn.execute(
                "UPDATE achievements SET events_json = ?1, updated_at = ?2 WHERE source_writing_id = ?3",
                params![next_json, now, entity_id],
            )?;
        } else if entity_type == LedgerEntityType::Achievement {
            if let Ok(Some(sw_id)) = self
                .conn
                .query_row(
                    "SELECT source_writing_id FROM achievements WHERE id = ?1",
                    params![entity_id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()
                .map(|o| o.flatten())
            {
                self.conn.execute(
                    "UPDATE writings SET events_json = ?1, updated_at = ?2 WHERE id = ?3",
                    params![next_json, now, sw_id],
                )?;
            }
        }
        let et_sync_key = match entity_type {
            LedgerEntityType::Project => "project",
            LedgerEntityType::Writing => "writing",
            LedgerEntityType::Achievement => "achievement",
        };
        self.refresh_shared_parent_outbox(et_sync_key, entity_id, SyncOp::Upsert)?;
        Ok(())
    }

    /// 聚合完整科研总账（防重去重 + 五阶段映射 + 项目进度时间卡 + 三段式考核计分核验）
    pub fn ledger_overview(&self, today_ymd: &str) -> DbResult<LedgerOverview> {
        let today = NaiveDate::parse_from_str(today_ymd, "%Y-%m-%d")
            .unwrap_or_else(|_| Utc::now().date_naive());

        let projects = self.list_projects()?;
        let writings = self.list_writings()?;
        let achievements = self.list_achievements()?;
        let rounds_map = self.list_all_submission_rounds_map()?;
        let research_lines = self.research_lines()?;
        let active_profile = self.active_assessment_profile()?;

        let visible_ach_ids: HashSet<String> = achievements.iter().map(|a| a.id.clone()).collect();
        let writing_by_id: HashMap<String, Writing> =
            writings.iter().map(|w| (w.id.clone(), w.clone())).collect();

        // 统计每个项目已关联成果数
        let mut ach_count_by_project: HashMap<String, usize> = HashMap::new();
        for a in &achievements {
            for (pid, _, _) in &a.project_links {
                *ach_count_by_project.entry(pid.clone()).or_insert(0) += 1;
            }
        }

        let mut items: Vec<LedgerItem> = Vec::new();
        let mut project_time_cards: Vec<ProjectTimeCard> = Vec::new();

        // A. 课题项目
        for p in &projects {
            let stage = map_project_stage(&p.status);
            let score_bucket = compute_score_bucket(
                LedgerEntityType::Project,
                &p.status,
                stage,
                p.assessment_points,
                p.points_confirmed,
            );
            let end_date = p.effective_end_date().map(|s| s.to_string());

            let mut evs = p.events.clone();
            if let Some(sd) = &p.start_date {
                if !evs.iter().any(|e| e.d == *sd && e.k == "开始") {
                    evs.push(LedgerTimelineEvent {
                        id: None,
                        d: sd.clone(),
                        k: "开始".to_string(),
                        t: "课题立项 / 启动".to_string(),
                        reminder: None,
                    });
                }
            }
            if let Some(ed) = &end_date {
                if !evs.iter().any(|e| e.d == *ed && e.k == "结束") {
                    evs.push(LedgerTimelineEvent {
                        id: None,
                        d: ed.clone(),
                        k: "结束".to_string(),
                        t: "官方结项截止".to_string(),
                        reminder: None,
                    });
                }
            }
            sort_timeline_events(&mut evs);

            let submitted_at = evs
                .iter()
                .rev()
                .find(|e| e.k == "投出")
                .map(|e| e.d.clone());
            let wait_days = if stage == LedgerStage::Wait {
                submitted_at
                    .as_deref()
                    .and_then(flexible_naive_date)
                    .map(|dt| (today - dt).num_days().max(0))
            } else {
                None
            };

            items.push(LedgerItem {
                id: p.id.clone(),
                entity_type: LedgerEntityType::Project,
                short_code: p.short_code.clone(),
                title: p.title.clone(),
                sub_type_label: p.category.clone(),
                status: p.status.clone(),
                stage,
                research_line: p.research_line.clone(),
                tier_label: p.level.clone(),
                venue_note: if !p.approval_number.is_empty() {
                    format!("批准号 {}", p.approval_number)
                } else {
                    String::new()
                },
                assessment_points: p.assessment_points,
                points_confirmed: p.points_confirmed,
                score_bucket,
                is_active_focus: false,
                estimated_weeks: 0,
                related_codes: parse_related_codes(&p.related_codes),
                next_action: p.exemption_rule_note.clone(),
                official_deadline: end_date.clone(),
                submitted_at: submitted_at.clone(),
                wait_days,
                need_follow_up: false,
                missing_submission_date: stage == LedgerStage::Wait && submitted_at.is_none(),
                events: evs,
                updated_at: p.updated_at.clone(),
            });

            if matches!(
                p.status.as_str(),
                "已立项" | "在研推进" | "中期检查" | "结项准备" | "延期中"
            ) {
                let start_dt = p.start_date.as_deref().and_then(flexible_naive_date);
                let end_dt = end_date.as_deref().and_then(flexible_naive_date);
                let elapsed_pct = match (start_dt, end_dt) {
                    (Some(s), Some(e)) if e > s => {
                        let total_d = (e - s).num_days() as f64;
                        let el_d = (today - s).num_days() as f64;
                        Some(((el_d / total_d) * 100.0).round().clamp(0.0, 100.0) as i32)
                    }
                    _ => None,
                };
                let (remaining_weeks, is_overdue) = match end_dt {
                    Some(e) => {
                        let diff = (e - today).num_days();
                        let wks = (diff as f64 / 7.0).ceil() as i64;
                        (Some(wks), diff < 0)
                    }
                    None => (None, false),
                };
                let linked_cnt = *ach_count_by_project.get(&p.id).unwrap_or(&0);
                let req_cnt: i32 = p.closing_requirements.iter().map(|r| r.required_count).sum();
                let closing_progress_text = if req_cnt > 0 {
                    format!("已关联成果 {linked_cnt} / 结项指标 {req_cnt} 项")
                } else {
                    format!("已关联成果 {linked_cnt} 项")
                };

                project_time_cards.push(ProjectTimeCard {
                    id: p.id.clone(),
                    short_code: p.short_code.clone(),
                    title: p.title.clone(),
                    approval_number: p.approval_number.clone(),
                    level: p.level.clone(),
                    category: p.category.clone(),
                    status: p.status.clone(),
                    start_date: p.start_date.clone(),
                    end_date,
                    elapsed_pct,
                    remaining_weeks,
                    is_overdue,
                    assessment_points: p.assessment_points,
                    points_confirmed: p.points_confirmed,
                    closing_progress_text,
                });
            }
        }

        // B. 写作稿件（严格跳过已晋升为有效成果的稿件，防止重复计分）
        for w in &writings {
            if let Some(ach_id) = &w.promoted_achievement_id {
                if visible_ach_ids.contains(ach_id) {
                    continue;
                }
            }
            let stage = map_writing_stage(&w.status);
            let score_bucket = compute_score_bucket(
                LedgerEntityType::Writing,
                &w.status,
                stage,
                w.assessment_points,
                w.points_confirmed,
            );
            let w_rounds = rounds_map.get(&w.id);
            let latest_round = w_rounds.and_then(|rs| rs.last());

            let mut evs = w.events.clone();
            if let Some(rs) = w_rounds {
                for r in rs {
                    if let Some(sub_at) = &r.submitted_at {
                        if !evs.iter().any(|e| e.k == "投出" && e.d == *sub_at) {
                            evs.push(LedgerTimelineEvent {
                                id: None,
                                d: sub_at.clone(),
                                k: "投出".to_string(),
                                t: format!("投《{}》（{}）", r.journal_name, r.result),
                                reminder: None,
                            });
                        }
                    }
                }
            }
            if let Some(od) = &w.official_deadline {
                if !evs.iter().any(|e| e.k == "节点" && e.d == *od) {
                    evs.push(LedgerTimelineEvent {
                        id: None,
                        d: od.clone(),
                        k: "节点".to_string(),
                        t: "官方截稿 / 返修截止".to_string(),
                        reminder: None,
                    });
                }
            }
            sort_timeline_events(&mut evs);

            let submitted_at = latest_round
                .and_then(|r| r.submitted_at.clone())
                .or_else(|| {
                    evs.iter()
                        .rev()
                        .find(|e| e.k == "投出")
                        .map(|e| e.d.clone())
                });
            let wait_days = if stage == LedgerStage::Wait {
                submitted_at
                    .as_deref()
                    .and_then(flexible_naive_date)
                    .map(|dt| (today - dt).num_days().max(0))
            } else {
                None
            };
            let need_follow_up = stage == LedgerStage::Wait
                && wait_days.unwrap_or(0) >= 90
                && matches!(
                    w.writing_type,
                    WritingType::JournalPaper | WritingType::Newspaper
                );

            let venue_note = latest_round
                .map(|r| r.journal_name.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| w.type_meta.target_channel.clone())
                .or_else(|| w.type_meta.publisher.clone())
                .unwrap_or_default();
            let tier_label = if !w.venue_tier_note.is_empty() {
                w.venue_tier_note.clone()
            } else {
                latest_round
                    .map(|r| r.journal_tier_snapshot.clone())
                    .unwrap_or_default()
            };

            items.push(LedgerItem {
                id: w.id.clone(),
                entity_type: LedgerEntityType::Writing,
                short_code: w.short_code.clone(),
                title: w.title.clone(),
                sub_type_label: format!(
                    "[{}] {}",
                    w.writing_type.gbt_code(),
                    w.writing_type.label_zh()
                ),
                status: w.status.clone(),
                stage,
                research_line: w.research_line.clone(),
                tier_label,
                venue_note,
                assessment_points: w.assessment_points,
                points_confirmed: w.points_confirmed,
                score_bucket,
                is_active_focus: w.is_active_focus,
                estimated_weeks: w.estimated_weeks,
                related_codes: parse_related_codes(&w.related_codes),
                next_action: w.next_action.clone(),
                official_deadline: w.official_deadline.clone(),
                submitted_at: submitted_at.clone(),
                wait_days,
                need_follow_up,
                missing_submission_date: stage == LedgerStage::Wait && submitted_at.is_none(),
                events: evs,
                updated_at: w.updated_at.clone(),
            });
        }

        // C. 成果认定库
        for a in &achievements {
            let sw = a
                .source_writing_id
                .as_ref()
                .and_then(|wid| writing_by_id.get(wid));
            let short_code = if !a.short_code.is_empty() {
                a.short_code.clone()
            } else {
                sw.map(|w| w.short_code.clone()).unwrap_or_default()
            };
            let research_line = if !a.research_line.is_empty() {
                a.research_line.clone()
            } else {
                sw.map(|w| w.research_line.clone()).unwrap_or_default()
            };
            let points = if a.assessment_points > 0 {
                a.assessment_points
            } else {
                sw.map(|w| w.assessment_points).unwrap_or(0)
            };
            let confirmed = a.points_confirmed || sw.map(|w| w.points_confirmed).unwrap_or(false);
            let status = if confirmed {
                "已认定入库".to_string()
            } else {
                "已发表待认定".to_string()
            };
            let score_bucket = compute_score_bucket(
                LedgerEntityType::Achievement,
                &status,
                LedgerStage::Done,
                points,
                confirmed,
            );

            let mut evs = if !a.events.is_empty() {
                a.events.clone()
            } else {
                sw.map(|w| w.events.clone()).unwrap_or_default()
            };
            if let Some(pd) = &a.published_date {
                if !evs.iter().any(|e| e.d == *pd && e.k == "结束") {
                    evs.push(LedgerTimelineEvent {
                        id: None,
                        d: pd.clone(),
                        k: "结束".to_string(),
                        t: format!("正式发表 / 认定（{}）", a.venue_name),
                        reminder: None,
                    });
                }
            }
            sort_timeline_events(&mut evs);

            let related_raw = if !a.related_codes.is_empty() {
                &a.related_codes
            } else {
                sw.map(|w| w.related_codes.as_str()).unwrap_or("")
            };

            items.push(LedgerItem {
                id: a.id.clone(),
                entity_type: LedgerEntityType::Achievement,
                short_code,
                title: a.title.clone(),
                sub_type_label: a.achievement_type.clone(),
                status,
                stage: LedgerStage::Done,
                research_line,
                tier_label: a.journal_tier_snapshot.clone(),
                venue_note: a.venue_name.clone(),
                assessment_points: points,
                points_confirmed: confirmed,
                score_bucket,
                is_active_focus: false,
                estimated_weeks: 0,
                related_codes: parse_related_codes(related_raw),
                next_action: a.notes.clone(),
                official_deadline: None,
                submitted_at: None,
                wait_days: None,
                need_follow_up: false,
                missing_submission_date: false,
                events: evs,
                updated_at: a.updated_at.clone(),
            });
        }

        // D. 计算三段式考核计分与工期负荷
        let mut sure = 0i32;
        let mut pending = 0i32;
        let mut hope = 0i32;
        let mut total_effort_weeks = 0i32;
        let mut active_effort_weeks = 0i32;

        for item in &items {
            match item.score_bucket {
                folio_core::ScoreBucket::Sure => sure += item.assessment_points,
                folio_core::ScoreBucket::Pending => pending += item.assessment_points,
                folio_core::ScoreBucket::Hope => hope += item.assessment_points,
                folio_core::ScoreBucket::None => {}
            }
            if matches!(item.stage, LedgerStage::Todo | LedgerStage::Plan) {
                total_effort_weeks += item.estimated_weeks;
            }
            if item.stage == LedgerStage::Todo {
                active_effort_weeks += item.estimated_weeks;
            }
        }

        let pass_threshold = active_profile
            .as_ref()
            .map(|p| p.pass_threshold)
            .unwrap_or(0);
        let good_threshold = active_profile
            .as_ref()
            .map(|p| p.good_threshold)
            .unwrap_or(0);
        let deadline_date = active_profile
            .as_ref()
            .map(|p| p.deadline_date.clone())
            .unwrap_or_default();
        let days_to_deadline = flexible_naive_date(&deadline_date).map(|dt| (dt - today).num_days());
        let remaining_weeks =
            days_to_deadline.map(|d| ((d as f64) / 7.0).ceil().max(0.0) as i64);

        let hard_total = active_profile
            .as_ref()
            .map(|p| p.hard_conditions.len())
            .unwrap_or(0);
        let hard_met = active_profile
            .as_ref()
            .map(|p| p.hard_conditions.iter().filter(|h| h.met).count())
            .unwrap_or(0);
        let confirmed_plus_pending = sure + pending;

        let score_summary = ScoreSummary {
            has_profile: active_profile.is_some(),
            profile_name: active_profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            metric_unit: active_profile
                .as_ref()
                .map(|p| p.metric_unit.clone())
                .unwrap_or_else(|| "分".to_string()),
            pass_threshold,
            good_threshold,
            sure,
            pending,
            hope,
            confirmed_plus_pending,
            total_potential: sure + pending + hope,
            pass_gap_confirmed: (pass_threshold - sure).max(0),
            good_gap_confirmed: (good_threshold - sure).max(0),
            pass_gap_with_pending: (pass_threshold - confirmed_plus_pending).max(0),
            good_gap_with_pending: (good_threshold - confirmed_plus_pending).max(0),
            deadline_date,
            deadline_label: active_profile
                .as_ref()
                .map(|p| p.deadline_label.clone())
                .unwrap_or_else(|| "考核材料提交".to_string()),
            period_end_date: active_profile
                .as_ref()
                .map(|p| p.period_end_date.clone())
                .unwrap_or_default(),
            rule_summary: active_profile
                .as_ref()
                .map(|p| p.rule_summary.clone())
                .unwrap_or_default(),
            days_to_deadline,
            remaining_weeks,
            total_effort_weeks,
            active_effort_weeks,
            hard_conditions_total: hard_total,
            hard_conditions_met: hard_met,
            hard_conditions_met_all: hard_total == 0 || hard_met >= hard_total,
        };

        Ok(LedgerOverview {
            items,
            project_time_cards,
            research_lines,
            active_profile,
            score_summary,
        })
    }

    // 内部辅助：按刊名（或外文中文译名）精确匹配期刊目录
    pub(crate) fn find_journal_by_name(&self, clean_name: &str) -> DbResult<Option<folio_core::Journal>> {
        if clean_name.trim().is_empty() {
            return Ok(None);
        }
        let jid: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM journals
                 WHERE LOWER(TRIM(name)) = LOWER(?1) OR (name_zh != '' AND TRIM(name_zh) = ?1)
                 LIMIT 1",
                params![clean_name.trim()],
                |r| r.get(0),
            )
            .optional()?;
        match jid {
            Some(id) => Ok(Some(self.get_journal(&id)?)),
            None => Ok(None),
        }
    }

    fn next_auto_short_code(&self, table: &str, prefix: &str) -> DbResult<String> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT short_code FROM {table} WHERE deleted_at IS NULL AND short_code != ''"
        ))?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let p_upper = prefix.to_uppercase();
        let mut max_num = 0i32;
        for r in rows {
            let code = r?.trim().to_uppercase();
            if let Some(rest) = code.strip_prefix(&p_upper) {
                let digits = rest.trim_start_matches('-');
                if let Ok(n) = digits.parse::<i32>() {
                    if n > max_num {
                        max_num = n;
                    }
                }
            }
        }
        Ok(format!("{p_upper}{}", max_num + 1))
    }
}

pub(crate) fn flexible_naive_date(raw: &str) -> Option<NaiveDate> {
    let (y, m, d) = parse_flexible_ymd(raw)?;
    NaiveDate::from_ymd_opt(y, m, d)
}

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Local, Utc};
use folio_core::{
    strip_book_marks, BundleAssessmentProfile, BundleMeta, BundleProject, BundlePromotion,
    BundleSubmissionRound, BundleTodo, BundleWriting, ImportLedgerCounts, ImportLedgerReport,
    ImportScoreVerification, ProjectMember, ResearchLineDef, SnapshotInfo, TodoStatus,
    WorkstationLedgerBundle, WritingAuthorEntry, WritingFundingLink, PROJECT_CATEGORIES,
};
use rusqlite::backup::Backup;
use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::{normalize_opt_ref, FolioDb};

const DEFAULT_LINE_NAMES: &[&str] = &[
    "核心主线一",
    "核心主线二",
    "资政与智库应用",
    "其他探索方向",
];

impl FolioDb {
    /// 从文件路径无损幂等导入 `workstation-ledger-bundle-v1` JSON 总账包
    pub fn import_ledger_bundle_file(
        &mut self,
        path: &Path,
        allow_email_mismatch: bool,
    ) -> DbResult<ImportLedgerReport> {
        let content = fs::read_to_string(path)?;
        self.import_ledger_bundle_json(&content, allow_email_mismatch)
    }

    /// 无损幂等导入科研总账 JSON（100% 对齐 `src/lib/services/ledger-import.ts`）
    pub fn import_ledger_bundle_json(
        &mut self,
        json_str: &str,
        allow_email_mismatch: bool,
    ) -> DbResult<ImportLedgerReport> {
        let bundle: WorkstationLedgerBundle = serde_json::from_str(json_str)?;
        let scholar = self.scholar_profile()?;

        if !allow_email_mismatch
            && !bundle.meta.target_email.trim().is_empty()
            && !bundle
                .meta
                .target_email
                .trim()
                .eq_ignore_ascii_case(scholar.email.trim())
        {
            return Err(DbError::Validation(format!(
                "导入包目标邮箱 ({}) 与当前学者邮箱 ({}) 不一致",
                bundle.meta.target_email, scholar.email
            )));
        }

        let self_name = if !scholar.name.trim().is_empty() {
            scholar.name.trim().to_string()
        } else {
            scholar
                .email
                .split('@')
                .next()
                .unwrap_or("本地学者")
                .to_string()
        };

        // 1. 考核标准与研究主线、自定义项目类别
        if let Some(ap) = &bundle.assessment_profile {
            self.upsert_assessment_profile(ap)?;
        }

        if !bundle.research_lines.is_empty() {
            let existing_lines = self.research_lines()?;
            let mut merged_lines: Vec<ResearchLineDef> = Vec::new();
            let mut seen_names: HashSet<String> = HashSet::new();

            for l in &bundle.research_lines {
                let n = l.name.trim();
                if !n.is_empty() && seen_names.insert(n.to_string()) {
                    merged_lines.push(l.clone());
                }
            }
            for el in existing_lines {
                let n = el.name.trim();
                if !n.is_empty()
                    && !DEFAULT_LINE_NAMES.contains(&n)
                    && seen_names.insert(n.to_string())
                {
                    merged_lines.push(el);
                }
            }
            self.set_research_lines(&merged_lines)?;
        }

        if !bundle.custom_project_categories.is_empty() {
            let mut cats = self.custom_project_categories()?;
            for c in &bundle.custom_project_categories {
                let clean = c.trim();
                if !clean.is_empty()
                    && !PROJECT_CATEGORIES.contains(&clean)
                    && !cats.iter().any(|x| x == clean)
                {
                    cats.push(clean.to_string());
                }
            }
            self.set_custom_project_categories(&cats)?;
        }

        let mut counts = ImportLedgerCounts::default();
        let now = Utc::now().to_rfc3339();

        // 预读取现有数据以支持 short_code / title 幂等匹配
        let mut existing_projects = self.list_projects()?;
        let mut existing_writings = self.list_writings()?;
        let mut existing_achievements = self.list_achievements()?;
        let existing_todos = self.list_todos(true)?;

        // code_key -> (project_id, project_title, approval_number)
        let mut code_to_project: HashMap<String, (String, String, String)> = HashMap::new();
        // code_key -> (entity_type, entity_id, entity_title)
        let mut code_to_entity: HashMap<String, (String, String, String)> = HashMap::new();

        for ep in &existing_projects {
            let ck = ep.short_code.trim().to_uppercase();
            if !ck.is_empty() {
                code_to_project.insert(
                    ck.clone(),
                    (ep.id.clone(), ep.title.clone(), ep.approval_number.clone()),
                );
                code_to_entity.insert(
                    ck,
                    ("project".to_string(), ep.id.clone(), ep.title.clone()),
                );
            }
        }
        for ew in &existing_writings {
            let ck = ew.short_code.trim().to_uppercase();
            if !ck.is_empty() {
                code_to_entity.insert(
                    ck,
                    ("writing".to_string(), ew.id.clone(), ew.title.clone()),
                );
            }
        }

        // 2. 课题项目幂等 Upsert
        for p in &bundle.projects {
            let code_key = p.short_code.trim().to_uppercase();
            let clean_title = p.title.trim();

            let matched_idx = if !code_key.is_empty() {
                existing_projects
                    .iter()
                    .position(|ep| ep.short_code.trim().eq_ignore_ascii_case(&code_key))
            } else {
                None
            }
            .or_else(|| {
                existing_projects
                    .iter()
                    .position(|ep| ep.title.trim() == clean_title)
            });

            let mut members = vec![ProjectMember {
                user_id: Some(self.user_id.clone()),
                name: self_name.clone(),
                role: "主持人".to_string(),
                subtopic: None,
            }];
            for m in &p.members {
                if m.name.trim() != self_name {
                    members.push(m.clone());
                }
            }

            let proj_id = if let Some(idx) = matched_idx {
                let matched = &existing_projects[idx];
                let id = matched.id.clone();
                let discipline = if p.discipline.trim().is_empty() {
                    matched.discipline.clone()
                } else {
                    p.discipline.trim().to_string()
                };
                let core_q = if p.core_question.trim().is_empty() {
                    matched.core_question.clone()
                } else {
                    p.core_question.trim().to_string()
                };
                let fw_sum = if p.framework_summary.trim().is_empty() {
                    matched.framework_summary.clone()
                } else {
                    p.framework_summary.trim().to_string()
                };
                let prop_year = p.proposal_year.or(matched.proposal_year);

                self.conn.execute(
                    "UPDATE projects SET
                        short_code = ?1, title = ?2, approval_number = ?3, category = ?4,
                        level = ?5, discipline = ?6, status = ?7, members_json = ?8,
                        proposal_year = ?9, start_date = ?10, official_end_date = ?11,
                        core_question = ?12, framework_summary = ?13, expected_output_form = ?14,
                        exemption_rule_note = ?15, closing_requirements = ?16, funding_overview = ?17,
                        research_line = ?18, assessment_points = ?19, points_confirmed = ?20,
                        related_codes = ?21, events_json = ?22, updated_at = ?23
                     WHERE id = ?24",
                    params![
                        code_key,
                        clean_title,
                        p.approval_number.trim(),
                        p.category.trim(),
                        p.level.trim(),
                        discipline,
                        p.status.trim(),
                        serde_json::to_string(&members)?,
                        prop_year,
                        normalize_opt_ref(p.start_date.as_deref()),
                        normalize_opt_ref(p.official_end_date.as_deref()),
                        core_q,
                        fw_sum,
                        p.expected_output_form.trim(),
                        p.exemption_rule_note.trim(),
                        serde_json::to_string(&p.closing_requirements)?,
                        serde_json::to_string(&p.funding_overview)?,
                        p.research_line.trim(),
                        p.assessment_points as f64,
                        if p.points_confirmed { 1 } else { 0 },
                        p.related_codes.trim(),
                        serde_json::to_string(&p.events)?,
                        now,
                        id,
                    ],
                )?;
                counts.projects_updated += 1;
                existing_projects[idx] = self.get_project_including_deleted(&id)?;
                id
            } else {
                let id = format!("proj-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
                self.conn.execute(
                    "INSERT INTO projects (
                        id, title, approval_number, category, level, discipline, status, visibility,
                        pi_user_id, pi_name, members_json, proposal_year, start_date, official_end_date,
                        core_question, framework_summary, expected_output_form, exemption_rule_note,
                        closing_requirements, funding_overview, short_code, research_line,
                        assessment_points, points_confirmed, related_codes, events_json,
                        created_by, created_at, updated_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7, 'private',
                        ?8, ?9, ?10, ?11, ?12, ?13,
                        ?14, ?15, ?16, ?17,
                        ?18, ?19, ?20, ?21,
                        ?22, ?23, ?24, ?25,
                        ?8, ?26, ?26
                    )",
                    params![
                        id,
                        clean_title,
                        p.approval_number.trim(),
                        p.category.trim(),
                        p.level.trim(),
                        p.discipline.trim(),
                        p.status.trim(),
                        self.user_id,
                        self_name,
                        serde_json::to_string(&members)?,
                        p.proposal_year,
                        normalize_opt_ref(p.start_date.as_deref()),
                        normalize_opt_ref(p.official_end_date.as_deref()),
                        p.core_question.trim(),
                        p.framework_summary.trim(),
                        p.expected_output_form.trim(),
                        p.exemption_rule_note.trim(),
                        serde_json::to_string(&p.closing_requirements)?,
                        serde_json::to_string(&p.funding_overview)?,
                        code_key,
                        p.research_line.trim(),
                        p.assessment_points as f64,
                        if p.points_confirmed { 1 } else { 0 },
                        p.related_codes.trim(),
                        serde_json::to_string(&p.events)?,
                        now,
                    ],
                )?;
                counts.projects_created += 1;
                existing_projects.push(self.get_project_including_deleted(&id)?);
                id
            };

            if !code_key.is_empty() {
                code_to_project.insert(
                    code_key.clone(),
                    (
                        proj_id.clone(),
                        clean_title.to_string(),
                        p.approval_number.trim().to_string(),
                    ),
                );
                code_to_entity.insert(
                    code_key,
                    ("project".to_string(), proj_id, clean_title.to_string()),
                );
            }
        }

        // 3. 写作稿件、投审稿轮次与自动晋升成果幂等 Upsert
        let mut active_focus_used = 0usize;

        for w in &bundle.writings {
            let code_key = w.short_code.trim().to_uppercase();
            let clean_title = w.title.trim();

            let matched_w_idx = if !code_key.is_empty() {
                existing_writings
                    .iter()
                    .position(|ew| ew.short_code.trim().eq_ignore_ascii_case(&code_key))
            } else {
                None
            }
            .or_else(|| {
                existing_writings
                    .iter()
                    .position(|ew| ew.title.trim() == clean_title)
            });

            let allow_focus = if w.is_active_focus {
                if active_focus_used < 2 {
                    active_focus_used += 1;
                    true
                } else {
                    false
                }
            } else {
                false
            };

            let mut co_authors = vec![WritingAuthorEntry {
                user_id: Some(self.user_id.clone()),
                name: self_name.clone(),
                order: 1,
                is_corresponding: true,
                contribution: Some(
                    if w.co_authors.is_empty() {
                        "独立作者"
                    } else {
                        "第一作者"
                    }
                    .to_string(),
                ),
            }];
            for (idx, ca_name) in w.co_authors.iter().enumerate() {
                let n = ca_name.trim();
                if !n.is_empty() {
                    co_authors.push(WritingAuthorEntry {
                        user_id: None,
                        name: n.to_string(),
                        order: (idx + 2) as i32,
                        is_corresponding: false,
                        contribution: None,
                    });
                }
            }

            let mut funding_links: Vec<WritingFundingLink> = Vec::new();
            for fc in &w.funded_by_codes {
                let fk = fc.trim().to_uppercase();
                if let Some((pid, ptitle, papp)) = code_to_project.get(&fk) {
                    let rank = (funding_links.len() + 1) as i32;
                    funding_links.push(WritingFundingLink {
                        project_id: pid.clone(),
                        project_title: ptitle.clone(),
                        approval_number: if papp.is_empty() {
                            None
                        } else {
                            Some(papp.clone())
                        },
                        rank,
                    });
                }
            }
            counts.project_funding_links_synced += funding_links.len();

            let est_weeks = w.estimated_weeks.round() as i32;
            let matched_promoted_ach_id = matched_w_idx
                .and_then(|idx| existing_writings[idx].promoted_achievement_id.clone());

            let writing_id = if let Some(idx) = matched_w_idx {
                let id = existing_writings[idx].id.clone();
                self.conn.execute(
                    "UPDATE writings SET
                        short_code = ?1, title = ?2, subtitle = ?3, writing_type = ?4,
                        status = ?5, language = ?6, target_words = ?7, current_words = ?8,
                        co_authors = ?9, funding_links = ?10, abstract_draft = ?11,
                        current_blocker = ?12, next_action = ?13, internal_target_date = ?14,
                        official_deadline = ?15, type_meta = ?16, research_line = ?17,
                        is_active_focus = ?18, estimated_weeks = ?19, assessment_points = ?20,
                        points_confirmed = ?21, related_codes = ?22, venue_tier_note = ?23,
                        events_json = ?24, updated_at = ?25
                     WHERE id = ?26",
                    params![
                        code_key,
                        clean_title,
                        w.subtitle.trim(),
                        w.writing_type.as_str(),
                        w.status.trim(),
                        w.language.trim(),
                        w.target_words,
                        w.current_words,
                        serde_json::to_string(&co_authors)?,
                        serde_json::to_string(&funding_links)?,
                        w.abstract_draft.trim(),
                        w.current_blocker.trim(),
                        w.next_action.trim(),
                        normalize_opt_ref(w.internal_target_date.as_deref()),
                        normalize_opt_ref(w.official_deadline.as_deref()),
                        serde_json::to_string(&w.type_meta)?,
                        w.research_line.trim(),
                        if allow_focus { 1 } else { 0 },
                        est_weeks,
                        w.assessment_points as f64,
                        if w.points_confirmed { 1 } else { 0 },
                        w.related_codes.trim(),
                        w.venue_tier_note.trim(),
                        serde_json::to_string(&w.events)?,
                        now,
                        id,
                    ],
                )?;
                counts.writings_updated += 1;
                id
            } else {
                let id = format!("wrt-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
                self.conn.execute(
                    "INSERT INTO writings (
                        id, title, subtitle, writing_type, status, visibility, language,
                        target_words, current_words, lead_author_id, lead_author_name,
                        co_authors, funding_links, abstract_draft, current_blocker, next_action,
                        internal_target_date, official_deadline, type_meta, short_code,
                        research_line, is_active_focus, estimated_weeks, assessment_points,
                        points_confirmed, related_codes, venue_tier_note, events_json,
                        created_by, created_at, updated_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, 'private', ?6,
                        ?7, ?8, ?9, ?10,
                        ?11, ?12, ?13, ?14, ?15,
                        ?16, ?17, ?18, ?19,
                        ?20, ?21, ?22, ?23,
                        ?24, ?25, ?26, ?27,
                        ?9, ?28, ?28
                    )",
                    params![
                        id,
                        clean_title,
                        w.subtitle.trim(),
                        w.writing_type.as_str(),
                        w.status.trim(),
                        w.language.trim(),
                        w.target_words,
                        w.current_words,
                        self.user_id,
                        self_name,
                        serde_json::to_string(&co_authors)?,
                        serde_json::to_string(&funding_links)?,
                        w.abstract_draft.trim(),
                        w.current_blocker.trim(),
                        w.next_action.trim(),
                        normalize_opt_ref(w.internal_target_date.as_deref()),
                        normalize_opt_ref(w.official_deadline.as_deref()),
                        serde_json::to_string(&w.type_meta)?,
                        code_key,
                        w.research_line.trim(),
                        if allow_focus { 1 } else { 0 },
                        est_weeks,
                        w.assessment_points as f64,
                        if w.points_confirmed { 1 } else { 0 },
                        w.related_codes.trim(),
                        w.venue_tier_note.trim(),
                        serde_json::to_string(&w.events)?,
                        now,
                    ],
                )?;
                counts.writings_created += 1;
                id
            };

            // 同步 promoteToAchievement -> achievements & project_achievements
            if let Some(prom) = &w.promote_to_achievement {
                let clean_venue = strip_book_marks(&prom.venue_name);
                let matched_j = if prom.achievement_type == "期刊论文" {
                    self.find_journal_by_name(&clean_venue)?
                } else {
                    None
                };
                let resolved_jid = matched_j.as_ref().map(|j| j.id.clone());
                let resolved_tier = matched_j
                    .as_ref()
                    .map(|j| j.tier.clone())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        if !prom.journal_tier_snapshot.trim().is_empty() {
                            Some(prom.journal_tier_snapshot.trim().to_string())
                        } else if !w.venue_tier_note.trim().is_empty() {
                            Some(w.venue_tier_note.trim().to_string())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();

                let authors_text = if w.co_authors.is_empty() {
                    self_name.clone()
                } else {
                    let all_ascii = w.language == "英文"
                        && w.co_authors
                            .iter()
                            .all(|s| s.chars().all(|c| (' '..='~').contains(&c)));
                    let sep = if all_ascii { ", " } else { "，" };
                    let mut names = vec![self_name.clone()];
                    names.extend(w.co_authors.iter().map(|s| s.trim().to_string()));
                    names.join(sep)
                };

                let pub_year = prom.published_year.or_else(|| {
                    prom.published_date
                        .as_deref()
                        .and_then(|d| d.get(0..4))
                        .and_then(|y| y.parse().ok())
                });

                let matched_ach_idx = matched_promoted_ach_id
                    .as_ref()
                    .and_then(|aid| existing_achievements.iter().position(|ea| &ea.id == aid))
                    .or_else(|| {
                        if !code_key.is_empty() {
                            existing_achievements
                                .iter()
                                .position(|ea| ea.short_code.trim().eq_ignore_ascii_case(&code_key))
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        existing_achievements
                            .iter()
                            .position(|ea| ea.title.trim() == clean_title)
                    });

                let ach_id = if let Some(aidx) = matched_ach_idx {
                    let aid = existing_achievements[aidx].id.clone();
                    self.conn.execute(
                        "UPDATE achievements SET
                            short_code = ?1, title = ?2, achievement_type = ?3, authors_text = ?4,
                            first_affiliation = ?5, journal_id = ?6, venue_name = ?7,
                            journal_tier_snapshot = ?8, published_date = ?9, published_year = ?10,
                            volume_issue_pages = ?11, doi = ?12, notes = ?13,
                            source_writing_id = ?14, research_line = ?15, assessment_points = ?16,
                            points_confirmed = ?17, related_codes = ?18, events_json = ?19,
                            updated_at = ?20
                         WHERE id = ?21",
                        params![
                            code_key,
                            clean_title,
                            prom.achievement_type.trim(),
                            authors_text,
                            prom.first_affiliation.trim(),
                            resolved_jid,
                            clean_venue,
                            resolved_tier,
                            normalize_opt_ref(prom.published_date.as_deref()),
                            pub_year,
                            prom.volume_issue_pages.trim(),
                            prom.doi.trim(),
                            prom.notes.trim(),
                            writing_id,
                            w.research_line.trim(),
                            w.assessment_points as f64,
                            if w.points_confirmed { 1 } else { 0 },
                            w.related_codes.trim(),
                            serde_json::to_string(&w.events)?,
                            now,
                            aid,
                        ],
                    )?;
                    counts.achievements_updated += 1;
                    existing_achievements[aidx] = self.get_achievement_including_deleted(&aid)?;
                    aid
                } else {
                    let aid =
                        format!("ach-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
                    self.conn.execute(
                        "INSERT INTO achievements (
                            id, title, achievement_type, visibility, authors_text, first_affiliation,
                            journal_id, venue_name, journal_tier_snapshot, published_date,
                            published_year, volume_issue_pages, doi, notes, source_writing_id,
                            short_code, research_line, assessment_points, points_confirmed,
                            related_codes, events_json, created_by, created_at, updated_at
                        ) VALUES (
                            ?1, ?2, ?3, 'private', ?4, ?5,
                            ?6, ?7, ?8, ?9,
                            ?10, ?11, ?12, ?13, ?14,
                            ?15, ?16, ?17, ?18,
                            ?19, ?20, ?21, ?22, ?22
                        )",
                        params![
                            aid,
                            clean_title,
                            prom.achievement_type.trim(),
                            authors_text,
                            prom.first_affiliation.trim(),
                            resolved_jid,
                            clean_venue,
                            resolved_tier,
                            normalize_opt_ref(prom.published_date.as_deref()),
                            pub_year,
                            prom.volume_issue_pages.trim(),
                            prom.doi.trim(),
                            prom.notes.trim(),
                            writing_id,
                            code_key,
                            w.research_line.trim(),
                            w.assessment_points as f64,
                            if w.points_confirmed { 1 } else { 0 },
                            w.related_codes.trim(),
                            serde_json::to_string(&w.events)?,
                            self.user_id,
                            now,
                        ],
                    )?;
                    counts.achievements_created += 1;
                    existing_achievements.push(self.get_achievement_including_deleted(&aid)?);
                    aid
                };

                self.conn.execute(
                    "UPDATE writings SET promoted_achievement_id = ?1, updated_at = ?2 WHERE id = ?3",
                    params![ach_id, now, writing_id],
                )?;

                self.conn.execute(
                    "DELETE FROM project_achievements WHERE achievement_id = ?1",
                    params![ach_id],
                )?;
                for fl in &funding_links {
                    let pa_id = format!("pa-{}", &Uuid::new_v4().simple().to_string()[..12]);
                    self.conn.execute(
                        "INSERT OR IGNORE INTO project_achievements (
                            id, project_id, achievement_id, funding_rank, note, created_at
                        ) VALUES (?1, ?2, ?3, ?4, '', ?5)",
                        params![pa_id, fl.project_id, ach_id, fl.rank, now],
                    )?;
                }
            }

            // 同步投审稿轮次
            if !w.submission_rounds.is_empty() {
                counts.submission_rounds_synced += w.submission_rounds.len();
                self.conn.execute(
                    "DELETE FROM writing_submission_rounds WHERE writing_id = ?1",
                    params![writing_id],
                )?;
                for (r_idx, r) in w.submission_rounds.iter().enumerate() {
                    let clean_jname = strip_book_marks(&r.journal_name);
                    let matched_j = self.find_journal_by_name(&clean_jname)?;
                    let jid = matched_j.as_ref().map(|j| j.id.clone());
                    let jname = matched_j
                        .as_ref()
                        .map(|j| j.name.clone())
                        .unwrap_or(clean_jname);
                    let jtier = matched_j
                        .as_ref()
                        .map(|j| j.tier.clone())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| r.journal_tier_snapshot.trim().to_string());

                    let rid = format!("sround-{}", &Uuid::new_v4().simple().to_string()[..12]);
                    self.conn.execute(
                        "INSERT INTO writing_submission_rounds (
                            id, writing_id, round_number, journal_id, journal_name,
                            journal_tier_snapshot, target_column, submitted_at, review_stage,
                            result, revision_deadline, decision_date, reviewer_comments,
                            created_at, updated_at
                        ) VALUES (
                            ?1, ?2, ?3, ?4, ?5,
                            ?6, ?7, ?8, ?9,
                            ?10, ?11, ?12, ?13,
                            ?14, ?14
                        )",
                        params![
                            rid,
                            writing_id,
                            (r_idx + 1) as i32,
                            jid,
                            jname,
                            jtier,
                            r.target_column.trim(),
                            normalize_opt_ref(r.submitted_at.as_deref()),
                            r.review_stage.trim(),
                            r.result.trim(),
                            normalize_opt_ref(r.revision_deadline.as_deref()),
                            normalize_opt_ref(r.decision_date.as_deref()),
                            r.reviewer_comments.trim(),
                            now,
                        ],
                    )?;
                }
            }

            if let Some(idx) = matched_w_idx {
                existing_writings[idx] = self.get_writing_including_deleted(&writing_id)?;
            } else {
                existing_writings.push(self.get_writing_including_deleted(&writing_id)?);
            }

            if !code_key.is_empty() {
                code_to_entity.insert(
                    code_key,
                    ("writing".to_string(), writing_id, clean_title.to_string()),
                );
            }
        }

        // 4. 行动待办（按标题幂等去重并绑定 linkedCode）
        let mut seen_todo_titles: HashSet<String> = existing_todos
            .iter()
            .map(|t| t.title.trim().to_string())
            .collect();

        for td in &bundle.todos {
            let clean_title = td.title.trim();
            if clean_title.is_empty() {
                continue;
            }
            if seen_todo_titles.contains(clean_title) {
                counts.todos_skipped_existing += 1;
                continue;
            }

            let linked = {
                let ck = td.linked_code.trim().to_uppercase();
                if ck.is_empty() {
                    None
                } else {
                    code_to_entity.get(&ck).cloned()
                }
            };
            let (letype, leid, letitle) = match linked {
                Some((t, i, tl)) => (Some(t), Some(i), Some(tl)),
                None => (None, None, None),
            };

            let tid = format!("todo-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
            self.conn.execute(
                "INSERT INTO todos (
                    id, title, description, module, linked_entity_type, linked_entity_id,
                    linked_entity_title, assignee_id, priority, is_today_focus, planned_date,
                    due_date, deadline_type, status, visibility, created_by, created_at, updated_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6,
                    ?7, ?8, ?9, ?10, ?11,
                    ?11, ?12, 'open', 'private', ?8, ?13, ?13
                )",
                params![
                    tid,
                    clean_title,
                    td.description.trim(),
                    td.module.trim(),
                    letype,
                    leid,
                    letitle,
                    self.user_id,
                    td.priority.as_str(),
                    if td.is_today_focus { 1 } else { 0 },
                    normalize_opt_ref(td.due_date.as_deref()),
                    td.deadline_type.as_str(),
                    now,
                ],
            )?;
            seen_todo_titles.insert(clean_title.to_string());
            counts.todos_created += 1;
        }

        let today = Local::now().format("%Y-%m-%d").to_string();
        let overview = self.ledger_overview(&today)?;
        let verification = ImportScoreVerification {
            sure: overview.score_summary.sure,
            pending: overview.score_summary.pending,
            confirmed_plus_pending: overview.score_summary.confirmed_plus_pending,
            hope: overview.score_summary.hope,
            total_potential: overview.score_summary.total_potential,
            pass_threshold: overview.score_summary.pass_threshold,
            good_threshold: overview.score_summary.good_threshold,
            active_effort_weeks: overview.score_summary.active_effort_weeks,
            total_effort_weeks: overview.score_summary.total_effort_weeks,
            total_ledger_items: overview.items.len(),
        };

        let bundle_title = if !bundle.meta.title.trim().is_empty() {
            bundle.meta.title
        } else {
            "科研成果总账导入包".to_string()
        };

        Ok(ImportLedgerReport {
            bundle_title,
            counts,
            verification,
        })
    }

    /// 导出当前本地科研总账为标准 `workstation-ledger-bundle-v1` JSON（支持跨端迁移与无损往返）
    pub fn export_ledger_bundle_json(&self) -> DbResult<String> {
        let scholar = self.scholar_profile()?;
        let projects = self.list_projects()?;
        let writings = self.list_writings()?;
        let achievements = self.list_achievements()?;
        let rounds_map = self.list_all_submission_rounds_map()?;
        let todos = self.list_todos(false)?;

        let proj_code_by_id: HashMap<String, String> = projects
            .iter()
            .filter(|p| !p.short_code.is_empty())
            .map(|p| (p.id.clone(), p.short_code.clone()))
            .collect();
        let wrt_code_by_id: HashMap<String, String> = writings
            .iter()
            .filter(|w| !w.short_code.is_empty())
            .map(|w| (w.id.clone(), w.short_code.clone()))
            .collect();
        let ach_by_id: HashMap<String, _> =
            achievements.iter().map(|a| (a.id.clone(), a)).collect();

        let assessment_profile = self.active_assessment_profile()?.map(|ap| {
            BundleAssessmentProfile {
                name: ap.name,
                is_active: ap.is_active,
                metric_unit: ap.metric_unit,
                pass_threshold: ap.pass_threshold,
                good_threshold: ap.good_threshold,
                deadline_date: ap.deadline_date,
                deadline_label: ap.deadline_label,
                period_end_date: ap.period_end_date,
                rule_summary: ap.rule_summary,
                scoring_rules: ap.scoring_rules,
                hard_conditions: ap.hard_conditions,
            }
        });

        let bundle_projects: Vec<BundleProject> = projects
            .iter()
            .map(|p| BundleProject {
                short_code: p.short_code.clone(),
                title: p.title.clone(),
                approval_number: p.approval_number.clone(),
                category: p.category.clone(),
                level: p.level.clone(),
                discipline: p.discipline.clone(),
                status: p.status.clone(),
                proposal_year: p.proposal_year,
                start_date: p.start_date.clone(),
                official_end_date: p.official_end_date.clone(),
                core_question: p.core_question.clone(),
                framework_summary: p.framework_summary.clone(),
                expected_output_form: p.expected_output_form.clone(),
                exemption_rule_note: p.exemption_rule_note.clone(),
                members: p
                    .members
                    .iter()
                    .filter(|m| m.role != "主持人")
                    .cloned()
                    .collect(),
                closing_requirements: p.closing_requirements.clone(),
                funding_overview: p.funding_overview.clone(),
                research_line: p.research_line.clone(),
                assessment_points: p.assessment_points,
                points_confirmed: p.points_confirmed,
                related_codes: p.related_codes.clone(),
                events: p.events.clone(),
            })
            .collect();

        let bundle_writings: Vec<BundleWriting> = writings
            .iter()
            .map(|w| {
                let co_authors: Vec<String> = w
                    .co_authors
                    .iter()
                    .filter(|ca| ca.name != scholar.name)
                    .map(|ca| ca.name.clone())
                    .collect();
                let funded_by_codes: Vec<String> = w
                    .funding_links
                    .iter()
                    .filter_map(|fl| proj_code_by_id.get(&fl.project_id).cloned())
                    .collect();
                let submission_rounds: Vec<BundleSubmissionRound> = rounds_map
                    .get(&w.id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| BundleSubmissionRound {
                        journal_name: r.journal_name,
                        journal_tier_snapshot: r.journal_tier_snapshot,
                        target_column: r.target_column,
                        submitted_at: r.submitted_at,
                        review_stage: r.review_stage,
                        result: r.result,
                        revision_deadline: r.revision_deadline,
                        decision_date: r.decision_date,
                        reviewer_comments: r.reviewer_comments,
                    })
                    .collect();
                let promote_to_achievement = w
                    .promoted_achievement_id
                    .as_ref()
                    .and_then(|aid| ach_by_id.get(aid))
                    .map(|a| BundlePromotion {
                        achievement_type: a.achievement_type.clone(),
                        venue_name: a.venue_name.clone(),
                        journal_tier_snapshot: a.journal_tier_snapshot.clone(),
                        published_date: a.published_date.clone(),
                        published_year: a.published_year,
                        volume_issue_pages: a.volume_issue_pages.clone(),
                        doi: a.doi.clone(),
                        first_affiliation: a.first_affiliation.clone(),
                        notes: a.notes.clone(),
                    });

                BundleWriting {
                    short_code: w.short_code.clone(),
                    title: w.title.clone(),
                    subtitle: w.subtitle.clone(),
                    writing_type: w.writing_type,
                    status: w.status.clone(),
                    language: w.language.clone(),
                    target_words: w.target_words,
                    current_words: w.current_words,
                    co_authors,
                    funded_by_codes,
                    abstract_draft: w.abstract_draft.clone(),
                    current_blocker: w.current_blocker.clone(),
                    next_action: w.next_action.clone(),
                    internal_target_date: w.internal_target_date.clone(),
                    official_deadline: w.official_deadline.clone(),
                    type_meta: w.type_meta.clone(),
                    research_line: w.research_line.clone(),
                    is_active_focus: w.is_active_focus,
                    estimated_weeks: w.estimated_weeks as f64,
                    assessment_points: w.assessment_points,
                    points_confirmed: w.points_confirmed,
                    related_codes: w.related_codes.clone(),
                    venue_tier_note: w.venue_tier_note.clone(),
                    events: w.events.clone(),
                    submission_rounds,
                    promote_to_achievement,
                }
            })
            .collect();

        let bundle_todos: Vec<BundleTodo> = todos
            .iter()
            .filter(|t| t.status == TodoStatus::Open)
            .map(|t| {
                let linked_code = match (t.linked_entity_type.as_deref(), t.linked_entity_id.as_deref()) {
                    (Some("project"), Some(pid)) => proj_code_by_id.get(pid).cloned().unwrap_or_default(),
                    (Some("writing"), Some(wid)) => wrt_code_by_id.get(wid).cloned().unwrap_or_default(),
                    _ => String::new(),
                };
                BundleTodo {
                    title: t.title.clone(),
                    description: t.description.clone(),
                    module: t.module.clone(),
                    linked_code,
                    priority: t.priority,
                    is_today_focus: t.is_today_focus,
                    due_date: t.due_date.clone(),
                    deadline_type: t.deadline_type,
                }
            })
            .collect();

        let bundle = WorkstationLedgerBundle {
            version: "workstation-ledger-bundle-v1".to_string(),
            meta: BundleMeta {
                preset_id: None,
                title: format!("{} 科研成果总账导出快照", scholar.name),
                description: format!(
                    "含 {} 项课题、{} 项写作稿件与 {} 项成果",
                    bundle_projects.len(),
                    bundle_writings.len(),
                    achievements.len()
                ),
                target_email: scholar.email,
                author_self_dynamic: true,
                source_file: "folio-desktop".to_string(),
                generated_at: Utc::now().to_rfc3339(),
            },
            assessment_profile,
            research_lines: self.research_lines()?,
            custom_project_categories: self.custom_project_categories()?,
            projects: bundle_projects,
            writings: bundle_writings,
            todos: bundle_todos,
        };

        serde_json::to_string_pretty(&bundle).map_err(DbError::from)
    }

    // ========================================================================
    // 2. 本地 SQLite 一致性快照备份与在线无损恢复（支持冷备至 Seafile）
    // ========================================================================

    /// 使用 `VACUUM INTO` 生成单文件一致性 SQLite 快照（自动合并当前 WAL 事务，不锁活跃库）
    pub fn create_snapshot_backup(&self, target_dir: &Path) -> DbResult<SnapshotInfo> {
        fs::create_dir_all(target_dir)?;
        let ts = Local::now().format("%Y%m%d_%H%M%S_%3f");
        let file_name = format!("folio_snapshot_{ts}.db");
        let full_path = target_dir.join(&file_name);
        if full_path.exists() {
            fs::remove_file(&full_path)?;
        }

        let escaped_path = full_path.to_string_lossy().replace('\'', "''");
        self.conn
            .execute_batch(&format!("VACUUM INTO '{escaped_path}';"))?;

        let meta = fs::metadata(&full_path)?;
        Ok(SnapshotInfo {
            file_name,
            full_path: full_path.display().to_string(),
            size_bytes: meta.len(),
            modified_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        })
    }

    pub fn list_snapshot_backups(backups_dir: &Path) -> DbResult<Vec<SnapshotInfo>> {
        if !backups_dir.exists() {
            return Ok(Vec::new());
        }
        let mut items = Vec::new();
        for entry in fs::read_dir(backups_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("db") {
                continue;
            }
            let meta = entry.metadata()?;
            let modified_at = meta
                .modified()
                .ok()
                .map(|st| {
                    let dt: DateTime<Local> = st.into();
                    dt.format("%Y-%m-%d %H:%M:%S").to_string()
                })
                .unwrap_or_default();
            items.push(SnapshotInfo {
                file_name: entry.file_name().to_string_lossy().to_string(),
                full_path: path.display().to_string(),
                size_bytes: meta.len(),
                modified_at,
            });
        }
        items.sort_by(|a, b| b.file_name.cmp(&a.file_name));
        Ok(items)
    }

    /// 从快照文件在线无损恢复至当前连接（基于 SQLite 官方 Online Backup API）
    pub fn restore_snapshot_backup(&mut self, snapshot_path: &Path) -> DbResult<()> {
        if !snapshot_path.exists() {
            return Err(DbError::NotFound(format!(
                "快照文件不存在: {}",
                snapshot_path.display()
            )));
        }
        let src_conn = Connection::open(snapshot_path)?;
        // 校验源快照确为有效 Folio SQLite 库
        let journal_cnt: i64 = src_conn
            .query_row("SELECT COUNT(*) FROM journals", [], |r| r.get(0))
            .map_err(|_| DbError::Validation("所选文件不是有效的 Folio 快照数据库".to_string()))?;
        if journal_cnt == 0 {
            return Err(DbError::Validation("快照库缺少基础期刊数据".to_string()));
        }

        {
            let backup = Backup::new(&src_conn, &mut self.conn)?;
            backup.run_to_completion(200, StdDuration::from_millis(5), None)?;
        }
        crate::migrations::run_migrations(&mut self.conn)?;
        Ok(())
    }
}

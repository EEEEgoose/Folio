use chrono::{Duration, NaiveDate, Utc};
use folio_core::{
    compute_semester_schedule_for_date, decide_sync_action, default_student_milestones, sha256_hex,
    Course, CourseAssessmentNode, CourseSession, DeadlineType, FeedItem, FeedSource,
    HolidayAdjustmentRule, Idea, LedgerTimelineEvent, LocalDeadlineAlert, McpPendingAction,
    McpTokenRecord, Meeting, MeetingActionItem, NewCourseInput,
    NewFeedSourceInput, NewIdeaInput, NewMeetingInput, NewProjectInput, NewStudentInput,
    NewTodoInput, NewWritingInput, NewZoteroLinkInput, ParsedFeedEntry, Semester,
    SemesterDaySchedule, Student, StudentMilestone, SupervisionRecord, SyncOp, Todo, TodoPriority,
    Visibility, ZoteroConfig, ZoteroLink,
};
use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{DbError, DbResult};
use crate::{normalize_opt_ref, normalize_opt_str, FolioDb};

impl FolioDb {
    // ========================================================================
    // 1. 会议管理（课题组例会 / 讲座沙龙 / 外部学术会议 / 课题论证会 / 教学事务会）
    // ========================================================================

    pub fn list_meetings(&self) -> DbResult<Vec<Meeting>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.title, m.meeting_type, m.status, m.visibility, m.group_id,
                m.start_time, m.end_time, m.timezone, m.location, m.online_url,
                m.agenda_items, m.notes, m.minutes, m.action_items, m.type_meta, m.events_json,
                COALESCE(s.is_pinned, 0), m.created_by, m.created_at, m.updated_at, m.deleted_at
             FROM meetings m
             LEFT JOIN user_entity_states s
               ON s.user_id = ?1 AND s.entity_type = 'meeting' AND s.entity_id = m.id
             WHERE m.deleted_at IS NULL
             ORDER BY COALESCE(s.is_pinned, 0) DESC, m.start_time DESC, m.updated_at DESC",
        )?;
        let rows = stmt.query_map(params![self.user_id], Self::map_meeting_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_meeting_including_deleted(&self, id: &str) -> DbResult<Meeting> {
        self.conn
            .query_row(
                "SELECT
                    m.id, m.title, m.meeting_type, m.status, m.visibility, m.group_id,
                    m.start_time, m.end_time, m.timezone, m.location, m.online_url,
                    m.agenda_items, m.notes, m.minutes, m.action_items, m.type_meta, m.events_json,
                    COALESCE(s.is_pinned, 0), m.created_by, m.created_at, m.updated_at, m.deleted_at
                 FROM meetings m
                 LEFT JOIN user_entity_states s
                   ON s.user_id = ?1 AND s.entity_type = 'meeting' AND s.entity_id = m.id
                 WHERE m.id = ?2",
                params![self.user_id, id],
                Self::map_meeting_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("会议不存在: {id}")))
    }

    fn map_meeting_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Meeting> {
        let vis_str: String = row.get(4)?;
        let agenda_str: String = row.get(11)?;
        let actions_str: String = row.get(14)?;
        let meta_str: String = row.get(15)?;
        let events_str: String = row.get(16)?;
        Ok(Meeting {
            id: row.get(0)?,
            title: row.get(1)?,
            meeting_type: row.get(2)?,
            status: row.get(3)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(5)?),
            start_time: row.get(6)?,
            end_time: normalize_opt_str(row.get(7)?),
            timezone: row.get(8)?,
            location: row.get(9)?,
            online_url: row.get(10)?,
            agenda_items: serde_json::from_str(&agenda_str).unwrap_or_default(),
            notes: row.get(12)?,
            minutes: row.get(13)?,
            action_items: serde_json::from_str(&actions_str).unwrap_or_default(),
            type_meta: serde_json::from_str(&meta_str).unwrap_or_default(),
            events: serde_json::from_str(&events_str).unwrap_or_default(),
            is_pinned: row.get::<_, i64>(17)? != 0,
            created_by: row.get(18)?,
            created_at: row.get(19)?,
            updated_at: row.get(20)?,
            deleted_at: normalize_opt_str(row.get(21)?),
        })
    }

    pub fn create_meeting(&mut self, input: &NewMeetingInput) -> DbResult<Meeting> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("会议标题不能为空".to_string()));
        }
        let id = format!("mtg-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();
        let start_time = if input.start_time.trim().is_empty() {
            now[..16].to_string()
        } else {
            input.start_time.trim().to_string()
        };
        let mtype = if input.meeting_type.trim().is_empty() {
            "lab_meeting"
        } else {
            input.meeting_type.trim()
        };
        let status = if input.status.trim().is_empty() {
            "已安排"
        } else {
            input.status.trim()
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO meetings (
                id, title, meeting_type, status, visibility, group_id, start_time, end_time,
                timezone, location, online_url, agenda_items, notes, minutes, action_items,
                type_meta, events_json, created_by, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                'Asia/Shanghai', ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18, ?18
             )",
            params![
                id,
                title,
                mtype,
                status,
                input.visibility.as_str(),
                normalize_opt_ref(input.group_id.as_deref()),
                start_time,
                normalize_opt_ref(input.end_time.as_deref()),
                input.location.trim(),
                input.online_url.trim(),
                serde_json::to_string(&input.agenda_items)?,
                input.notes.trim(),
                input.minutes.trim(),
                serde_json::to_string(&input.action_items)?,
                serde_json::to_string(&input.type_meta)?,
                serde_json::to_string(&input.events)?,
                user_id,
                now,
            ],
        )?;

        if let Some(op) = decide_sync_action(None, input.visibility, false, false) {
            Self::append_outbox_tx(
                &tx,
                input.group_id.as_deref(),
                input.visibility,
                "meeting",
                &id,
                op,
                "{}",
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_meeting_including_deleted(&id)
    }

    pub fn update_meeting(&mut self, id: &str, input: &NewMeetingInput) -> DbResult<Meeting> {
        let title = input.title.trim();
        if title.is_empty() {
            return Err(DbError::Validation("会议标题不能为空".to_string()));
        }
        let prev = self.get_meeting_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE meetings SET
                title = ?1, meeting_type = ?2, status = ?3, visibility = ?4,
                start_time = ?5, end_time = ?6, location = ?7, online_url = ?8,
                agenda_items = ?9, notes = ?10, minutes = ?11, action_items = ?12,
                type_meta = ?13, events_json = ?14, updated_at = ?15
             WHERE id = ?16",
            params![
                title,
                input.meeting_type.trim(),
                input.status.trim(),
                input.visibility.as_str(),
                input.start_time.trim(),
                normalize_opt_ref(input.end_time.as_deref()),
                input.location.trim(),
                input.online_url.trim(),
                serde_json::to_string(&input.agenda_items)?,
                input.notes.trim(),
                input.minutes.trim(),
                serde_json::to_string(&input.action_items)?,
                serde_json::to_string(&input.type_meta)?,
                serde_json::to_string(&input.events)?,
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
            Self::append_outbox_tx(
                &tx,
                prev.group_id.as_deref(),
                input.visibility,
                "meeting",
                id,
                op,
                "{}",
                &hlc,
                &user_id,
                &now,
            )?;
        }
        tx.commit()?;
        self.get_meeting_including_deleted(id)
    }

    pub fn save_meeting_minutes_and_actions(
        &mut self,
        id: &str,
        minutes: &str,
        action_items: &[MeetingActionItem],
    ) -> DbResult<Meeting> {
        let prev = self.get_meeting_including_deleted(id)?;
        let mut input = NewMeetingInput {
            title: prev.title,
            meeting_type: prev.meeting_type,
            status: if !minutes.trim().is_empty() && prev.status == "已安排" {
                "已完成".to_string()
            } else {
                prev.status
            },
            visibility: prev.visibility,
            group_id: prev.group_id,
            start_time: prev.start_time,
            end_time: prev.end_time,
            location: prev.location,
            online_url: prev.online_url,
            notes: prev.notes,
            minutes: minutes.to_string(),
            agenda_items: prev.agenda_items,
            action_items: action_items.to_vec(),
            type_meta: prev.type_meta,
            events: prev.events,
        };
        for item in &mut input.action_items {
            if item.id.trim().is_empty() {
                item.id = format!("act-{}", &Uuid::new_v4().simple().to_string()[..10]);
            }
        }
        self.update_meeting(id, &input)
    }

    /// 幂等将会议行动项批量转化为双轨截止待办（继承会议可见性与关联引用，已转化项自动跳过）
    pub fn extract_meeting_todos(&mut self, meeting_id: &str) -> DbResult<Vec<Todo>> {
        let mtg = self.get_meeting_including_deleted(meeting_id)?;
        let mut actions = mtg.action_items.clone();
        let mut created_todos = Vec::new();
        let mut mutated = false;

        for act in &mut actions {
            if act.title.trim().is_empty() || act.extracted_todo_id.is_some() {
                continue;
            }
            let desc = if act.assignee_name.trim().is_empty() {
                format!("源自会议《{}》行动项", mtg.title)
            } else {
                format!(
                    "源自会议《{}》行动项 · 责任人：{}",
                    mtg.title,
                    act.assignee_name.trim()
                )
            };
            let todo = self.create_todo(&NewTodoInput {
                title: act.title.trim().to_string(),
                description: desc,
                module: "meeting".to_string(),
                linked_entity_title: Some(mtg.title.clone()),
                priority: TodoPriority::Medium,
                is_today_focus: false,
                planned_date: None,
                due_date: act.due_date.clone(),
                deadline_type: DeadlineType::Internal,
                visibility: mtg.visibility,
                group_id: mtg.group_id.clone(),
                tags: vec!["组会行动项".to_string()],
            })?;
            let _ = self.conn.execute(
                "UPDATE todos SET linked_entity_type = 'meeting', linked_entity_id = ?1 WHERE id = ?2",
                params![mtg.id, todo.id],
            );
            act.extracted_todo_id = Some(todo.id.clone());
            created_todos.push(todo);
            mutated = true;
        }

        if mutated {
            let _ = self.save_meeting_minutes_and_actions(meeting_id, &mtg.minutes, &actions)?;
        }
        Ok(created_todos)
    }

    pub fn soft_delete_meeting(&mut self, id: &str) -> DbResult<()> {
        let prev = self.get_meeting_including_deleted(id)?;
        let now = Utc::now().to_rfc3339();
        let hlc = self.next_hlc();
        let user_id = self.user_id.clone();

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE meetings SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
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
                "meeting",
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
    // 2. 保留外围模块 1：教学排课、节假日调休与研究生培养档案
    // ========================================================================

    pub fn ensure_default_semester(&self) -> DbResult<Semester> {
        let existing = self.list_semesters()?;
        if let Some(cur) = existing.iter().find(|s| s.is_current) {
            return Ok(cur.clone());
        }
        if let Some(first) = existing.into_iter().next() {
            return Ok(first);
        }
        self.create_semester("2026-2027 学年第一学期", "2026-09-07", 18, true)
    }

    pub fn list_semesters(&self) -> DbResult<Vec<Semester>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, first_monday_date, total_weeks, is_current, adjustments_json, created_by, created_at
             FROM semesters
             ORDER BY is_current DESC, first_monday_date DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let adj_str: String = r.get(5)?;
            Ok(Semester {
                id: r.get(0)?,
                name: r.get(1)?,
                first_monday_date: r.get(2)?,
                total_weeks: r.get(3)?,
                is_current: r.get::<_, i64>(4)? != 0,
                adjustments: serde_json::from_str(&adj_str).unwrap_or_default(),
                created_by: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn create_semester(
        &self,
        name: &str,
        first_monday_date: &str,
        total_weeks: i32,
        is_current: bool,
    ) -> DbResult<Semester> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("学期名称不能为空".to_string()));
        }
        let id = format!("sem-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        if is_current {
            self.conn
                .execute("UPDATE semesters SET is_current = 0", [])?;
        }
        self.conn.execute(
            "INSERT INTO semesters (id, name, first_monday_date, total_weeks, is_current, adjustments_json, created_by, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '[]', ?6, ?7)",
            params![
                id,
                clean_name,
                first_monday_date.trim(),
                total_weeks.clamp(1, 30),
                if is_current { 1 } else { 0 },
                self.user_id,
                now
            ],
        )?;
        self.list_semesters()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn add_semester_adjustment(
        &self,
        semester_id: &str,
        rule: HolidayAdjustmentRule,
    ) -> DbResult<Semester> {
        let mut sem = self
            .list_semesters()?
            .into_iter()
            .find(|s| s.id == semester_id)
            .ok_or_else(|| DbError::NotFound(format!("学期不存在: {semester_id}")))?;
        sem.adjustments.retain(|r| r.date != rule.date);
        sem.adjustments.push(rule);
        sem.adjustments.sort_by(|a, b| a.date.cmp(&b.date));
        self.conn.execute(
            "UPDATE semesters SET adjustments_json = ?1 WHERE id = ?2",
            params![serde_json::to_string(&sem.adjustments)?, semester_id],
        )?;
        Ok(sem)
    }

    pub fn delete_semester_adjustment(&self, semester_id: &str, date: &str) -> DbResult<Semester> {
        let mut sem = self
            .list_semesters()?
            .into_iter()
            .find(|s| s.id == semester_id)
            .ok_or_else(|| DbError::NotFound(format!("学期不存在: {semester_id}")))?;
        sem.adjustments.retain(|r| r.date != date);
        self.conn.execute(
            "UPDATE semesters SET adjustments_json = ?1 WHERE id = ?2",
            params![serde_json::to_string(&sem.adjustments)?, semester_id],
        )?;
        Ok(sem)
    }

    pub fn semester_schedule_for_date(&self, target_ymd: &str) -> DbResult<SemesterDaySchedule> {
        let sem = self.ensure_default_semester()?;
        let courses = self.list_courses(Some(&sem.id))?;
        compute_semester_schedule_for_date(&sem, &courses, target_ymd)
            .ok_or_else(|| DbError::Validation(format!("无效的日期格式: {target_ymd}")))
    }

    pub fn list_courses(&self, semester_id: Option<&str>) -> DbResult<Vec<Course>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                c.id, c.semester_id, c.name, c.course_code, c.target_audience, c.course_type,
                c.credits, c.total_hours, c.start_week, c.end_week, c.week_parity, c.weekday,
                c.time_slot, c.classroom, c.instructors_text, c.assessment_method, c.assessment_nodes,
                c.zotero_collection_key, c.visibility, c.group_id,
                (SELECT COUNT(*) FROM course_sessions cs WHERE cs.course_id = c.id),
                c.created_by, c.created_at, c.updated_at, c.deleted_at
             FROM courses c
             WHERE c.deleted_at IS NULL
               AND (?1 IS NULL OR c.semester_id = ?1)
             ORDER BY c.weekday ASC, c.time_slot ASC",
        )?;
        let rows = stmt.query_map(params![semester_id], Self::map_course_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn map_course_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Course> {
        let nodes_str: String = row.get(16)?;
        let vis_str: String = row.get(18)?;
        let nodes: Vec<CourseAssessmentNode> =
            serde_json::from_str(&nodes_str).unwrap_or_default();
        Ok(Course {
            id: row.get(0)?,
            semester_id: row.get(1)?,
            name: row.get(2)?,
            course_code: row.get(3)?,
            target_audience: row.get(4)?,
            course_type: row.get(5)?,
            credits: row.get(6)?,
            total_hours: row.get(7)?,
            start_week: row.get(8)?,
            end_week: row.get(9)?,
            week_parity: row.get(10)?,
            weekday: row.get(11)?,
            time_slot: row.get(12)?,
            classroom: row.get(13)?,
            instructors_text: row.get(14)?,
            assessment_method: row.get(15)?,
            assessment_nodes: nodes,
            zotero_collection_key: row.get(17)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(19)?),
            session_count: row.get::<_, i64>(20)?.max(0) as usize,
            created_by: row.get(21)?,
            created_at: row.get(22)?,
            updated_at: row.get(23)?,
            deleted_at: normalize_opt_str(row.get(24)?),
        })
    }

    pub fn create_course(&self, input: &NewCourseInput) -> DbResult<Course> {
        let clean_name = input.name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("课程名称不能为空".to_string()));
        }
        let sem_id = if input.semester_id.trim().is_empty() {
            self.ensure_default_semester()?.id
        } else {
            input.semester_id.trim().to_string()
        };
        let scholar = self.scholar_profile()?;
        let id = format!("crs-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        let instructors = if input.instructors_text.trim().is_empty() {
            scholar.name
        } else {
            input.instructors_text.trim().to_string()
        };

        self.conn.execute(
            "INSERT INTO courses (
                id, semester_id, name, course_code, target_audience, course_type,
                credits, total_hours, start_week, end_week, week_parity, weekday,
                time_slot, classroom, instructors_text, assessment_method, assessment_nodes,
                zotero_collection_key, visibility, created_by, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, '[]',
                ?17, ?18, ?19, ?20, ?20
             )",
            params![
                id,
                sem_id,
                clean_name,
                input.course_code.trim(),
                input.target_audience.trim(),
                input.course_type.trim(),
                input.credits,
                input.total_hours,
                input.start_week.max(1),
                input.end_week.max(input.start_week),
                input.week_parity.trim(),
                input.weekday.clamp(1, 7),
                input.time_slot.trim(),
                input.classroom.trim(),
                instructors,
                input.assessment_method.trim(),
                input.zotero_collection_key.trim(),
                input.visibility.as_str(),
                self.user_id,
                now,
            ],
        )?;

        self.list_courses(None)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn soft_delete_course(&self, course_id: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE courses SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, course_id],
        )?;
        Ok(())
    }

    pub fn list_course_sessions(&self, course_id: &str) -> DbResult<Vec<CourseSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, course_id, week_number, topic, objectives, readings_note, reflection_log, updated_at
             FROM course_sessions
             WHERE course_id = ?1
             ORDER BY week_number ASC",
        )?;
        let rows = stmt.query_map(params![course_id], |r| {
            Ok(CourseSession {
                id: r.get(0)?,
                course_id: r.get(1)?,
                week_number: r.get(2)?,
                topic: r.get(3)?,
                objectives: r.get(4)?,
                readings_note: r.get(5)?,
                reflection_log: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_course_session(
        &self,
        course_id: &str,
        week_number: i32,
        topic: &str,
        readings_note: &str,
        reflection_log: &str,
    ) -> DbResult<CourseSession> {
        if topic.trim().is_empty() {
            return Err(DbError::Validation("教学周主题不能为空".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM course_sessions WHERE course_id = ?1 AND week_number = ?2",
                params![course_id, week_number],
                |r| r.get(0),
            )
            .optional()?;

        let id = match existing_id {
            Some(eid) => {
                self.conn.execute(
                    "UPDATE course_sessions
                     SET topic = ?1, readings_note = ?2, reflection_log = ?3, updated_at = ?4
                     WHERE id = ?5",
                    params![
                        topic.trim(),
                        readings_note.trim(),
                        reflection_log.trim(),
                        now,
                        eid
                    ],
                )?;
                eid
            }
            None => {
                let nid = format!("cses-{}", &Uuid::new_v4().simple().to_string()[..10]);
                self.conn.execute(
                    "INSERT INTO course_sessions (id, course_id, week_number, topic, objectives, readings_note, reflection_log, updated_at)
                     VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, ?7)",
                    params![
                        nid,
                        course_id,
                        week_number.max(1),
                        topic.trim(),
                        readings_note.trim(),
                        reflection_log.trim(),
                        now
                    ],
                )?;
                nid
            }
        };

        self.list_course_sessions(course_id)?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn list_students(&self) -> DbResult<Vec<Student>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                s.id, s.name, s.student_number, s.enrollment_year, s.program_type,
                s.advisor_name, s.research_direction, s.expected_graduation, s.current_status,
                s.linked_thesis_writing_id, s.milestones_json, s.faculty_only_memo,
                s.visibility, s.group_id,
                (SELECT COUNT(*) FROM supervision_records sr WHERE sr.student_id = s.id),
                s.created_by, s.created_at, s.updated_at, s.deleted_at
             FROM students s
             WHERE s.deleted_at IS NULL
             ORDER BY s.enrollment_year DESC, s.name ASC",
        )?;
        let rows = stmt.query_map([], Self::map_student_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_student_including_deleted(&self, student_id: &str) -> DbResult<Student> {
        self.conn
            .query_row(
                "SELECT
                    s.id, s.name, s.student_number, s.enrollment_year, s.program_type,
                    s.advisor_name, s.research_direction, s.expected_graduation, s.current_status,
                    s.linked_thesis_writing_id, s.milestones_json, s.faculty_only_memo,
                    s.visibility, s.group_id,
                    (SELECT COUNT(*) FROM supervision_records sr WHERE sr.student_id = s.id),
                    s.created_by, s.created_at, s.updated_at, s.deleted_at
                 FROM students s WHERE s.id = ?1",
                params![student_id],
                Self::map_student_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("学生档案不存在: {student_id}")))
    }

    fn map_student_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Student> {
        let ms_str: String = row.get(10)?;
        let vis_str: String = row.get(12)?;
        let mut milestones: Vec<StudentMilestone> =
            serde_json::from_str(&ms_str).unwrap_or_default();
        if milestones.is_empty() {
            milestones = default_student_milestones();
        }
        Ok(Student {
            id: row.get(0)?,
            name: row.get(1)?,
            student_number: row.get(2)?,
            enrollment_year: row.get(3)?,
            program_type: row.get(4)?,
            advisor_name: row.get(5)?,
            research_direction: row.get(6)?,
            expected_graduation: row.get(7)?,
            current_status: row.get(8)?,
            linked_thesis_writing_id: normalize_opt_str(row.get(9)?),
            milestones,
            faculty_only_memo: row.get(11)?,
            visibility: vis_str.parse().unwrap_or(Visibility::Private),
            group_id: normalize_opt_str(row.get(13)?),
            supervision_count: row.get::<_, i64>(14)?.max(0) as usize,
            created_by: row.get(15)?,
            created_at: row.get(16)?,
            updated_at: row.get(17)?,
            deleted_at: normalize_opt_str(row.get(18)?),
        })
    }

    pub fn create_student(&self, input: &NewStudentInput) -> DbResult<Student> {
        let clean_name = input.name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("学生姓名不能为空".to_string()));
        }
        let scholar = self.scholar_profile()?;
        let id = format!("stu-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        let milestones = default_student_milestones();

        self.conn.execute(
            "INSERT INTO students (
                id, name, student_number, enrollment_year, program_type, advisor_id,
                advisor_name, research_direction, expected_graduation, current_status,
                linked_thesis_writing_id, milestones_json, faculty_only_memo, visibility,
                created_by, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
            params![
                id,
                clean_name,
                input.student_number.trim(),
                input.enrollment_year,
                input.program_type.trim(),
                self.user_id,
                scholar.name,
                input.research_direction.trim(),
                input.expected_graduation.trim(),
                if input.current_status.trim().is_empty() {
                    "在读"
                } else {
                    input.current_status.trim()
                },
                normalize_opt_ref(input.linked_thesis_writing_id.as_deref()),
                serde_json::to_string(&milestones)?,
                input.faculty_only_memo.trim(),
                input.visibility.as_str(),
                self.user_id,
                now,
            ],
        )?;
        self.get_student_including_deleted(&id)
    }

    pub fn toggle_student_milestone(&self, student_id: &str, step_index: usize) -> DbResult<Student> {
        let mut stu = self.get_student_including_deleted(student_id)?;
        let now = Utc::now().to_rfc3339();
        if let Some(m) = stu.milestones.get_mut(step_index) {
            m.done = !m.done;
            m.completed_date = if m.done {
                Some(now[..10].to_string())
            } else {
                None
            };
        }
        self.conn.execute(
            "UPDATE students SET milestones_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![serde_json::to_string(&stu.milestones)?, now, student_id],
        )?;
        self.get_student_including_deleted(student_id)
    }

    pub fn update_student_faculty_memo(&self, student_id: &str, memo: &str) -> DbResult<Student> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE students SET faculty_only_memo = ?1, updated_at = ?2 WHERE id = ?3",
            params![memo.trim(), now, student_id],
        )?;
        self.get_student_including_deleted(student_id)
    }

    pub fn soft_delete_student(&self, student_id: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE students SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, student_id],
        )?;
        Ok(())
    }

    pub fn list_supervision_records(&self, student_id: &str) -> DbResult<Vec<SupervisionRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, student_id, record_date, record_kind, student_progress,
                    advisor_feedback, next_submission_date, created_by, created_by_name, created_at
             FROM supervision_records
             WHERE student_id = ?1
             ORDER BY record_date DESC, created_at DESC",
        )?;
        let rows = stmt.query_map(params![student_id], |r| {
            Ok(SupervisionRecord {
                id: r.get(0)?,
                student_id: r.get(1)?,
                record_date: r.get(2)?,
                record_kind: r.get(3)?,
                student_progress: r.get(4)?,
                advisor_feedback: r.get(5)?,
                next_submission_date: normalize_opt_str(r.get(6)?),
                created_by: r.get(7)?,
                created_by_name: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn append_supervision_record(
        &self,
        student_id: &str,
        record_date: &str,
        record_kind: &str,
        student_progress: &str,
        advisor_feedback: &str,
        next_submission_date: Option<&str>,
    ) -> DbResult<SupervisionRecord> {
        if student_progress.trim().is_empty() && advisor_feedback.trim().is_empty() {
            return Err(DbError::Validation(
                "指导进展与导师反馈不能同时为空".to_string(),
            ));
        }
        let scholar = self.scholar_profile()?;
        let id = format!("sup-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();
        let rdate = if record_date.trim().is_empty() {
            &now[..10]
        } else {
            record_date.trim()
        };
        let rkind = if record_kind.trim().is_empty() {
            "日常指导"
        } else {
            record_kind.trim()
        };

        self.conn.execute(
            "INSERT INTO supervision_records (
                id, student_id, record_date, record_kind, student_progress,
                advisor_feedback, next_submission_date, created_by, created_by_name, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                student_id,
                rdate,
                rkind,
                student_progress.trim(),
                advisor_feedback.trim(),
                normalize_opt_ref(next_submission_date),
                self.user_id,
                scholar.name,
                now,
            ],
        )?;

        self.list_supervision_records(student_id)?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    // ========================================================================
    // 3. 保留外围模块 2：RSS / Crossref 学术动态订阅与一键转选题灵感
    // ========================================================================

    pub fn list_feed_sources(&self) -> DbResult<Vec<FeedSource>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                fs.id, fs.name, fs.source_type, fs.feed_url, fs.issn, fs.category,
                fs.linked_journal_id, fs.visibility, fs.group_id, fs.is_active,
                fs.poll_interval_hours, fs.last_fetched_at, fs.last_error,
                (SELECT COUNT(*) FROM feed_items fi WHERE fi.source_id = fs.id),
                fs.created_by, fs.created_at, fs.updated_at
             FROM feed_sources fs
             ORDER BY fs.updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let vis_str: String = r.get(7)?;
            Ok(FeedSource {
                id: r.get(0)?,
                name: r.get(1)?,
                source_type: r.get(2)?,
                feed_url: r.get(3)?,
                issn: r.get(4)?,
                category: r.get(5)?,
                linked_journal_id: normalize_opt_str(r.get(6)?),
                visibility: vis_str.parse().unwrap_or(Visibility::Private),
                group_id: normalize_opt_str(r.get(8)?),
                is_active: r.get::<_, i64>(9)? != 0,
                poll_interval_hours: r.get(10)?,
                last_fetched_at: normalize_opt_str(r.get(11)?),
                last_error: r.get(12)?,
                item_count: r.get::<_, i64>(13)?.max(0) as usize,
                created_by: r.get(14)?,
                created_at: r.get(15)?,
                updated_at: r.get(16)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn create_feed_source(&self, input: &NewFeedSourceInput) -> DbResult<FeedSource> {
        let clean_name = input.name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("订阅源名称不能为空".to_string()));
        }
        let stype = if input.source_type == "crossref" {
            "crossref"
        } else {
            "rss"
        };
        if stype == "rss" && input.feed_url.trim().is_empty() {
            return Err(DbError::Validation("RSS 订阅源 URL 不能为空".to_string()));
        }
        if stype == "crossref" && input.issn.trim().is_empty() {
            return Err(DbError::Validation("Crossref 订阅源需填写期刊 ISSN".to_string()));
        }
        let id = format!("fsrc-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now().to_rfc3339();

        self.conn.execute(
            "INSERT INTO feed_sources (
                id, name, source_type, feed_url, issn, category, linked_journal_id,
                visibility, is_active, poll_interval_hours, created_by, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 12, ?9, ?10, ?10)",
            params![
                id,
                clean_name,
                stype,
                input.feed_url.trim(),
                input.issn.trim(),
                if input.category.trim().is_empty() {
                    "期刊最新目录"
                } else {
                    input.category.trim()
                },
                normalize_opt_ref(input.linked_journal_id.as_deref()),
                input.visibility.as_str(),
                self.user_id,
                now,
            ],
        )?;

        self.list_feed_sources()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn delete_feed_source(&self, source_id: &str) -> DbResult<()> {
        self.conn.execute(
            "DELETE FROM feed_sources WHERE id = ?1",
            params![source_id],
        )?;
        Ok(())
    }

    /// 幂等写入拉取解析得到的 RSS / Crossref 动态条目，返回新增条数
    pub fn ingest_parsed_feed_entries(
        &self,
        source_id: &str,
        entries: &[ParsedFeedEntry],
    ) -> DbResult<usize> {
        let now = Utc::now().to_rfc3339();
        let mut inserted = 0usize;
        for entry in entries {
            if entry.title.trim().is_empty() {
                continue;
            }
            let id = format!("fitm-{}", &Uuid::new_v4().simple().to_string()[..12]);
            let guid = if entry.guid.trim().is_empty() {
                entry.title.trim()
            } else {
                entry.guid.trim()
            };
            let n = self.conn.execute(
                "INSERT OR IGNORE INTO feed_items (
                    id, source_id, external_guid, title, url, authors, summary,
                    published_at, doi, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id,
                    source_id,
                    guid,
                    entry.title.trim(),
                    entry.url.trim(),
                    entry.authors.trim(),
                    entry.summary.trim(),
                    normalize_opt_ref(entry.published_at.as_deref()),
                    entry.doi.trim(),
                    now,
                ],
            )?;
            inserted += n;
        }
        self.conn.execute(
            "UPDATE feed_sources SET last_fetched_at = ?1, last_error = '', updated_at = ?1 WHERE id = ?2",
            params![now, source_id],
        )?;
        Ok(inserted)
    }

    pub fn record_feed_fetch_error(&self, source_id: &str, err_msg: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE feed_sources SET last_error = ?1, updated_at = ?2 WHERE id = ?3",
            params![err_msg.trim(), now, source_id],
        )?;
        Ok(())
    }

    pub fn list_feed_items(
        &self,
        only_unread: bool,
        only_starred: bool,
        only_recommended: bool,
    ) -> DbResult<Vec<FeedItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT
                fi.id, fi.source_id, fs.name, fs.category, fi.external_guid, fi.title,
                fi.url, fi.authors, fi.summary, fi.published_at, fi.doi,
                fi.is_recommended, fi.recommended_by_name, fi.recommend_note, fi.promoted_idea_id,
                COALESCE(us.is_read, 0), COALESCE(us.is_starred, 0), COALESCE(us.annotation, ''),
                fi.created_at
             FROM feed_items fi
             JOIN feed_sources fs ON fs.id = fi.source_id
             LEFT JOIN feed_user_states us ON us.user_id = ?1 AND us.item_id = fi.id
             ORDER BY COALESCE(fi.published_at, fi.created_at) DESC, fi.created_at DESC
             LIMIT 300",
        )?;

        let rows = stmt.query_map(params![self.user_id], |r| {
            Ok(FeedItem {
                id: r.get(0)?,
                source_id: r.get(1)?,
                source_name: r.get(2)?,
                source_category: r.get(3)?,
                external_guid: r.get(4)?,
                title: r.get(5)?,
                url: r.get(6)?,
                authors: r.get(7)?,
                summary: r.get(8)?,
                published_at: normalize_opt_str(r.get(9)?),
                doi: r.get(10)?,
                is_recommended: r.get::<_, i64>(11)? != 0,
                recommended_by_name: r.get(12)?,
                recommend_note: r.get(13)?,
                promoted_idea_id: normalize_opt_str(r.get(14)?),
                is_read: r.get::<_, i64>(15)? != 0,
                is_starred: r.get::<_, i64>(16)? != 0,
                annotation: r.get(17)?,
                created_at: r.get(18)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            let item = r?;
            if only_unread && item.is_read {
                continue;
            }
            if only_starred && !item.is_starred {
                continue;
            }
            if only_recommended && !item.is_recommended {
                continue;
            }
            out.push(item);
        }
        Ok(out)
    }

    pub fn set_feed_item_state(
        &self,
        item_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
        annotation: Option<&str>,
        recommend_note: Option<&str>,
    ) -> DbResult<FeedItem> {
        let cur = self
            .list_feed_items(false, false, false)?
            .into_iter()
            .find(|i| i.id == item_id)
            .ok_or_else(|| DbError::NotFound(format!("科研动态条目不存在: {item_id}")))?;
        let now = Utc::now().to_rfc3339();
        let next_read = is_read.unwrap_or(cur.is_read);
        let next_star = is_starred.unwrap_or(cur.is_starred);
        let next_ann = annotation.unwrap_or(&cur.annotation);

        let state_id = format!("fus-{}-{}", self.user_id, item_id);
        self.conn.execute(
            "INSERT INTO feed_user_states (id, user_id, item_id, is_read, is_starred, annotation, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(user_id, item_id) DO UPDATE SET
                is_read = excluded.is_read,
                is_starred = excluded.is_starred,
                annotation = excluded.annotation,
                updated_at = excluded.updated_at",
            params![
                state_id,
                self.user_id,
                item_id,
                if next_read { 1 } else { 0 },
                if next_star { 1 } else { 0 },
                next_ann.trim(),
                now,
            ],
        )?;

        if let Some(rec_note) = recommend_note {
            let scholar = self.scholar_profile()?;
            self.conn.execute(
                "UPDATE feed_items
                 SET is_recommended = 1, recommended_by_name = ?1, recommend_note = ?2
                 WHERE id = ?3",
                params![scholar.name, rec_note.trim(), item_id],
            )?;
        }

        self.list_feed_items(false, false, false)?
            .into_iter()
            .find(|i| i.id == item_id)
            .ok_or_else(|| DbError::NotFound(item_id.to_string()))
    }

    pub fn promote_feed_item_to_idea(
        &mut self,
        item_id: &str,
        visibility: Visibility,
    ) -> DbResult<Idea> {
        let item = self
            .list_feed_items(false, false, false)?
            .into_iter()
            .find(|i| i.id == item_id)
            .ok_or_else(|| DbError::NotFound(format!("科研动态条目不存在: {item_id}")))?;

        if let Some(existing_id) = &item.promoted_idea_id {
            if let Ok(existing) = self.get_idea_including_deleted(existing_id) {
                if existing.deleted_at.is_none() {
                    return Ok(existing);
                }
            }
        }

        let mut source_parts = vec![format!("《{}》", item.source_name)];
        if !item.authors.is_empty() {
            source_parts.push(item.authors.clone());
        }
        if !item.doi.is_empty() {
            source_parts.push(format!("DOI: {}", item.doi));
        } else if !item.url.is_empty() {
            source_parts.push(item.url.clone());
        }

        let idea = self.create_idea(&NewIdeaInput {
            title: format!("【动态启发】{}", item.title),
            problem_statement: if item.annotation.is_empty() {
                item.summary.clone()
            } else {
                format!("{}\n\n阅读批注：{}", item.summary, item.annotation)
            },
            feasibility_note: String::new(),
            intended_output: "期刊论文".to_string(),
            source_note: source_parts.join(" · "),
            maturity_stage: "灵光一现".to_string(),
            visibility,
            group_id: None,
            tags: vec![item.source_category.clone()],
        })?;

        self.conn.execute(
            "UPDATE feed_items SET promoted_idea_id = ?1 WHERE id = ?2",
            params![idea.id, item_id],
        )?;
        let _ = self.set_feed_item_state(item_id, Some(true), None, None, None)?;
        Ok(idea)
    }

    // ========================================================================
    // 4. 保留外围模块 3：Zotero 本地只读凭据与集合/条目快照关联
    // ========================================================================

    pub fn zotero_config(&self) -> DbResult<ZoteroConfig> {
        let row = self
            .conn
            .query_row(
                "SELECT user_library_id, group_library_id, group_library_name,
                        api_key_readonly, default_library_type, updated_at
                 FROM zotero_configs WHERE user_id = ?1",
                params![self.user_id],
                |r| {
                    Ok(ZoteroConfig {
                        user_library_id: r.get(0)?,
                        group_library_id: r.get(1)?,
                        group_library_name: r.get(2)?,
                        api_key_readonly: r.get(3)?,
                        default_library_type: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )
            .optional()?;

        Ok(row.unwrap_or_else(|| ZoteroConfig {
            user_library_id: String::new(),
            group_library_id: String::new(),
            group_library_name: "课题组共享文献库".to_string(),
            api_key_readonly: String::new(),
            default_library_type: "user".to_string(),
            updated_at: String::new(),
        }))
    }

    /// 保存 Zotero 凭据配置（纯本机绝对私有，绝不写入 `sync_outbox`）
    pub fn save_zotero_config(&self, cfg: &ZoteroConfig) -> DbResult<ZoteroConfig> {
        let now = Utc::now().to_rfc3339();
        let id = format!("zcfg-{}", self.user_id);
        let lib_type = if cfg.default_library_type == "group" {
            "group"
        } else {
            "user"
        };
        self.conn.execute(
            "INSERT INTO zotero_configs (
                id, user_id, user_library_id, group_library_id, group_library_name,
                api_key_readonly, default_library_type, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(user_id) DO UPDATE SET
                user_library_id = excluded.user_library_id,
                group_library_id = excluded.group_library_id,
                group_library_name = excluded.group_library_name,
                api_key_readonly = excluded.api_key_readonly,
                default_library_type = excluded.default_library_type,
                updated_at = excluded.updated_at",
            params![
                id,
                self.user_id,
                cfg.user_library_id.trim(),
                cfg.group_library_id.trim(),
                cfg.group_library_name.trim(),
                cfg.api_key_readonly.trim(),
                lib_type,
                now,
            ],
        )?;
        self.zotero_config()
    }

    pub fn list_zotero_links(
        &self,
        entity_type: Option<&str>,
        entity_id: Option<&str>,
    ) -> DbResult<Vec<ZoteroLink>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_type, entity_id, link_kind, library_type, library_id,
                    zotero_key, title, authors, year, publication_title, doi, note,
                    created_by, created_at
             FROM zotero_links
             WHERE (?1 IS NULL OR entity_type = ?1)
               AND (?2 IS NULL OR entity_id = ?2)
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![entity_type, entity_id], |r| {
            Ok(ZoteroLink {
                id: r.get(0)?,
                entity_type: r.get(1)?,
                entity_id: r.get(2)?,
                link_kind: r.get(3)?,
                library_type: r.get(4)?,
                library_id: r.get(5)?,
                zotero_key: r.get(6)?,
                title: r.get(7)?,
                authors: r.get(8)?,
                year: r.get(9)?,
                publication_title: r.get(10)?,
                doi: r.get(11)?,
                note: r.get(12)?,
                created_by: r.get(13)?,
                created_at: r.get(14)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn add_zotero_link(&self, input: &NewZoteroLinkInput) -> DbResult<ZoteroLink> {
        let key = input.zotero_key.trim();
        let title = input.title.trim();
        if key.is_empty() || title.is_empty() {
            return Err(DbError::Validation(
                "Zotero Key 与文献/集合题名不能为空".to_string(),
            ));
        }
        let cfg = self.zotero_config()?;
        let lib_type = if input.library_type == "group" {
            "group"
        } else {
            "user"
        };
        let lib_id = if !input.library_id.trim().is_empty() {
            input.library_id.trim().to_string()
        } else if lib_type == "group" {
            cfg.group_library_id
        } else {
            cfg.user_library_id
        };
        let kind = if input.link_kind == "collection" {
            "collection"
        } else {
            "item"
        };

        let id = format!("zlnk-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO zotero_links (
                id, entity_type, entity_id, link_kind, library_type, library_id,
                zotero_key, title, authors, year, publication_title, doi, note,
                created_by, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                id,
                input.entity_type.trim(),
                input.entity_id.trim(),
                kind,
                lib_type,
                lib_id,
                key,
                title,
                input.authors.trim(),
                input.year.trim(),
                input.publication_title.trim(),
                input.doi.trim(),
                input.note.trim(),
                self.user_id,
                now,
            ],
        )?;

        let (parent_vis, parent_gid) = Self::lookup_entity_visibility_and_group_conn(
            &self.conn,
            input.entity_type.trim(),
            input.entity_id.trim(),
        )?;
        if parent_vis.is_cloud_synced() {
            let hlc = self.next_hlc();
            Self::append_outbox_conn(
                &self.conn,
                parent_gid.as_deref(),
                parent_vis,
                "zotero_link",
                &id,
                SyncOp::Upsert,
                "{}",
                &hlc,
                &self.cloud_actor_id,
                &now,
            )?;
        }

        self.list_zotero_links(Some(input.entity_type.trim()), Some(input.entity_id.trim()))?
            .into_iter()
            .find(|l| l.id == id)
            .ok_or_else(|| DbError::NotFound(id))
    }

    pub fn delete_zotero_link(&self, link_id: &str) -> DbResult<()> {
        let existing = self
            .list_zotero_links(None, None)?
            .into_iter()
            .find(|l| l.id == link_id);
        self.conn.execute(
            "DELETE FROM zotero_links WHERE id = ?1",
            params![link_id],
        )?;
        if let Some(lk) = existing {
            let (parent_vis, parent_gid) = Self::lookup_entity_visibility_and_group_conn(
                &self.conn,
                &lk.entity_type,
                &lk.entity_id,
            )?;
            if parent_vis.is_cloud_synced() {
                let now = Utc::now().to_rfc3339();
                let hlc = self.next_hlc();
                Self::append_outbox_conn(
                    &self.conn,
                    parent_gid.as_deref(),
                    parent_vis,
                    "zotero_link",
                    link_id,
                    SyncOp::SoftDelete,
                    "{}",
                    &hlc,
                    &self.cloud_actor_id,
                    &now,
                )?;
            }
        }
        Ok(())
    }

    // ========================================================================
    // 5. 原生 MCP Server 令牌管理与高危操作二次审批闭环（PLAN.md §5.1）
    // ========================================================================

    pub fn create_mcp_token(
        &self,
        name: &str,
        scopes: &[String],
        expires_in_days: Option<i64>,
    ) -> DbResult<(McpTokenRecord, String)> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(DbError::Validation("MCP 令牌名称不能为空".to_string()));
        }
        let seed = Uuid::new_v4().to_string();
        let raw_hex = sha256_hex(seed.as_bytes());
        let raw_token = format!("wsk_{}", &raw_hex[..40]);
        let token_prefix = raw_token[..12].to_string();
        let token_hash = sha256_hex(raw_token.as_bytes());

        let id = format!("mtok-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let expires_at = expires_in_days
            .filter(|d| *d > 0)
            .map(|d| (now + Duration::days(d)).to_rfc3339());
        let effective_scopes = if scopes.is_empty() {
            vec!["read".to_string(), "write".to_string()]
        } else {
            scopes.to_vec()
        };

        self.conn.execute(
            "INSERT INTO mcp_tokens (id, user_id, name, token_prefix, token_hash, scopes, expires_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                self.user_id,
                clean_name,
                token_prefix,
                token_hash,
                serde_json::to_string(&effective_scopes)?,
                expires_at,
                now_str,
            ],
        )?;

        let rec = McpTokenRecord {
            id,
            name: clean_name.to_string(),
            token_prefix,
            scopes: effective_scopes,
            expires_at,
            last_used_at: None,
            revoked_at: None,
            created_at: now_str,
        };
        Ok((rec, raw_token))
    }

    pub fn list_mcp_tokens(&self) -> DbResult<Vec<McpTokenRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, token_prefix, scopes, expires_at, last_used_at, revoked_at, created_at
             FROM mcp_tokens WHERE user_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![self.user_id], |r| {
            let sc_str: String = r.get(3)?;
            Ok(McpTokenRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                token_prefix: r.get(2)?,
                scopes: serde_json::from_str(&sc_str).unwrap_or_default(),
                expires_at: normalize_opt_str(r.get(4)?),
                last_used_at: normalize_opt_str(r.get(5)?),
                revoked_at: normalize_opt_str(r.get(6)?),
                created_at: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn verify_mcp_bearer_token(&self, raw_token: &str) -> DbResult<McpTokenRecord> {
        let token_hash = sha256_hex(raw_token.trim().as_bytes());
        let rec: Option<McpTokenRecord> = self
            .conn
            .query_row(
                "SELECT id, name, token_prefix, scopes, expires_at, last_used_at, revoked_at, created_at
                 FROM mcp_tokens WHERE token_hash = ?1",
                params![token_hash],
                |r| {
                    let sc_str: String = r.get(3)?;
                    Ok(McpTokenRecord {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        token_prefix: r.get(2)?,
                        scopes: serde_json::from_str(&sc_str).unwrap_or_default(),
                        expires_at: normalize_opt_str(r.get(4)?),
                        last_used_at: normalize_opt_str(r.get(5)?),
                        revoked_at: normalize_opt_str(r.get(6)?),
                        created_at: r.get(7)?,
                    })
                },
            )
            .optional()?;

        let Some(tok) = rec else {
            return Err(DbError::Validation("无效的 MCP 访问令牌".to_string()));
        };
        if tok.revoked_at.is_some() {
            return Err(DbError::Validation("该 MCP 令牌已被吊销".to_string()));
        }
        let now = Utc::now().to_rfc3339();
        if let Some(exp) = &tok.expires_at {
            if exp.as_str() < now.as_str() {
                return Err(DbError::Validation("该 MCP 令牌已过期".to_string()));
            }
        }
        self.conn.execute(
            "UPDATE mcp_tokens SET last_used_at = ?1 WHERE id = ?2",
            params![now, tok.id],
        )?;
        Ok(tok)
    }

    pub fn revoke_mcp_token(&self, token_id: &str) -> DbResult<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE mcp_tokens SET revoked_at = ?1 WHERE id = ?2 AND user_id = ?3",
            params![now, token_id, self.user_id],
        )?;
        Ok(())
    }

    /// 拦截高风险 MCP 操作并写入本地 `mcp_pending_actions`，等待学者在桌面客户端一键批准
    pub fn propose_mcp_high_risk_action(
        &self,
        token_name: &str,
        tool_name: &str,
        risk_reason: &str,
        preview_summary: &str,
        payload: &Value,
    ) -> DbResult<McpPendingAction> {
        let id = format!("mpnd-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        let code_hash = sha256_hex(id.as_bytes());
        let confirmation_code = code_hash[..6].to_ascii_uppercase();
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let expires_at = (now + Duration::hours(24)).to_rfc3339();
        let payload_json = serde_json::to_string(payload)?;

        self.conn.execute(
            "INSERT INTO mcp_pending_actions (
                id, user_id, token_name, tool_name, risk_reason, preview_summary,
                payload_json, confirmation_code, status, execution_result, expires_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', '', ?9, ?10)",
            params![
                id,
                self.user_id,
                if token_name.trim().is_empty() {
                    "Local MCP Agent"
                } else {
                    token_name.trim()
                },
                tool_name,
                risk_reason,
                preview_summary,
                payload_json,
                confirmation_code,
                expires_at,
                now_str,
            ],
        )?;

        let aud_id = format!("aud-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor_id, actor_name, channel, mcp_token_name, entity_type, entity_id,
                action, summary, diff_json, created_at
             ) VALUES (?1, ?2, 'MCP Agent', 'mcp', ?3, 'mcp_pending_action', ?4, 'propose_high_risk', ?5, ?6, ?7)",
            params![
                aud_id,
                self.user_id,
                token_name.trim(),
                id,
                format!("拦截高危 MCP 操作 [{confirmation_code}]：{preview_summary}"),
                payload_json,
                now_str,
            ],
        )?;

        self.get_mcp_pending_action(&id)
    }

    pub fn count_pending_mcp_actions(&self) -> DbResult<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM mcp_pending_actions WHERE status = 'pending'",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    pub fn list_mcp_pending_actions(&self, only_pending: bool) -> DbResult<Vec<McpPendingAction>> {
        let sql = if only_pending {
            "SELECT id, token_name, tool_name, risk_reason, preview_summary, payload_json,
                    confirmation_code, status, execution_result, resolved_at, expires_at, created_at
             FROM mcp_pending_actions
             WHERE status = 'pending'
             ORDER BY created_at DESC"
        } else {
            "SELECT id, token_name, tool_name, risk_reason, preview_summary, payload_json,
                    confirmation_code, status, execution_result, resolved_at, expires_at, created_at
             FROM mcp_pending_actions
             ORDER BY CASE status WHEN 'pending' THEN 0 ELSE 1 END, created_at DESC
             LIMIT 50"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::map_mcp_pending_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_mcp_pending_action(&self, id: &str) -> DbResult<McpPendingAction> {
        self.conn
            .query_row(
                "SELECT id, token_name, tool_name, risk_reason, preview_summary, payload_json,
                        confirmation_code, status, execution_result, resolved_at, expires_at, created_at
                 FROM mcp_pending_actions WHERE id = ?1",
                params![id],
                Self::map_mcp_pending_row,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("待审批 MCP 单据不存在: {id}")))
    }

    fn map_mcp_pending_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<McpPendingAction> {
        Ok(McpPendingAction {
            id: row.get(0)?,
            token_name: row.get(1)?,
            tool_name: row.get(2)?,
            risk_reason: row.get(3)?,
            preview_summary: row.get(4)?,
            payload_json: row.get(5)?,
            confirmation_code: row.get(6)?,
            status: row.get(7)?,
            execution_result: row.get(8)?,
            resolved_at: normalize_opt_str(row.get(9)?),
            expires_at: row.get(10)?,
            created_at: row.get(11)?,
        })
    }

    /// 用户在桌面客户端点击「批准执行」：原子落地被挂起的高风险操作并自动进入 `sync_outbox`
    pub fn approve_mcp_pending_action(&mut self, action_id: &str) -> DbResult<McpPendingAction> {
        let act = self.get_mcp_pending_action(action_id)?;
        if act.status != "pending" {
            return Err(DbError::Validation(format!(
                "该审批单当前状态为 {}，不可重复执行",
                act.status
            )));
        }
        let payload: Value = serde_json::from_str(&act.payload_json).unwrap_or(Value::Null);
        let op_kind = payload
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or(act.risk_reason.as_str());

        let result_summary = match op_kind {
            "soft_delete" => {
                let et = payload
                    .get("entity_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let eid = payload
                    .get("entity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match et {
                    "project" => self.soft_delete_project(eid)?,
                    "writing" => self.soft_delete_writing(eid)?,
                    "achievement" => self.soft_delete_achievement(eid)?,
                    "meeting" => self.soft_delete_meeting(eid)?,
                    "todo" => self.soft_delete_todo(eid)?,
                    "idea" => self.soft_delete_idea(eid)?,
                    "research_log" => self.soft_delete_research_log(eid)?,
                    other => {
                        return Err(DbError::Validation(format!(
                            "不支持软删除的实体类型: {other}"
                        )));
                    }
                }
                format!("已执行软删除 {et} ({eid}) 并移入回收站")
            }

            "purge_trash" => {
                let et = payload
                    .get("entity_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let eid = payload
                    .get("entity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                self.purge_trash_item(et, eid)?;
                format!("已从本地 SQLite 彻底清除 {et} ({eid})")
            }

            "update_project" => {
                let eid = payload
                    .get("entity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let input: NewProjectInput = serde_json::from_value(
                    payload.get("input").cloned().unwrap_or(Value::Null),
                )?;
                let updated = self.update_project(eid, &input)?;
                format!(
                    "已批准更新课题《{}》（可见性：{}）",
                    updated.title,
                    updated.visibility.short_badge_zh()
                )
            }

            "update_writing" => {
                let eid = payload
                    .get("entity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let input: NewWritingInput = serde_json::from_value(
                    payload.get("input").cloned().unwrap_or(Value::Null),
                )?;
                let updated = self.update_writing(eid, &input)?;
                format!(
                    "已批准更新稿件《{}》（可见性：{}）",
                    updated.title,
                    updated.visibility.short_badge_zh()
                )
            }

            "update_meeting" => {
                let eid = payload
                    .get("entity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let input: NewMeetingInput = serde_json::from_value(
                    payload.get("input").cloned().unwrap_or(Value::Null),
                )?;
                let updated = self.update_meeting(eid, &input)?;
                format!(
                    "已批准更新会议《{}》（可见性：{}）",
                    updated.title,
                    updated.visibility.short_badge_zh()
                )
            }

            "batch_score_items" => {
                let items = payload
                    .get("items")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let count = self.apply_batch_score_items(&items)?;
                format!("已批准批量更新 {count} 项科研总账条目的分值与编号")
            }

            _ => format!("已人工确认高风险单据 {}", act.confirmation_code),
        };

        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE mcp_pending_actions
             SET status = 'approved', execution_result = ?1, resolved_by = ?2, resolved_at = ?3
             WHERE id = ?4",
            params![result_summary, self.user_id, now, action_id],
        )?;

        let aud_id = format!("aud-{}", Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext)));
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor_id, actor_name, channel, entity_type, entity_id,
                action, summary, diff_json, created_at
             ) VALUES (?1, ?2, '本地学者审批', 'desktop', 'mcp_pending_action', ?3, 'approve_high_risk', ?4, '{}', ?5)",
            params![aud_id, self.user_id, action_id, result_summary, now],
        )?;

        self.get_mcp_pending_action(action_id)
    }

    pub fn reject_mcp_pending_action(&self, action_id: &str) -> DbResult<McpPendingAction> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE mcp_pending_actions
             SET status = 'rejected', execution_result = '已被用户在桌面端拒绝执行', resolved_by = ?1, resolved_at = ?2
             WHERE id = ?3 AND status = 'pending'",
            params![self.user_id, now, action_id],
        )?;
        self.get_mcp_pending_action(action_id)
    }

    /// 批量更新科研总账条目（课题/稿件/成果）分值、认定状态、短编号与研究主线
    pub fn apply_batch_score_items(&self, items: &[Value]) -> DbResult<usize> {
        let now = Utc::now().to_rfc3339();
        let mut updated = 0usize;
        for item in items {
            let et = item
                .get("entityType")
                .or_else(|| item.get("entity_type"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let eid = item
                .get("id")
                .or_else(|| item.get("entityId"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let table = match et {
                "project" => "projects",
                "writing" => "writings",
                "achievement" => "achievements",
                _ => continue,
            };
            if let Some(pts) = item
                .get("assessmentPoints")
                .or_else(|| item.get("assessment_points"))
                .and_then(|v| v.as_f64())
            {
                self.conn.execute(
                    &format!("UPDATE {table} SET assessment_points = ?1, updated_at = ?2 WHERE id = ?3"),
                    params![pts, now, eid],
                )?;
            }
            if let Some(conf) = item
                .get("pointsConfirmed")
                .or_else(|| item.get("points_confirmed"))
                .and_then(|v| v.as_bool())
            {
                self.conn.execute(
                    &format!("UPDATE {table} SET points_confirmed = ?1, updated_at = ?2 WHERE id = ?3"),
                    params![if conf { 1 } else { 0 }, now, eid],
                )?;
            }
            if let Some(sc) = item
                .get("shortCode")
                .or_else(|| item.get("short_code"))
                .and_then(|v| v.as_str())
            {
                self.conn.execute(
                    &format!("UPDATE {table} SET short_code = ?1, updated_at = ?2 WHERE id = ?3"),
                    params![sc.trim().to_uppercase(), now, eid],
                )?;
            }
            if let Some(rl) = item
                .get("researchLine")
                .or_else(|| item.get("research_line"))
                .and_then(|v| v.as_str())
            {
                self.conn.execute(
                    &format!("UPDATE {table} SET research_line = ?1, updated_at = ?2 WHERE id = ?3"),
                    params![rl.trim(), now, eid],
                )?;
            }
            self.refresh_shared_parent_outbox(et, eid, SyncOp::Upsert)?;
            updated += 1;
        }
        Ok(updated)
    }

    // ========================================================================
    // 6. 本地定时到期提醒扫描器（覆盖双轨待办、退修红线、会议节点与自定义时间轴提醒）
    // ========================================================================

    pub fn scan_due_deadline_alerts(
        &self,
        today_ymd: &str,
        mark_dispatched: bool,
    ) -> DbResult<Vec<LocalDeadlineAlert>> {
        let Ok(today) = NaiveDate::parse_from_str(today_ymd, "%Y-%m-%d") else {
            return Ok(Vec::new());
        };
        let mut candidates: Vec<LocalDeadlineAlert> = Vec::new();

        // 1. 开放待办（未来 3 天内或已逾期）
        for td in self.list_todos(false)? {
            if let Some(due_str) = &td.due_date {
                if let Ok(due) = NaiveDate::parse_from_str(&due_str[..due_str.len().min(10)], "%Y-%m-%d") {
                    let days = (due - today).num_days();
                    if days <= 3 {
                        candidates.push(LocalDeadlineAlert {
                            key: format!("todo:{}:{}", td.id, due_str),
                            title: td.title,
                            module_zh: "待办事项".to_string(),
                            due_date: due_str.clone(),
                            days_left: days,
                            is_official: td.deadline_type == DeadlineType::Official,
                        });
                    }
                }
            }
        }

        // 2. 写作稿件官方退修/截稿红线（未来 7 天内）与自定义时间轴提醒
        for w in self.list_writings()? {
            if let Some(od) = &w.official_deadline {
                if let Ok(due) = NaiveDate::parse_from_str(&od[..od.len().min(10)], "%Y-%m-%d") {
                    let days = (due - today).num_days();
                    if (-3..=7).contains(&days) {
                        candidates.push(LocalDeadlineAlert {
                            key: format!("writing-off:{}:{}", w.id, od),
                            title: format!("《{}》官方截稿/退修截止", w.title),
                            module_zh: "写作管线".to_string(),
                            due_date: od.clone(),
                            days_left: days,
                            is_official: true,
                        });
                    }
                }
            }
            collect_event_reminders(&w.events, today, "写作节点", &w.title, &w.id, &mut candidates);
        }

        // 3. 课题项目与会议提醒
        for p in self.list_projects()? {
            collect_event_reminders(&p.events, today, "课题节点", &p.title, &p.id, &mut candidates);
        }
        for m in self.list_meetings()? {
            let day_part = &m.start_time[..m.start_time.len().min(10)];
            if let Ok(md) = NaiveDate::parse_from_str(day_part, "%Y-%m-%d") {
                let days = (md - today).num_days();
                if (0..=1).contains(&days) && m.status != "已完成" && m.status != "已取消" {
                    candidates.push(LocalDeadlineAlert {
                        key: format!("meeting:{}:{}", m.id, day_part),
                        title: m.title.clone(),
                        module_zh: "近期会议".to_string(),
                        due_date: day_part.to_string(),
                        days_left: days,
                        is_official: true,
                    });
                }
            }
            collect_event_reminders(&m.events, today, "会议节点", &m.title, &m.id, &mut candidates);
        }

        let now = Utc::now().to_rfc3339();
        let mut fresh = Vec::new();
        for alert in candidates {
            if mark_dispatched {
                let already: bool = self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM local_reminder_dispatches WHERE alert_key = ?1 AND notified_ymd = ?2)",
                    params![alert.key, today_ymd],
                    |r| r.get(0),
                )?;
                if already {
                    continue;
                }
                self.conn.execute(
                    "INSERT INTO local_reminder_dispatches (alert_key, notified_ymd, created_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(alert_key) DO UPDATE SET notified_ymd = excluded.notified_ymd",
                    params![alert.key, today_ymd, now],
                )?;
            }
            fresh.push(alert);
        }
        fresh.sort_by_key(|a| a.days_left);
        Ok(fresh)
    }
}

fn collect_event_reminders(
    events: &[LedgerTimelineEvent],
    today: NaiveDate,
    module_zh: &str,
    parent_title: &str,
    parent_id: &str,
    out: &mut Vec<LocalDeadlineAlert>,
) {
    for ev in events {
        let Some(rem) = &ev.reminder else {
            continue;
        };
        if !rem.enabled {
            continue;
        }
        let d_part = &ev.d[..ev.d.len().min(10)];
        if let Ok(ev_date) = NaiveDate::parse_from_str(d_part, "%Y-%m-%d") {
            let days = (ev_date - today).num_days();
            let advance = rem.lead_days.iter().copied().max().unwrap_or(1).max(0) as i64;
            if days >= 0 && days <= advance {
                out.push(LocalDeadlineAlert {
                    key: format!("tev:{}:{}:{}", parent_id, ev.k, d_part),
                    title: format!("《{parent_title}》{}：{}", ev.k, ev.t),
                    module_zh: module_zh.to_string(),
                    due_date: d_part.to_string(),
                    days_left: days,
                    is_official: ev.k == "截稿" || ev.k == "考核",
                });
            }
        }
    }
}

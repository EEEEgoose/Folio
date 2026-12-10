use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use folio_core::{
    filter_journals, AssessmentHardCondition, AssessmentScoringRule, BundleAssessmentProfile,
    CustomJournalInput, DeadlineType, JournalFilter, MeetingActionItem, NewAchievementInput,
    NewIdeaInput, NewMeetingInput, NewProjectInput, NewResearchLogInput, NewSubmissionRoundInput,
    NewTodoInput, NewWritingInput, NewZoteroLinkInput, QuickCaptureMode, ResearchLineDef,
    TodoPriority, Visibility, WritingType,
};
use folio_db::FolioDb;
use folio_sync_client::FolioSyncClient;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::{json, Value};

use crate::notify::send_desktop_notification;

fn schema_obj(val: Value) -> Arc<JsonObject> {
    match val {
        Value::Object(m) => Arc::new(m),
        _ => Arc::new(JsonObject::default()),
    }
}

fn def_tool(name: &'static str, desc: &'static str, read_only: bool, props: Value, req: &[&str]) -> Tool {
    let schema = json!({
        "type": "object",
        "properties": props,
        "required": req,
    });
    Tool::new(name, desc, schema_obj(schema)).with_annotations(
        ToolAnnotations::new()
            .read_only(read_only)
            .destructive(!read_only),
    )
}

/// 完整注册 43 项科研与课题组治理 MCP 工具（100% 对齐原版 Folio MCP 规范）
pub fn all_folio_mcp_tools() -> Vec<Tool> {
    vec![
        def_tool(
            "get_today_briefing",
            "获取当前学者的今日工作台简报（含数据驾驶舱指标、未来14天临近截止、今日焦点待办、待确认MCP高危审批单）",
            true,
            json!({ "today": { "type": "string", "description": "可选 YYYY-MM-DD" } }),
            &[],
        ),
        def_tool(
            "global_search",
            "全局毫秒级检索本地 SQLite 中的课题项目、写作稿件、879本期刊目录、成果、灵感、日志与待办",
            true,
            json!({
                "query": { "type": "string", "description": "检索关键词" },
                "limit": { "type": "integer", "description": "最大返回条数，默认 20" }
            }),
            &["query"],
        ),
        def_tool(
            "quick_capture",
            "快速录入科研日志、选题灵感或待办事项，支持 #标签、@关联、!YYYY-MM-DD 与 !硬 速记语法",
            false,
            json!({
                "mode": { "type": "string", "enum": ["todo", "idea", "log"], "description": "录入模式" },
                "rawText": { "type": "string", "description": "速记原文" }
            }),
            &["rawText"],
        ),
        def_tool(
            "create_todo",
            "创建双轨截止待办事项（official 官方硬截止红标 / internal 内部计划蓝标）及今日焦点置顶",
            false,
            json!({
                "title": { "type": "string" },
                "description": { "type": "string" },
                "dueDate": { "type": "string", "description": "YYYY-MM-DD" },
                "deadlineType": { "type": "string", "enum": ["official", "internal"] },
                "priority": { "type": "string", "enum": ["high", "medium", "low"] },
                "isTodayFocus": { "type": "boolean" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "complete_todo",
            "将指定待办事项标记为已完成，可选择自动追加当日科研推进日志",
            false,
            json!({
                "todoId": { "type": "string" },
                "withLog": { "type": "boolean", "description": "是否同时生成当日科研日志，默认 true" }
            }),
            &["todoId"],
        ),
        def_tool(
            "list_projects",
            "列出当前纵向/横向课题项目及结项进度概览",
            true,
            json!({ "status": { "type": "string" }, "level": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "get_project_detail",
            "获取指定课题详情、子任务、结项硬指标对账结果、经费概览与挂载的 Zotero 文献",
            true,
            json!({ "projectId": { "type": "string" } }),
            &["projectId"],
        ),
        def_tool(
            "check_project_milestones",
            "自动核验指定课题的已发表成果与在审稿件是否达到结项硬指标要求，输出缺口分析",
            true,
            json!({ "projectId": { "type": "string" } }),
            &["projectId"],
        ),
        def_tool(
            "create_or_update_project",
            "新建或更新课题项目。注：对既有项目变更可见域（如私密改共享或共享改私密）将自动触发高风险审批拦截",
            false,
            json!({
                "projectId": { "type": "string", "description": "传入则为更新，留空为新建" },
                "shortCode": { "type": "string" },
                "title": { "type": "string" },
                "approvalNumber": { "type": "string" },
                "category": { "type": "string" },
                "level": { "type": "string" },
                "status": { "type": "string" },
                "officialEndDate": { "type": "string" },
                "researchLine": { "type": "string" },
                "assessmentPoints": { "type": "integer" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "list_achievements",
            "列出成果认定库记录（支持按年份、校定等级、研究主线筛选）",
            true,
            json!({ "year": { "type": "integer" }, "tier": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "create_achievement",
            "登记已发表论文、专著、资政采纳批示等至成果认定库（自动匹配校定 2025 期刊校定等级）",
            false,
            json!({
                "title": { "type": "string" },
                "achievementType": { "type": "string" },
                "authorsText": { "type": "string" },
                "venueName": { "type": "string" },
                "publishedDate": { "type": "string" },
                "assessmentPoints": { "type": "integer" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "list_writings",
            "列出全部六类 GB/T 7714 写作任务（期刊论文/报纸理论版/学术专著/资政报告/学位论文/会议论文）及字数与状态",
            true,
            json!({ "writingType": { "type": "string" }, "status": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "get_writing_detail",
            "获取指定写作稿件详情、多轮投稿与退修记录、专著章节、话题想法流与 Zotero 关联",
            true,
            json!({ "writingId": { "type": "string" } }),
            &["writingId"],
        ),
        def_tool(
            "create_or_update_writing",
            "新建或更新写作稿件（字数、状态、下一步行动、截止日）。对既有稿件变更可见域将自动触发高风险审批拦截",
            false,
            json!({
                "writingId": { "type": "string" },
                "shortCode": { "type": "string" },
                "title": { "type": "string" },
                "writingType": { "type": "string" },
                "status": { "type": "string" },
                "currentWords": { "type": "integer" },
                "targetWords": { "type": "integer" },
                "nextAction": { "type": "string" },
                "officialDeadline": { "type": "string" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "log_submission_round",
            "为写作稿件登记新一轮投稿/外审/退修记录（自动匹配 678 本校定目录及外文核心期刊校定级别并同步稿件状态）",
            false,
            json!({
                "writingId": { "type": "string" },
                "journalName": { "type": "string" },
                "submittedAt": { "type": "string" },
                "reviewStage": { "type": "string" },
                "result": { "type": "string" },
                "revisionDeadline": { "type": "string" },
                "reviewerComments": { "type": "string" }
            }),
            &["writingId", "journalName"],
        ),
        def_tool(
            "search_journal_directory",
            "检索内置 879 本中英文核心期刊目录（校定2025版678本 + CSSCI/北大核心补充 + 外文SSCI/A&HCI），支持刊名/ISSN/级别/索引筛选",
            true,
            json!({
                "query": { "type": "string" },
                "tier": { "type": "string" },
                "index": { "type": "string", "description": "如 校定目录 / CSSCI来源 / 北大核心 / SSCI" },
                "language": { "type": "string", "enum": ["all", "zh", "en"] },
                "limit": { "type": "integer" }
            }),
            &[],
        ),
        def_tool(
            "upsert_journal",
            "新增或按 ISSN/刊名合并更新一条自定义期刊目录记录",
            false,
            json!({
                "name": { "type": "string" },
                "nameZh": { "type": "string" },
                "issn": { "type": "string" },
                "language": { "type": "string" },
                "tier": { "type": "string" },
                "categoryName": { "type": "string" },
                "officialUrl": { "type": "string" }
            }),
            &["name"],
        ),
        def_tool(
            "list_ideas",
            "列出选题灵感池记录",
            true,
            json!({ "stage": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "create_idea",
            "新增一条选题灵感卡片至个人或课题组灵感池",
            false,
            json!({
                "title": { "type": "string" },
                "problemStatement": { "type": "string" },
                "intendedOutput": { "type": "string" },
                "maturityStage": { "type": "string" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "append_research_log",
            "追加一条日常科研过程推进日志，可统计当日新增字数并关联具体课题或稿件",
            false,
            json!({
                "logDate": { "type": "string", "description": "YYYY-MM-DD" },
                "content": { "type": "string" },
                "wordCountDelta": { "type": "integer" },
                "linkedEntityTitle": { "type": "string" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["content"],
        ),
        def_tool(
            "list_meetings",
            "列出课题组例会、讲座沙龙、外部学术会议与课题论证会",
            true,
            json!({ "meetingType": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "pin_or_archive_item",
            "切换指定课题、写作稿件、期刊或会议的个人置顶（PIN）状态",
            false,
            json!({
                "entityType": { "type": "string", "enum": ["project", "writing", "journal", "meeting", "idea"] },
                "entityId": { "type": "string" }
            }),
            &["entityType", "entityId"],
        ),
        def_tool(
            "get_meeting_detail",
            "获取会议详情、议程、会前备注、会议纪要、会后行动项与挂载的 Zotero 文献",
            true,
            json!({ "meetingId": { "type": "string" } }),
            &["meetingId"],
        ),
        def_tool(
            "create_or_update_meeting",
            "新建或更新会议记录。对既有会议变更可见域将自动触发高风险审批拦截",
            false,
            json!({
                "meetingId": { "type": "string" },
                "title": { "type": "string" },
                "meetingType": { "type": "string" },
                "status": { "type": "string" },
                "startTime": { "type": "string", "description": "YYYY-MM-DDTHH:MM" },
                "location": { "type": "string" },
                "notes": { "type": "string" },
                "minutes": { "type": "string" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["title"],
        ),
        def_tool(
            "create_meeting_minutes",
            "写入或更新指定会议的会后纪要，并可同时写入会后行动项列表",
            false,
            json!({
                "meetingId": { "type": "string" },
                "minutes": { "type": "string" },
                "actionItems": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string" },
                            "assigneeName": { "type": "string" },
                            "dueDate": { "type": "string" }
                        },
                        "required": ["title"]
                    }
                }
            }),
            &["meetingId", "minutes"],
        ),
        def_tool(
            "extract_meeting_todos",
            "一键将指定会议中的未转化行动项批量转化为双轨截止待办事项（幂等防重）",
            false,
            json!({ "meetingId": { "type": "string" } }),
            &["meetingId"],
        ),
        def_tool(
            "get_semester_schedule",
            "查询指定日期（默认今天）所属学年学期教学周次、节假日调休状态及当日授课节次",
            true,
            json!({ "date": { "type": "string", "description": "YYYY-MM-DD" } }),
            &[],
        ),
        def_tool(
            "list_courses",
            "列出当前学期或全部课程主档、单双周排课信息与按周教学大纲数量",
            true,
            json!({ "semesterId": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "get_student_profile",
            "查看指定硕博研究生的培养档案（或传入空 studentId 列出全部在读学生）、8步里程碑进度与指导记录时间轴",
            true,
            json!({ "studentId": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "append_supervision_note",
            "为指定研究生追加一条指导谈话记录（学生进展、导师反馈、下次提交节点）",
            false,
            json!({
                "studentId": { "type": "string" },
                "recordDate": { "type": "string" },
                "recordKind": { "type": "string" },
                "studentProgress": { "type": "string" },
                "advisorFeedback": { "type": "string" },
                "nextSubmissionDate": { "type": "string" }
            }),
            &["studentId"],
        ),
        def_tool(
            "list_zotero_links",
            "查询课题、写作、会议或课程已绑定的 Zotero 文献集合/条目快照及 zotero:// 桌面唤起深链接",
            true,
            json!({
                "entityType": { "type": "string" },
                "entityId": { "type": "string" }
            }),
            &[],
        ),
        def_tool(
            "link_zotero_item",
            "将 Zotero 文献条目快照或集合绑定到工作台中的课题、写作、会议或课程（便于与 zotero-mcp 联动）",
            false,
            json!({
                "entityType": { "type": "string" },
                "entityId": { "type": "string" },
                "linkKind": { "type": "string", "enum": ["item", "collection"] },
                "libraryType": { "type": "string", "enum": ["user", "group"] },
                "libraryId": { "type": "string" },
                "zoteroKey": { "type": "string" },
                "title": { "type": "string" },
                "authors": { "type": "string" },
                "year": { "type": "string" },
                "publicationTitle": { "type": "string" },
                "doi": { "type": "string" },
                "note": { "type": "string" }
            }),
            &["entityType", "entityId", "zoteroKey", "title"],
        ),
        def_tool(
            "get_assessment_profile",
            "读取本机私密的职称/聘期考核标准方案（合格/优秀线、截止日、计分规则、硬性条件）与研究主线列表",
            true,
            json!({}),
            &[],
        ),
        def_tool(
            "configure_assessment_profile",
            "创建或更新本机私密的职称/聘期考核标准方案及研究主线",
            false,
            json!({
                "name": { "type": "string" },
                "metricUnit": { "type": "string" },
                "passThreshold": { "type": "number" },
                "goodThreshold": { "type": "number" },
                "deadlineDate": { "type": "string" },
                "deadlineLabel": { "type": "string" },
                "ruleSummary": { "type": "string" }
            }),
            &["name"],
        ),
        def_tool(
            "get_research_ledger",
            "获取科研成果总账全貌（三段考核分值进度、WIP在写稿件、等结果队列、项目进度时间卡与去重总账清单）",
            true,
            json!({ "today": { "type": "string" } }),
            &[],
        ),
        def_tool(
            "batch_score_items",
            "批量为科研总账中的项目、稿件或成果赋分、设置认定状态、短编号或研究主线（单次超过3条自动转入高危审批单）",
            false,
            json!({
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "entityType": { "type": "string", "enum": ["project", "writing", "achievement"] },
                            "id": { "type": "string" },
                            "assessmentPoints": { "type": "number" },
                            "pointsConfirmed": { "type": "boolean" },
                            "shortCode": { "type": "string" },
                            "researchLine": { "type": "string" }
                        },
                        "required": ["entityType", "id"]
                    }
                }
            }),
            &["items"],
        ),
        def_tool(
            "list_import_packages",
            "探查本地仓库 data/imports/*.json 可用的科研成果总账导入数据包",
            true,
            json!({}),
            &[],
        ),
        def_tool(
            "import_research_ledger",
            "将指定路径或 JSON 字符串的科研成果总账资料包无损幂等导入本机 SQLite",
            false,
            json!({
                "filePath": { "type": "string" },
                "bundleJson": { "type": "string" },
                "overwriteExisting": { "type": "boolean" }
            }),
            &[],
        ),
        def_tool(
            "list_unread_feeds",
            "获取未读、星标或课题组荐读的 RSS / Crossref 科研动态",
            true,
            json!({
                "onlyUnread": { "type": "boolean" },
                "onlyStarred": { "type": "boolean" },
                "onlyRecommended": { "type": "boolean" }
            }),
            &[],
        ),
        def_tool(
            "star_or_annotate_feed",
            "对指定科研动态标记已读/加星标、撰写阅读批注，或推荐至课题组荐读池",
            false,
            json!({
                "itemId": { "type": "string" },
                "isRead": { "type": "boolean" },
                "isStarred": { "type": "boolean" },
                "annotation": { "type": "string" },
                "recommendNote": { "type": "string" }
            }),
            &["itemId"],
        ),
        def_tool(
            "promote_feed_to_idea",
            "将一条科研动态一键转化为「选题灵感」（自动保留期刊/作者/DOI出处并标为已读）",
            false,
            json!({
                "itemId": { "type": "string" },
                "visibility": { "type": "string", "enum": ["private", "lab_shared", "faculty_only", "restricted"] }
            }),
            &["itemId"],
        ),
        def_tool(
            "propose_high_risk_action",
            "提交高风险操作审批单（如软删除课题/稿件/会议或彻底清除回收站条目），生成 6 位确认码并在桌面端弹窗通知学者一键批准",
            false,
            json!({
                "actionKind": { "type": "string", "enum": ["soft_delete", "purge_trash"] },
                "entityType": { "type": "string", "enum": ["project", "writing", "achievement", "meeting", "todo", "idea", "research_log"] },
                "entityId": { "type": "string" },
                "reason": { "type": "string" }
            }),
            &["actionKind", "entityType", "entityId"],
        ),
        def_tool(
            "list_pending_approvals",
            "查看当前待人工批准（或历史已处理）的 MCP 高风险操作审批单列表",
            true,
            json!({ "onlyPending": { "type": "boolean" } }),
            &[],
        ),
    ]
}

fn str_arg(args: &JsonObject, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn bool_arg(args: &JsonObject, key: &str, default: bool) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn i64_arg(args: &JsonObject, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| v.as_i64())
}

fn vis_arg(args: &JsonObject, key: &str, default: Visibility) -> Visibility {
    str_arg(args, key)
        .and_then(|s| s.parse::<Visibility>().ok())
        .unwrap_or(default)
}

/// 执行单次 MCP 工具调用；若写操作产生了新的课题组共享变更帧且已连接云端课题组，自动同步至 Cloudflare Worker
pub async fn dispatch_mcp_tool_call(
    data_dir: Option<PathBuf>,
    actor_token_name: &str,
    tool_name: &str,
    args: JsonObject,
) -> Result<Value, String> {
    let dir_for_sync = data_dir.clone();
    let (result_val, should_trigger_cloud_sync) =
        execute_sync_db_tool(data_dir, actor_token_name, tool_name, &args)?;

    if should_trigger_cloud_sync {
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                if let Ok((db, paths)) = FolioDb::open_with_paths(dir_for_sync) {
                    let db_cell = RefCell::new(db);
                    let client = FolioSyncClient::default();
                    rt.block_on(async move {
                        let _ = client.sync_all_connected_groups(&db_cell, &paths).await;
                    });
                }
            }
        })
        .await;
    }

    Ok(result_val)
}

fn execute_sync_db_tool(
    data_dir: Option<PathBuf>,
    token_name: &str,
    tool_name: &str,
    args: &JsonObject,
) -> Result<(Value, bool), String> {
    let (mut db, paths) = FolioDb::open_with_paths(data_dir).map_err(|e| e.to_string())?;
    let outbox_before = db.count_sync_outbox().unwrap_or(0);
    let today = str_arg(args, "today")
        .or_else(|| str_arg(args, "date"))
        .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());

    let out = match tool_name {
        "get_today_briefing" => {
            let snap = db.workbench_snapshot(&today).map_err(|e| e.to_string())?;
            let pending_mcp = db.list_mcp_pending_actions(true).unwrap_or_default();
            let scholar = db.scholar_profile().map_err(|e| e.to_string())?;
            json!({
                "scholar": scholar,
                "today": snap.today,
                "official14dCount": snap.official_14d_count,
                "internal14dCount": snap.internal_14d_count,
                "within3dCount": snap.within_3d_count,
                "overdueCount": snap.overdue_count,
                "openTodoCount": snap.open_todo_count,
                "activeIdeaCount": snap.active_idea_count,
                "projectCount": snap.project_count,
                "activeProjectCount": snap.active_project_count,
                "writingCount": snap.writing_count,
                "achievementCount": snap.achievement_count,
                "scoreSummary": snap.score_summary,
                "focusTodos": snap.focus_todos,
                "pendingMcpApprovals": pending_mcp,
                "dataPath": paths.db_path.display().to_string(),
            })
        }

        "global_search" => {
            let q = str_arg(args, "query").unwrap_or_default();
            let limit = i64_arg(args, "limit").unwrap_or(20).clamp(1, 100) as usize;
            let hits = db.global_search(&q, limit).map_err(|e| e.to_string())?;
            json!({ "query": q, "count": hits.len(), "hits": hits })
        }

        "quick_capture" => {
            let raw = str_arg(args, "rawText").ok_or("缺少 rawText 参数")?;
            let mode = match str_arg(args, "mode").as_deref() {
                Some("idea") => QuickCaptureMode::Idea,
                Some("log") => QuickCaptureMode::ResearchLog,
                _ => QuickCaptureMode::Todo,
            };
            let outcome = db
                .quick_capture(
                    mode,
                    &raw,
                    DeadlineType::Internal,
                    TodoPriority::Medium,
                    false,
                    &today,
                )
                .map_err(|e| e.to_string())?;
            match outcome {
                folio_db::QuickCaptureOutcome::Todo(t) => json!({ "kind": "todo", "item": t }),
                folio_db::QuickCaptureOutcome::Idea(i) => json!({ "kind": "idea", "item": i }),
                folio_db::QuickCaptureOutcome::ResearchLog(l) => json!({ "kind": "log", "item": l }),
            }
        }

        "create_todo" => {
            let title = str_arg(args, "title").ok_or("缺少 title 参数")?;
            let dt = match str_arg(args, "deadlineType").as_deref() {
                Some("official") => DeadlineType::Official,
                _ => DeadlineType::Internal,
            };
            let prio = match str_arg(args, "priority").as_deref() {
                Some("high") => TodoPriority::High,
                Some("low") => TodoPriority::Low,
                _ => TodoPriority::Medium,
            };
            let todo = db
                .create_todo(&NewTodoInput {
                    title,
                    description: str_arg(args, "description").unwrap_or_default(),
                    due_date: str_arg(args, "dueDate"),
                    deadline_type: dt,
                    priority: prio,
                    is_today_focus: bool_arg(args, "isTodayFocus", false),
                    visibility: vis_arg(args, "visibility", Visibility::Private),
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            json!({ "todo": todo })
        }

        "complete_todo" => {
            let tid = str_arg(args, "todoId").ok_or("缺少 todoId 参数")?;
            let with_log = bool_arg(args, "withLog", true);
            if with_log {
                let (todo, log) = db
                    .complete_todo_with_log(&tid, &today)
                    .map_err(|e| e.to_string())?;
                json!({ "todo": todo, "researchLog": log })
            } else {
                let todo = db.toggle_todo_status(&tid).map_err(|e| e.to_string())?;
                json!({ "todo": todo })
            }
        }

        "list_projects" => {
            let st_f = str_arg(args, "status");
            let lv_f = str_arg(args, "level");
            let projects: Vec<_> = db
                .list_projects()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|p| st_f.as_ref().is_none_or(|s| &p.status == s))
                .filter(|p| lv_f.as_ref().is_none_or(|l| &p.level == l))
                .collect();
            json!({ "count": projects.len(), "projects": projects })
        }

        "get_project_detail" => {
            let pid = str_arg(args, "projectId").ok_or("缺少 projectId")?;
            let proj = db
                .get_project_including_deleted(&pid)
                .map_err(|e| e.to_string())?;
            let subtasks = db.list_project_subtasks(&pid).unwrap_or_default();
            let eval = db.evaluate_project_closing_db(&pid).ok();
            let zotero = db
                .list_zotero_links(Some("project"), Some(&pid))
                .unwrap_or_default();
            json!({
                "project": proj,
                "subtasks": subtasks,
                "closingEvaluation": eval,
                "zoteroLinks": zotero,
            })
        }

        "check_project_milestones" => {
            let pid = str_arg(args, "projectId").ok_or("缺少 projectId")?;
            let eval = db
                .evaluate_project_closing_db(&pid)
                .map_err(|e| e.to_string())?;
            json!({ "projectId": pid, "evaluation": eval })
        }

        "create_or_update_project" => {
            let title = str_arg(args, "title").ok_or("缺少 title")?;
            if let Some(pid) = str_arg(args, "projectId") {
                let prev = db
                    .get_project_including_deleted(&pid)
                    .map_err(|e| e.to_string())?;
                let next_vis = vis_arg(args, "visibility", prev.visibility);
                let next_status = str_arg(args, "status").unwrap_or_else(|| prev.status.clone());
                let input = NewProjectInput {
                    short_code: str_arg(args, "shortCode").unwrap_or(prev.short_code),
                    title,
                    approval_number: str_arg(args, "approvalNumber").unwrap_or(prev.approval_number),
                    category: str_arg(args, "category").unwrap_or(prev.category),
                    level: str_arg(args, "level").unwrap_or(prev.level),
                    discipline: prev.discipline,
                    status: next_status.clone(),
                    proposal_year: prev.proposal_year,
                    start_date: prev.start_date,
                    official_end_date: str_arg(args, "officialEndDate").or(prev.official_end_date),
                    core_question: prev.core_question,
                    framework_summary: prev.framework_summary,
                    expected_output_form: prev.expected_output_form,
                    exemption_rule_note: prev.exemption_rule_note,
                    closing_requirements: prev.closing_requirements,
                    funding_overview: prev.funding_overview,
                    members: prev.members,
                    research_line: str_arg(args, "researchLine").unwrap_or(prev.research_line),
                    assessment_points: i64_arg(args, "assessmentPoints")
                        .map(|v| v as i32)
                        .unwrap_or(prev.assessment_points),
                    points_confirmed: prev.points_confirmed,
                    related_codes: prev.related_codes,
                    events: prev.events,
                    visibility: next_vis,
                };

                // 高风险拦截：修改既有课题公私可见域或标记为已结项
                if next_vis != prev.visibility || (next_status == "已结项" && prev.status != "已结项") {
                    let reason = if next_vis != prev.visibility {
                        "visibility_change"
                    } else {
                        "closing_or_archive"
                    };
                    let summary = format!(
                        "更新课题《{}》（可见域 {} -> {}，状态 {} -> {}）",
                        input.title,
                        prev.visibility.as_str(),
                        next_vis.as_str(),
                        prev.status,
                        next_status
                    );
                    let pending = db
                        .propose_mcp_high_risk_action(
                            token_name,
                            tool_name,
                            reason,
                            &summary,
                            &json!({
                                "kind": "update_project",
                                "entity_id": pid,
                                "input": input,
                            }),
                        )
                        .map_err(|e| e.to_string())?;
                    send_desktop_notification(
                        "Folio MCP 高危操作待审批",
                        &format!("[{}] {}", pending.confirmation_code, pending.preview_summary),
                    );
                    return Ok((
                        json!({
                            "requiresApproval": true,
                            "pendingAction": pending,
                            "message": "该变更涉及课题公私可见域或结项归档，已挂起等待学者在 Folio 桌面端一键批准",
                        }),
                        false,
                    ));
                }

                let updated = db.update_project(&pid, &input).map_err(|e| e.to_string())?;
                json!({ "project": updated })
            } else {
                let created = db
                    .create_project(&NewProjectInput {
                        short_code: str_arg(args, "shortCode").unwrap_or_default(),
                        title,
                        approval_number: str_arg(args, "approvalNumber").unwrap_or_default(),
                        category: str_arg(args, "category").unwrap_or_default(),
                        level: str_arg(args, "level").unwrap_or_else(|| "省部级".to_string()),
                        status: str_arg(args, "status").unwrap_or_else(|| "在研".to_string()),
                        official_end_date: str_arg(args, "officialEndDate"),
                        research_line: str_arg(args, "researchLine").unwrap_or_default(),
                        assessment_points: i64_arg(args, "assessmentPoints")
                            .map(|v| v as i32)
                            .unwrap_or(0),
                        visibility: vis_arg(args, "visibility", Visibility::Private),
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
                json!({ "project": created })
            }
        }

        "list_achievements" => {
            let yr_f = i64_arg(args, "year").map(|v| v as i32);
            let tr_f = str_arg(args, "tier");
            let list: Vec<_> = db
                .list_achievements()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|a| yr_f.is_none_or(|y| a.published_year == Some(y)))
                .filter(|a| tr_f.as_ref().is_none_or(|t| a.journal_tier_snapshot.contains(t)))
                .collect();
            json!({ "count": list.len(), "achievements": list })
        }

        "create_achievement" => {
            let title = str_arg(args, "title").ok_or("缺少 title")?;
            let ach = db
                .create_achievement(&NewAchievementInput {
                    title,
                    achievement_type: str_arg(args, "achievementType")
                        .unwrap_or_else(|| "期刊论文".to_string()),
                    authors_text: str_arg(args, "authorsText").unwrap_or_default(),
                    venue_name: str_arg(args, "venueName").unwrap_or_default(),
                    published_date: str_arg(args, "publishedDate"),
                    assessment_points: i64_arg(args, "assessmentPoints")
                        .map(|v| v as i32)
                        .unwrap_or(0),
                    visibility: vis_arg(args, "visibility", Visibility::Private),
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            json!({ "achievement": ach })
        }

        "list_writings" => {
            let wt_f = str_arg(args, "writingType");
            let st_f = str_arg(args, "status");
            let list: Vec<_> = db
                .list_writings()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|w| wt_f.as_ref().is_none_or(|t| w.writing_type.as_str() == t))
                .filter(|w| st_f.as_ref().is_none_or(|s| &w.status == s))
                .collect();
            json!({ "count": list.len(), "writings": list })
        }

        "get_writing_detail" => {
            let wid = str_arg(args, "writingId").ok_or("缺少 writingId")?;
            let wrt = db
                .get_writing_including_deleted(&wid)
                .map_err(|e| e.to_string())?;
            let rounds = db.list_submission_rounds(&wid).unwrap_or_default();
            let chapters = db.list_book_chapters(&wid).unwrap_or_default();
            let thoughts = db
                .list_topic_note_groups("writing", &wid)
                .unwrap_or_default();
            let zotero = db
                .list_zotero_links(Some("writing"), Some(&wid))
                .unwrap_or_default();
            json!({
                "writing": wrt,
                "submissionRounds": rounds,
                "bookChapters": chapters,
                "topicThoughtGroups": thoughts,
                "zoteroLinks": zotero,
            })
        }

        "create_or_update_writing" => {
            let title = str_arg(args, "title").ok_or("缺少 title")?;
            if let Some(wid) = str_arg(args, "writingId") {
                let prev = db
                    .get_writing_including_deleted(&wid)
                    .map_err(|e| e.to_string())?;
                let next_vis = vis_arg(args, "visibility", prev.visibility);
                let input = NewWritingInput {
                    short_code: str_arg(args, "shortCode").unwrap_or(prev.short_code),
                    title,
                    subtitle: prev.subtitle,
                    writing_type: str_arg(args, "writingType")
                        .and_then(|s| s.parse::<WritingType>().ok())
                        .unwrap_or(prev.writing_type),
                    status: str_arg(args, "status").unwrap_or(prev.status),
                    language: prev.language,
                    target_words: i64_arg(args, "targetWords")
                        .map(|v| v as i32)
                        .unwrap_or(prev.target_words),
                    current_words: i64_arg(args, "currentWords")
                        .map(|v| v as i32)
                        .unwrap_or(prev.current_words),
                    co_authors: prev.co_authors,
                    funding_links: prev.funding_links,
                    abstract_draft: prev.abstract_draft,
                    current_blocker: prev.current_blocker,
                    next_action: str_arg(args, "nextAction").unwrap_or(prev.next_action),
                    internal_target_date: prev.internal_target_date,
                    official_deadline: str_arg(args, "officialDeadline").or(prev.official_deadline),
                    type_meta: prev.type_meta,
                    research_line: prev.research_line,
                    is_active_focus: prev.is_active_focus,
                    estimated_weeks: prev.estimated_weeks,
                    assessment_points: prev.assessment_points,
                    points_confirmed: prev.points_confirmed,
                    related_codes: prev.related_codes,
                    venue_tier_note: prev.venue_tier_note,
                    events: prev.events,
                    visibility: next_vis,
                };

                if next_vis != prev.visibility {
                    let summary = format!(
                        "变更稿件《{}》公私可见域：{} -> {}",
                        input.title,
                        prev.visibility.as_str(),
                        next_vis.as_str()
                    );
                    let pending = db
                        .propose_mcp_high_risk_action(
                            token_name,
                            tool_name,
                            "visibility_change",
                            &summary,
                            &json!({
                                "kind": "update_writing",
                                "entity_id": wid,
                                "input": input,
                            }),
                        )
                        .map_err(|e| e.to_string())?;
                    send_desktop_notification(
                        "Folio MCP 高危操作待审批",
                        &format!("[{}] {}", pending.confirmation_code, pending.preview_summary),
                    );
                    return Ok((
                        json!({
                            "requiresApproval": true,
                            "pendingAction": pending,
                        }),
                        false,
                    ));
                }

                let updated = db.update_writing(&wid, &input).map_err(|e| e.to_string())?;
                json!({ "writing": updated })
            } else {
                let wt = str_arg(args, "writingType")
                    .and_then(|s| s.parse::<WritingType>().ok())
                    .unwrap_or(WritingType::JournalPaper);
                let created = db
                    .create_writing(&NewWritingInput {
                        short_code: str_arg(args, "shortCode").unwrap_or_default(),
                        title,
                        writing_type: wt,
                        status: str_arg(args, "status").unwrap_or_default(),
                        current_words: i64_arg(args, "currentWords").unwrap_or(0) as i32,
                        target_words: i64_arg(args, "targetWords")
                            .map(|v| v as i32)
                            .unwrap_or_else(|| wt.default_target_words()),
                        next_action: str_arg(args, "nextAction").unwrap_or_default(),
                        official_deadline: str_arg(args, "officialDeadline"),
                        visibility: vis_arg(args, "visibility", Visibility::Private),
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
                json!({ "writing": created })
            }
        }

        "log_submission_round" => {
            let wid = str_arg(args, "writingId").ok_or("缺少 writingId")?;
            let jname = str_arg(args, "journalName").ok_or("缺少 journalName")?;
            let round = db
                .add_submission_round(
                    &wid,
                    &NewSubmissionRoundInput {
                        journal_name: jname,
                        submitted_at: str_arg(args, "submittedAt"),
                        review_stage: str_arg(args, "reviewStage")
                            .unwrap_or_else(|| "收稿确认".to_string()),
                        result: str_arg(args, "result").unwrap_or_else(|| "审稿中".to_string()),
                        revision_deadline: str_arg(args, "revisionDeadline"),
                        reviewer_comments: str_arg(args, "reviewerComments").unwrap_or_default(),
                        ..Default::default()
                    },
                )
                .map_err(|e| e.to_string())?;
            json!({ "round": round })
        }

        "search_journal_directory" => {
            let all = db.list_journals().map_err(|e| e.to_string())?;
            let idxs = str_arg(args, "index")
                .map(|i| vec![i])
                .unwrap_or_default();
            let normalized_tier = str_arg(args, "tier")
                .map(|t| {
                    let trimmed = t.trim().trim_end_matches("期刊").to_string();
                    if trimmed.is_empty() {
                        "all".to_string()
                    } else {
                        trimmed
                    }
                })
                .unwrap_or_else(|| "all".to_string());
            let filtered = filter_journals(
                &all,
                &JournalFilter {
                    query: str_arg(args, "query").unwrap_or_default(),
                    tier: normalized_tier,
                    language: str_arg(args, "language").unwrap_or_else(|| "all".to_string()),
                    selected_indexes: idxs,
                    ..Default::default()
                },
            );
            let limit = i64_arg(args, "limit").unwrap_or(30).clamp(1, 200) as usize;
            let page: Vec<_> = filtered.into_iter().take(limit).collect();
            json!({ "count": page.len(), "journals": page })
        }

        "upsert_journal" => {
            let name = str_arg(args, "name").ok_or("缺少期刊 name")?;
            let cat_name =
                str_arg(args, "categoryName").unwrap_or_else(|| "跨学科综合".to_string());
            let j = db
                .upsert_custom_journal(&CustomJournalInput {
                    name,
                    name_zh: str_arg(args, "nameZh").unwrap_or_default(),
                    issn: str_arg(args, "issn").unwrap_or_default(),
                    publisher: String::new(),
                    language: str_arg(args, "language").unwrap_or_else(|| "zh".to_string()),
                    tier: str_arg(args, "tier").unwrap_or_else(|| "扩展".to_string()),
                    jcr_quartile: String::new(),
                    cas_partition: String::new(),
                    discipline_group_id: "group-custom".to_string(),
                    discipline_group_name: "自定义增补".to_string(),
                    category_id: "cat-custom".to_string(),
                    category_short: cat_name.clone(),
                    category_name: cat_name,
                    sub_discipline: String::new(),
                    official_url: str_arg(args, "officialUrl").unwrap_or_default(),
                    external_indexes: Vec::new(),
                })
                .map_err(|e| e.to_string())?;
            json!({ "journal": j })
        }

        "list_ideas" => {
            let st_f = str_arg(args, "stage");
            let list: Vec<_> = db
                .list_ideas()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|i| st_f.as_ref().is_none_or(|s| &i.maturity_stage == s))
                .collect();
            json!({ "count": list.len(), "ideas": list })
        }

        "create_idea" => {
            let title = str_arg(args, "title").ok_or("缺少 title")?;
            let idea = db
                .create_idea(&NewIdeaInput {
                    title,
                    problem_statement: str_arg(args, "problemStatement").unwrap_or_default(),
                    intended_output: str_arg(args, "intendedOutput")
                        .unwrap_or_else(|| "期刊论文".to_string()),
                    maturity_stage: str_arg(args, "maturityStage")
                        .unwrap_or_else(|| "灵光一现".to_string()),
                    visibility: vis_arg(args, "visibility", Visibility::Private),
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            json!({ "idea": idea })
        }

        "append_research_log" => {
            let content = str_arg(args, "content").ok_or("缺少 content")?;
            let log = db
                .create_research_log(&NewResearchLogInput {
                    log_date: str_arg(args, "logDate").unwrap_or_else(|| today.clone()),
                    content,
                    word_count_delta: i64_arg(args, "wordCountDelta").unwrap_or(0) as i32,
                    linked_entity_title: str_arg(args, "linkedEntityTitle"),
                    visibility: vis_arg(args, "visibility", Visibility::Private),
                    tags: Vec::new(),
                })
                .map_err(|e| e.to_string())?;
            json!({ "researchLog": log })
        }

        "list_meetings" => {
            let mt_f = str_arg(args, "meetingType");
            let list: Vec<_> = db
                .list_meetings()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|m| mt_f.as_ref().is_none_or(|t| &m.meeting_type == t))
                .collect();
            json!({ "count": list.len(), "meetings": list })
        }

        "pin_or_archive_item" => {
            let et = str_arg(args, "entityType").ok_or("缺少 entityType")?;
            let eid = str_arg(args, "entityId").ok_or("缺少 entityId")?;
            let pinned = if et == "journal" {
                db.toggle_journal_favorite(&eid)
                    .map_err(|e| e.to_string())?
            } else {
                db.toggle_entity_pin(&et, &eid).map_err(|e| e.to_string())?
            };
            json!({ "entityType": et, "entityId": eid, "isPinned": pinned })
        }

        "get_meeting_detail" => {
            let mid = str_arg(args, "meetingId").ok_or("缺少 meetingId")?;
            let mtg = db
                .get_meeting_including_deleted(&mid)
                .map_err(|e| e.to_string())?;
            let zotero = db
                .list_zotero_links(Some("meeting"), Some(&mid))
                .unwrap_or_default();
            json!({ "meeting": mtg, "zoteroLinks": zotero })
        }

        "create_or_update_meeting" => {
            let title = str_arg(args, "title").ok_or("缺少 title")?;
            if let Some(mid) = str_arg(args, "meetingId") {
                let prev = db
                    .get_meeting_including_deleted(&mid)
                    .map_err(|e| e.to_string())?;
                let next_vis = vis_arg(args, "visibility", prev.visibility);
                let input = NewMeetingInput {
                    title,
                    meeting_type: str_arg(args, "meetingType").unwrap_or(prev.meeting_type),
                    status: str_arg(args, "status").unwrap_or(prev.status),
                    visibility: next_vis,
                    group_id: prev.group_id,
                    start_time: str_arg(args, "startTime").unwrap_or(prev.start_time),
                    end_time: prev.end_time,
                    location: str_arg(args, "location").unwrap_or(prev.location),
                    online_url: prev.online_url,
                    notes: str_arg(args, "notes").unwrap_or(prev.notes),
                    minutes: str_arg(args, "minutes").unwrap_or(prev.minutes),
                    agenda_items: prev.agenda_items,
                    action_items: prev.action_items,
                    type_meta: prev.type_meta,
                    events: prev.events,
                };

                if next_vis != prev.visibility {
                    let summary = format!(
                        "变更会议《{}》公私可见域：{} -> {}",
                        input.title,
                        prev.visibility.as_str(),
                        next_vis.as_str()
                    );
                    let pending = db
                        .propose_mcp_high_risk_action(
                            token_name,
                            tool_name,
                            "visibility_change",
                            &summary,
                            &json!({
                                "kind": "update_meeting",
                                "entity_id": mid,
                                "input": input,
                            }),
                        )
                        .map_err(|e| e.to_string())?;
                    send_desktop_notification(
                        "Folio MCP 高危操作待审批",
                        &format!("[{}] {}", pending.confirmation_code, pending.preview_summary),
                    );
                    return Ok((
                        json!({ "requiresApproval": true, "pendingAction": pending }),
                        false,
                    ));
                }

                let updated = db.update_meeting(&mid, &input).map_err(|e| e.to_string())?;
                json!({ "meeting": updated })
            } else {
                let created = db
                    .create_meeting(&NewMeetingInput {
                        title,
                        meeting_type: str_arg(args, "meetingType")
                            .unwrap_or_else(|| "lab_meeting".to_string()),
                        status: str_arg(args, "status").unwrap_or_else(|| "已安排".to_string()),
                        start_time: str_arg(args, "startTime")
                            .unwrap_or_else(|| format!("{today}T14:30")),
                        location: str_arg(args, "location").unwrap_or_default(),
                        notes: str_arg(args, "notes").unwrap_or_default(),
                        minutes: str_arg(args, "minutes").unwrap_or_default(),
                        visibility: vis_arg(args, "visibility", Visibility::Private),
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
                json!({ "meeting": created })
            }
        }

        "create_meeting_minutes" => {
            let mid = str_arg(args, "meetingId").ok_or("缺少 meetingId")?;
            let minutes = str_arg(args, "minutes").unwrap_or_default();
            let prev = db
                .get_meeting_including_deleted(&mid)
                .map_err(|e| e.to_string())?;
            let actions = if let Some(arr) = args.get("actionItems").and_then(|v| v.as_array()) {
                arr.iter()
                    .enumerate()
                    .map(|(i, v)| MeetingActionItem {
                        id: format!("act-{}", i + 1),
                        title: v
                            .get("title")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        assignee_id: None,
                        assignee_name: v
                            .get("assigneeName")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        due_date: v
                            .get("dueDate")
                            .and_then(|s| s.as_str())
                            .map(|s| s.to_string()),
                        extracted_todo_id: None,
                    })
                    .collect()
            } else {
                prev.action_items
            };
            let updated = db
                .save_meeting_minutes_and_actions(&mid, &minutes, &actions)
                .map_err(|e| e.to_string())?;
            json!({ "meeting": updated })
        }

        "extract_meeting_todos" => {
            let mid = str_arg(args, "meetingId").ok_or("缺少 meetingId")?;
            let todos = db
                .extract_meeting_todos(&mid)
                .map_err(|e| e.to_string())?;
            json!({ "extractedCount": todos.len(), "todos": todos })
        }

        "get_semester_schedule" => {
            let sched = db
                .semester_schedule_for_date(&today)
                .map_err(|e| e.to_string())?;
            json!({ "schedule": sched })
        }

        "list_courses" => {
            let sem_id = str_arg(args, "semesterId");
            let list = db
                .list_courses(sem_id.as_deref())
                .map_err(|e| e.to_string())?;
            json!({ "count": list.len(), "courses": list })
        }

        "get_student_profile" => {
            if let Some(sid) = str_arg(args, "studentId") {
                let stu = db
                    .get_student_including_deleted(&sid)
                    .map_err(|e| e.to_string())?;
                let records = db.list_supervision_records(&sid).unwrap_or_default();
                json!({ "student": stu, "supervisionRecords": records })
            } else {
                let students = db.list_students().map_err(|e| e.to_string())?;
                json!({ "count": students.len(), "students": students })
            }
        }

        "append_supervision_note" => {
            let sid = str_arg(args, "studentId").ok_or("缺少 studentId")?;
            let rec = db
                .append_supervision_record(
                    &sid,
                    &str_arg(args, "recordDate").unwrap_or_else(|| today.clone()),
                    &str_arg(args, "recordKind").unwrap_or_else(|| "日常指导".to_string()),
                    &str_arg(args, "studentProgress").unwrap_or_default(),
                    &str_arg(args, "advisorFeedback").unwrap_or_default(),
                    str_arg(args, "nextSubmissionDate").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            json!({ "supervisionRecord": rec })
        }

        "list_zotero_links" => {
            let et = str_arg(args, "entityType");
            let eid = str_arg(args, "entityId");
            let links = db
                .list_zotero_links(et.as_deref(), eid.as_deref())
                .map_err(|e| e.to_string())?;
            let enriched: Vec<Value> = links
                .into_iter()
                .map(|l| {
                    let uri = l.desktop_open_uri();
                    json!({ "link": l, "desktopUri": uri })
                })
                .collect();
            json!({ "count": enriched.len(), "items": enriched })
        }

        "link_zotero_item" => {
            let lk = db
                .add_zotero_link(&NewZoteroLinkInput {
                    entity_type: str_arg(args, "entityType").ok_or("缺少 entityType")?,
                    entity_id: str_arg(args, "entityId").ok_or("缺少 entityId")?,
                    link_kind: str_arg(args, "linkKind").unwrap_or_else(|| "item".to_string()),
                    library_type: str_arg(args, "libraryType").unwrap_or_else(|| "user".to_string()),
                    library_id: str_arg(args, "libraryId").unwrap_or_default(),
                    zotero_key: str_arg(args, "zoteroKey").ok_or("缺少 zoteroKey")?,
                    title: str_arg(args, "title").ok_or("缺少 title")?,
                    authors: str_arg(args, "authors").unwrap_or_default(),
                    year: str_arg(args, "year").unwrap_or_default(),
                    publication_title: str_arg(args, "publicationTitle").unwrap_or_default(),
                    doi: str_arg(args, "doi").unwrap_or_default(),
                    note: str_arg(args, "note").unwrap_or_default(),
                })
                .map_err(|e| e.to_string())?;
            let uri = lk.desktop_open_uri();
            json!({ "link": lk, "desktopUri": uri })
        }

        "get_assessment_profile" => {
            let profile = db
                .active_assessment_profile()
                .map_err(|e| e.to_string())?;
            let lines = db.research_lines().unwrap_or_default();
            json!({ "activeProfile": profile, "researchLines": lines })
        }

        "configure_assessment_profile" => {
            let name = str_arg(args, "name").ok_or("缺少考核方案 name")?;
            let rules: Vec<AssessmentScoringRule> = args
                .get("scoringRules")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let conds: Vec<AssessmentHardCondition> = args
                .get("hardConditions")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let profile = db
                .upsert_assessment_profile(&BundleAssessmentProfile {
                    name,
                    is_active: true,
                    metric_unit: str_arg(args, "metricUnit").unwrap_or_else(|| "分".to_string()),
                    pass_threshold: args
                        .get("passThreshold")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(100.0) as i32,
                    good_threshold: args
                        .get("goodThreshold")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(150.0) as i32,
                    deadline_date: str_arg(args, "deadlineDate").unwrap_or_default(),
                    deadline_label: str_arg(args, "deadlineLabel").unwrap_or_default(),
                    period_end_date: String::new(),
                    rule_summary: str_arg(args, "ruleSummary").unwrap_or_default(),
                    scoring_rules: rules,
                    hard_conditions: conds,
                })
                .map_err(|e| e.to_string())?;
            if let Some(lines) = args
                .get("researchLines")
                .and_then(|v| serde_json::from_value::<Vec<ResearchLineDef>>(v.clone()).ok())
            {
                let _ = db.set_research_lines(&lines);
            }
            json!({ "profile": profile })
        }

        "get_research_ledger" => {
            let overview = db.ledger_overview(&today).map_err(|e| e.to_string())?;
            json!(overview)
        }

        "batch_score_items" => {
            let items = args
                .get("items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if items.len() > 3 {
                let summary = format!("批量修改 {} 项科研总账条目的分值与编号（超过单次免审上限 3 项）", items.len());
                let pending = db
                    .propose_mcp_high_risk_action(
                        token_name,
                        tool_name,
                        "batch_modify",
                        &summary,
                        &json!({
                            "kind": "batch_score_items",
                            "items": items,
                        }),
                    )
                    .map_err(|e| e.to_string())?;
                send_desktop_notification(
                    "Folio MCP 批量赋分待审批",
                    &format!("[{}] {}", pending.confirmation_code, pending.preview_summary),
                );
                return Ok((
                    json!({
                        "requiresApproval": true,
                        "pendingAction": pending,
                    }),
                    false,
                ));
            }
            let updated = db
                .apply_batch_score_items(&items)
                .map_err(|e| e.to_string())?;
            json!({ "updatedCount": updated })
        }

        "list_import_packages" => {
            let mut candidates = Vec::new();
            if let Ok(cwd) = std::env::current_dir() {
                for dir in [cwd.join("data/imports"), cwd.join("../data/imports")] {
                    if let Ok(rd) = std::fs::read_dir(dir) {
                        for e in rd.flatten() {
                            let p = e.path();
                            if p.extension().and_then(|s| s.to_str()) == Some("json") {
                                candidates.push(p.display().to_string());
                            }
                        }
                    }
                }
            }
            json!({ "packages": candidates })
        }

        "import_research_ledger" => {
            let overwrite = bool_arg(args, "overwriteExisting", true);
            let rep = if let Some(fp) = str_arg(args, "filePath") {
                db.import_ledger_bundle_file(std::path::Path::new(&fp), overwrite)
                    .map_err(|e| e.to_string())?
            } else if let Some(raw_json) = str_arg(args, "bundleJson") {
                db.import_ledger_bundle_json(&raw_json, overwrite)
                    .map_err(|e| e.to_string())?
            } else {
                return Err("需提供 filePath 或 bundleJson".to_string());
            };
            json!(rep)
        }

        "list_unread_feeds" => {
            let only_unread = bool_arg(args, "onlyUnread", true);
            let only_starred = bool_arg(args, "onlyStarred", false);
            let only_rec = bool_arg(args, "onlyRecommended", false);
            let items = db
                .list_feed_items(only_unread, only_starred, only_rec)
                .map_err(|e| e.to_string())?;
            json!({ "count": items.len(), "items": items })
        }

        "star_or_annotate_feed" => {
            let id = str_arg(args, "itemId").ok_or("缺少 itemId")?;
            let is_read = args.get("isRead").and_then(|v| v.as_bool());
            let is_star = args.get("isStarred").and_then(|v| v.as_bool());
            let ann = str_arg(args, "annotation");
            let rec = str_arg(args, "recommendNote");
            let item = db
                .set_feed_item_state(&id, is_read, is_star, ann.as_deref(), rec.as_deref())
                .map_err(|e| e.to_string())?;
            json!({ "item": item })
        }

        "promote_feed_to_idea" => {
            let id = str_arg(args, "itemId").ok_or("缺少 itemId")?;
            let vis = vis_arg(args, "visibility", Visibility::Private);
            let idea = db
                .promote_feed_item_to_idea(&id, vis)
                .map_err(|e| e.to_string())?;
            json!({ "idea": idea })
        }

        "propose_high_risk_action" => {
            let kind = str_arg(args, "actionKind").unwrap_or_else(|| "soft_delete".to_string());
            let et = str_arg(args, "entityType").ok_or("缺少 entityType")?;
            let eid = str_arg(args, "entityId").ok_or("缺少 entityId")?;
            let reason_note = str_arg(args, "reason").unwrap_or_default();
            let summary = format!(
                "申请执行 {} -> {} ({}){}",
                kind,
                et,
                eid,
                if reason_note.is_empty() {
                    String::new()
                } else {
                    format!(" · 原因：{reason_note}")
                }
            );
            let pending = db
                .propose_mcp_high_risk_action(
                    token_name,
                    tool_name,
                    &kind,
                    &summary,
                    &json!({
                        "kind": kind,
                        "entity_type": et,
                        "entity_id": eid,
                        "reason": reason_note,
                    }),
                )
                .map_err(|e| e.to_string())?;
            send_desktop_notification(
                "Folio MCP 高危操作待审批",
                &format!("[{}] {}", pending.confirmation_code, pending.preview_summary),
            );
            return Ok((
                json!({
                    "requiresApproval": true,
                    "pendingAction": pending,
                }),
                false,
            ));
        }

        "list_pending_approvals" => {
            let only_pending = bool_arg(args, "onlyPending", true);
            let list = db
                .list_mcp_pending_actions(only_pending)
                .map_err(|e| e.to_string())?;
            json!({ "count": list.len(), "pendingActions": list })
        }

        other => return Err(format!("未知的 Folio MCP 工具: {other}")),
    };

    let outbox_after = db.count_sync_outbox().unwrap_or(0);
    let should_sync = outbox_after > outbox_before;
    Ok((out, should_sync))
}

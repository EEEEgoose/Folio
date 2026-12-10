use folio_core::{
    format_achievement_citation, CitationStyle, LedgerEntityType, LedgerTimelineEvent,
    NewBookChapterInput, NewSubmissionRoundInput, NewWritingInput, WritingType,
};
use folio_db::FolioDb;
use serde_json::json;
use uuid::Uuid;

fn synthetic_ledger_bundle_json() -> String {
    serde_json::to_string_pretty(&json!({
        "version": "workstation-ledger-bundle-v1",
        "meta": {
            "title": "匿名示例科研总账测试包",
            "description": "用于自动化验证无损导入、三段式计分核验、结项硬指标对账与往返导出的纯虚构样本",
            "targetEmail": "",
            "authorSelfDynamic": true,
            "sourceFile": "synthetic-fixture.json",
            "generatedAt": "2026-01-15T08:00:00Z"
        },
        "assessmentProfile": {
            "name": "示例聘期考核标准",
            "isActive": true,
            "metricUnit": "分",
            "passThreshold": 600,
            "goodThreshold": 1000,
            "deadlineDate": "2028-12-31",
            "deadlineLabel": "聘期考核截止",
            "ruleSummary": "纯虚构考核分值测试规则"
        },
        "researchLines": [
            { "id": "line-1", "name": "数字治理与制度创新", "color": "#5B4B8A" },
            { "id": "line-2", "name": "比较政治经济研究", "color": "#2E7D5B" }
        ],
        "projects": [
            {
                "shortCode": "P1",
                "title": "数字公共服务协同治理机制研究",
                "approvalNumber": "26BZS001",
                "category": "省部级一般项目",
                "level": "省部级",
                "status": "在研推进",
                "researchLine": "数字治理与制度创新",
                "assessmentPoints": 300,
                "pointsConfirmed": true,
                "closingRequirements": [
                    {
                        "id": "p1-req-1",
                        "label": "核心期刊论文 2 篇",
                        "achievementType": "期刊论文",
                        "minTier": "二级",
                        "requiredCount": 2,
                        "requireFirstFunding": true
                    },
                    {
                        "id": "p1-req-2",
                        "label": "资政报告采纳 1 篇",
                        "achievementType": "资政采纳与批示",
                        "minTier": "any",
                        "requiredCount": 1,
                        "requireFirstFunding": false
                    }
                ]
            }
        ],
        "writings": [
            {
                "shortCode": "W1",
                "title": "数据要素流通与跨部门治理协同",
                "writingType": "journal_paper",
                "status": "已发表",
                "targetWords": 16000,
                "currentWords": 16500,
                "fundedByCodes": ["P1"],
                "researchLine": "数字治理与制度创新",
                "assessmentPoints": 400,
                "pointsConfirmed": true,
                "submissionRounds": [
                    {
                        "journalName": "《政治学研究》",
                        "submittedAt": "2025-05-10",
                        "reviewStage": "终审录用",
                        "result": "正式录用",
                        "decisionDate": "2025-09-20"
                    }
                ],
                "promoteToAchievement": {
                    "achievementType": "期刊论文",
                    "venueName": "政治学研究",
                    "publishedDate": "2025-11-15",
                    "publishedYear": 2025
                }
            },
            {
                "shortCode": "W2",
                "title": "基层数字政务平台效能提升对策建议",
                "writingType": "policy_report",
                "status": "已采纳",
                "targetWords": 5000,
                "currentWords": 5200,
                "fundedByCodes": ["P1"],
                "researchLine": "数字治理与制度创新",
                "assessmentPoints": 200,
                "pointsConfirmed": false,
                "promoteToAchievement": {
                    "achievementType": "资政采纳与批示",
                    "venueName": "决策咨询专报",
                    "publishedDate": "2025-12-01",
                    "publishedYear": 2025
                }
            },
            {
                "shortCode": "W3",
                "title": "算法透明度与公共问责比较研究",
                "writingType": "journal_paper",
                "status": "初稿撰写",
                "targetWords": 15000,
                "currentWords": 6000,
                "fundedByCodes": ["P1"],
                "researchLine": "比较政治经济研究",
                "isActiveFocus": true,
                "estimatedWeeks": 6.0,
                "assessmentPoints": 300,
                "pointsConfirmed": false
            }
        ],
        "todos": [
            {
                "title": "整理阶段性结项支撑材料",
                "priority": "high",
                "deadlineType": "official",
                "dueDate": "2026-12-20",
                "linkedCode": "P1"
            },
            {
                "title": "补充比较案例数据表",
                "priority": "medium",
                "deadlineType": "internal",
                "dueDate": "2026-12-15",
                "linkedCode": "W3"
            }
        ]
    }))
    .expect("serialize synthetic bundle")
}

#[test]
fn milestone2_imports_synthetic_ledger_bundle_losslessly_and_idempotently() {
    let mut db = FolioDb::open_in_memory().expect("open in-memory db");
    let bundle_json = synthetic_ledger_bundle_json();

    // 1. 首次全量导入：校验计数、三段式考核分值分桶与工期负荷
    let report1 = db
        .import_ledger_bundle_json(&bundle_json, true)
        .expect("import synthetic ledger bundle");

    assert_eq!(report1.counts.projects_created, 1);
    assert_eq!(report1.counts.projects_updated, 0);
    assert_eq!(report1.counts.writings_created, 3);
    assert_eq!(report1.counts.writings_updated, 0);
    assert_eq!(report1.counts.submission_rounds_synced, 1);
    assert_eq!(report1.counts.achievements_created, 2);
    assert_eq!(report1.counts.project_funding_links_synced, 3);
    assert_eq!(report1.counts.todos_created, 2);
    assert_eq!(report1.counts.todos_skipped_existing, 0);

    // P1 (300 confirmed) + W1 (400 confirmed) = 700 sure
    // W2 (已采纳, unconfirmed 200) = 200 pending
    // W3 (初稿撰写, unconfirmed 300) = 300 hope
    assert_eq!(report1.verification.sure, 700);
    assert_eq!(report1.verification.pending, 200);
    assert_eq!(report1.verification.confirmed_plus_pending, 900);
    assert_eq!(report1.verification.hope, 300);
    assert_eq!(report1.verification.total_potential, 1200);
    assert_eq!(report1.verification.pass_threshold, 600);
    assert_eq!(report1.verification.good_threshold, 1000);
    assert_eq!(report1.verification.active_effort_weeks, 6);
    assert_eq!(report1.verification.total_ledger_items, 4);

    // 私密导入数据与考核画像 100% 不进入 sync_outbox
    assert_eq!(db.count_sync_outbox().unwrap(), 0);

    // 2. 二次重跑同一导入包：严格幂等（零重复新建）
    let report2 = db
        .import_ledger_bundle_json(&bundle_json, true)
        .expect("re-import synthetic bundle idempotently");
    assert_eq!(report2.counts.projects_created, 0);
    assert_eq!(report2.counts.projects_updated, 1);
    assert_eq!(report2.counts.writings_created, 0);
    assert_eq!(report2.counts.writings_updated, 3);
    assert_eq!(report2.counts.achievements_created, 0);
    assert_eq!(report2.counts.achievements_updated, 2);
    assert_eq!(report2.counts.todos_created, 0);
    assert_eq!(report2.counts.todos_skipped_existing, 2);
    assert_eq!(report2.verification, report1.verification);

    // 3. 课题 P1 结项硬指标自动核验：
    // p1-req-1 (核心期刊论文 2 篇) 目前仅发表 1 篇未达标，p1-req-2 (资政采纳 1 篇) 已达标 -> 1/2 (50%)
    let projects = db.list_projects().unwrap();
    let p1 = projects
        .iter()
        .find(|p| p.short_code == "P1")
        .expect("find project P1");
    let eval_p1 = db.evaluate_project_closing_db(&p1.id).unwrap();
    assert_eq!(eval_p1.total_required, 3);
    assert_eq!(eval_p1.total_met, 2);
    assert_eq!(eval_p1.progress_pct, 67);
    assert!(!eval_p1.checks[0].met);
    assert!(eval_p1.checks[1].met);
    assert!(!eval_p1.all_met);

    // 4. 导出 Bundle JSON 再导入至全新空库：验证无损往返（Lossless Round-Trip）
    let exported_json = db.export_ledger_bundle_json().expect("export bundle json");
    let mut fresh_db = FolioDb::open_in_memory().expect("open second db");
    let roundtrip = fresh_db
        .import_ledger_bundle_json(&exported_json, true)
        .expect("re-import exported json");
    assert_eq!(roundtrip.counts.projects_created, 1);
    assert_eq!(roundtrip.counts.writings_created, 3);
    assert_eq!(roundtrip.counts.achievements_created, 2);
    assert_eq!(roundtrip.verification, report1.verification);
}

#[test]
fn milestone2_book_chapters_topic_notes_promotion_and_snapshot_restore() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "folio-rs-m2-snap-{}",
        Uuid::new_v4().simple()
    ));
    let db_path = tmp_dir.join("folio.db");
    let backups_dir = tmp_dir.join("backups");

    let mut db = FolioDb::open(&db_path).expect("open file db");

    // 1. 创建专著并验证分章字数自动汇总联动
    let book = db
        .create_writing(&NewWritingInput {
            title: "近代区域市场网络与社会治理比较研究".to_string(),
            writing_type: WritingType::Book,
            status: "分章撰写".to_string(),
            is_active_focus: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(book.short_code, "M1");

    db.add_book_chapter(
        &book.id,
        &NewBookChapterInput {
            chapter_number: 1,
            title: "导论：空间与制度视野下的区域治理".to_string(),
            author_name: "本地学者".to_string(),
            planned_words: 25_000,
            actual_words: 18_500,
            status: "初稿".to_string(),
        },
    )
    .unwrap();
    db.add_book_chapter(
        &book.id,
        &NewBookChapterInput {
            chapter_number: 2,
            title: "第一章：交通制度变革与商业组织演进".to_string(),
            author_name: "本地学者".to_string(),
            planned_words: 35_000,
            actual_words: 12_000,
            status: "初稿".to_string(),
        },
    )
    .unwrap();

    let updated_book = db.get_writing_including_deleted(&book.id).unwrap();
    assert_eq!(updated_book.target_words, 60_000);
    assert_eq!(updated_book.current_words, 30_500);

    // 2. 分组话题延伸想法流：采纳切换 + 一键孵化为选题灵感（幂等）
    let note = db
        .append_topic_note(
            "writing",
            &book.id,
            "新史料与调研线索",
            "新整理近代商会档案汇编，可单独拆出一篇期刊论文探讨商事调解机制。",
        )
        .unwrap();
    assert!(db.toggle_topic_note_adopted(&note.id).unwrap());

    let promoted_idea = db.promote_topic_note_to_idea(&note.id).unwrap();
    assert!(promoted_idea.title.contains("【新史料与调研线索】"));
    assert_eq!(promoted_idea.intended_output, "期刊论文");
    let promoted_again = db.promote_topic_note_to_idea(&note.id).unwrap();
    assert_eq!(promoted_idea.id, promoted_again.id);

    // 3. 期刊论文投审稿轮次联动 + 一键晋升成果 + 引文格式化
    let paper = db
        .create_writing(&NewWritingInput {
            title: "清代荒政运行中的地方协同机制研究".to_string(),
            writing_type: WritingType::JournalPaper,
            status: "投稿选刊".to_string(),
            assessment_points: 1000,
            points_confirmed: true,
            ..Default::default()
        })
        .unwrap();
    let round = db
        .add_submission_round(
            &paper.id,
            &NewSubmissionRoundInput {
                journal_name: "《历史研究》".to_string(),
                submitted_at: Some("2026-09-01".to_string()),
                review_stage: "主编终审".to_string(),
                result: "正式录用".to_string(),
                decision_date: Some("2026-12-01".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(round.journal_tier_snapshot, "顶级");

    let ach = db
        .promote_writing_to_achievement(&paper.id, None, Some("2026-12-05"))
        .unwrap();
    assert_eq!(ach.venue_name, "历史研究");
    assert_eq!(ach.journal_tier_snapshot, "顶级");
    let gbt = format_achievement_citation(&ach, CitationStyle::Gbt7714);
    assert!(gbt.contains("[J]"));
    assert!(gbt.contains("历史研究"));

    db.append_timeline_event(
        LedgerEntityType::Writing,
        &paper.id,
        LedgerTimelineEvent {
            id: None,
            d: "2026-12-08".to_string(),
            k: "进展".to_string(),
            t: "校样核红返回编辑部".to_string(),
            reminder: None,
        },
    )
    .unwrap();
    let synced_ach = db.get_achievement_including_deleted(&ach.id).unwrap();
    assert!(synced_ach.events.iter().any(|e| e.t.contains("校样核红")));

    // 4. 一致性 SQLite 冷备快照导出（VACUUM INTO）与破坏后在线无损恢复
    let snap = db.create_snapshot_backup(&backups_dir).unwrap();
    assert!(snap.size_bytes > 0);
    assert_eq!(FolioDb::list_snapshot_backups(&backups_dir).unwrap().len(), 1);

    // 软删除专著与成果后，从快照一键恢复
    db.soft_delete_writing(&book.id).unwrap();
    db.soft_delete_achievement(&ach.id).unwrap();
    assert_eq!(db.list_writings().unwrap().len(), 1);
    assert_eq!(db.list_achievements().unwrap().len(), 0);

    db.restore_snapshot_backup(std::path::Path::new(&snap.full_path))
        .unwrap();
    assert_eq!(db.list_writings().unwrap().len(), 2);
    assert_eq!(db.list_achievements().unwrap().len(), 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

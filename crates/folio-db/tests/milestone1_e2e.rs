use std::time::Instant;

use folio_core::{
    compute_tier_counts, filter_journals, CustomJournalInput, DeadlineType, JournalFilter,
    JournalLabIntelligence, NavRoute, NewIdeaInput, NewTodoInput, SearchEntityKind, ThemeMode,
    TodoPriority, TodoStatus, UpdateIdeaInput, UpdateTodoInput, Visibility,
};
use folio_db::FolioDb;
use uuid::Uuid;

#[test]
fn milestone1_full_journal_catalog_tier_counts_and_submillisecond_filter() {
    let mut db = FolioDb::open_in_memory().expect("open in-memory db");
    let journals = db.list_journals().expect("list journals");

    // 1. 校定 2025 版目录严格 678 种，且 5 档级别分布精确对齐官方目录（1 / 23 / 91 / 161 / 402）
    let rep_filter = JournalFilter {
        language: "zh".to_string(),
        selected_indexes: vec!["校定目录".to_string()],
        ..Default::default()
    };

    let t0 = Instant::now();
    let rep_matched = filter_journals(&journals, &rep_filter);
    let tier_counts = compute_tier_counts(&journals, &rep_filter);
    let elapsed = t0.elapsed();

    assert_eq!(rep_matched.len(), 678);
    assert!(
        elapsed.as_millis() < 15,
        "本地 879 刊多维筛选应为毫秒级，实测 {:?}",
        elapsed
    );

    let count_of = |tier_name: &str| -> usize {
        tier_counts
            .iter()
            .find(|(t, _)| t == tier_name)
            .map(|(_, c)| *c)
            .unwrap_or(0)
    };
    assert_eq!(count_of("顶尖"), 1);
    assert_eq!(count_of("顶级"), 23);
    assert_eq!(count_of("一级"), 91);
    assert_eq!(count_of("二级"), 161);
    assert_eq!(count_of("三级"), 402);

    // 2. 维护期刊选刊情报与自定义刊物按 ISSN 自动合并
    let updated_hist = db
        .update_journal_intelligence(
            "rep2025-20",
            JournalLabIntelligence {
                official_website: "http://lsyj.ajcass.com".to_string(),
                submission_email: "lsyj@cass.org.cn".to_string(),
                avg_initial_review_days: Some(18),
                avg_peer_review_days: Some(55),
                ..Default::default()
            },
            Some("外审意见极度重视原始档案引文核校"),
            "2026-12-10",
            None,
        )
        .expect("update journal intelligence");
    assert_eq!(updated_hist.lab_intelligence.tips.len(), 1);
    assert_eq!(
        updated_hist.lab_intelligence.submission_email,
        "lsyj@cass.org.cn"
    );

    // 按已存在的 ISSN 0003-0554（American Political Science Review）合并新索引
    let before_total = db.count_all_journals().unwrap();
    let merged = db
        .upsert_custom_journal(&CustomJournalInput {
            name: "American Political Science Review".to_string(),
            name_zh: String::new(),
            language: "en".to_string(),
            issn: "00030554".to_string(),
            publisher: String::new(),
            tier: "核心收录".to_string(),
            jcr_quartile: "Q1".to_string(),
            cas_partition: "1区".to_string(),
            discipline_group_id: "soc".to_string(),
            discipline_group_name: "社会科学".to_string(),
            category_id: "pol".to_string(),
            category_name: "政治学".to_string(),
            category_short: "政治学".to_string(),
            sub_discipline: String::new(),
            official_url: String::new(),
            external_indexes: vec!["ESCI".to_string()],
        })
        .expect("merge by issn");
    assert_eq!(db.count_all_journals().unwrap(), before_total);
    assert!(merged.external_indexes.contains(&"SSCI".to_string()));
    assert!(merged.external_indexes.contains(&"ESCI".to_string()));
}

#[test]
fn milestone1_crud_and_restart_persistence_lifecycle() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "folio-rs-e2e-restart-{}",
        Uuid::new_v4().simple()
    ));

    let todo_keep_id: String;
    let todo_del_id: String;
    let idea_keep_id: String;

    // 第一次启动客户端实例：增、改、删双轨待办与灵感，切换暗色主题，编辑学者档案
    {
        let (mut db, paths) =
            FolioDb::open_with_paths(Some(tmp_dir.clone())).expect("first launch");
        assert!(paths.db_path.exists());
        assert!(paths.attachments_dir.exists());
        assert!(paths.backups_dir.exists());

        db.set_theme_mode(ThemeMode::Dark).unwrap();
        db.update_scholar_profile(
            "王明远",
            "faculty",
            "副教授",
            "历史学博士",
            "示例大学人文学院",
            "明清社会经济史",
        )
        .unwrap();

        let t1 = db
            .create_todo(&NewTodoInput {
                title: "初版待办标题".to_string(),
                description: "初版说明".to_string(),
                priority: TodoPriority::Medium,
                is_today_focus: false,
                due_date: Some("2026-12-15".to_string()),
                deadline_type: DeadlineType::Internal,
                visibility: Visibility::Private,
                tags: vec!["年度考核".to_string()],
                ..Default::default()
            })
            .unwrap();
        todo_keep_id = t1.id.clone();

        // 修改待办为红标·官方硬截止 + 高优 + 今日焦点
        db.update_todo(
            &todo_keep_id,
            &UpdateTodoInput {
                title: "正式提交国家社科年度进展报告".to_string(),
                description: "科研处系统盖章上传".to_string(),
                priority: TodoPriority::High,
                is_today_focus: true,
                planned_date: Some("2026-12-13".to_string()),
                due_date: Some("2026-12-14".to_string()),
                deadline_type: DeadlineType::Official,
                visibility: Visibility::Private,
            },
        )
        .unwrap();

        // 新建第二条待办并执行软删除
        let t2 = db
            .create_todo(&NewTodoInput {
                title: "临时待删除待办".to_string(),
                ..Default::default()
            })
            .unwrap();
        todo_del_id = t2.id.clone();
        db.soft_delete_todo(&todo_del_id).unwrap();

        // 新建选题灵感、修改阶段、置顶并追加批注
        let idea = db
            .create_idea(&NewIdeaInput {
                title: "淮扬运河城镇商业账簿与近代信用网络".to_string(),
                problem_statement: "传统研究偏重宏观盐政，缺乏商号微观账簿实证".to_string(),
                intended_output: "国家社科申报选题".to_string(),
                tags: vec!["运河史".to_string(), "经济史".to_string()],
                ..Default::default()
            })
            .unwrap();
        idea_keep_id = idea.id.clone();
        db.update_idea(
            &idea_keep_id,
            &UpdateIdeaInput {
                title: idea.title,
                problem_statement: idea.problem_statement,
                feasibility_note: "扬州档案馆藏 42 册光绪年间商号流水账已编目".to_string(),
                intended_output: "国家社科申报选题".to_string(),
                source_note: "档案馆田野调查".to_string(),
                maturity_stage: "框架成型".to_string(),
                visibility: Visibility::Private,
            },
        )
        .unwrap();
        db.toggle_idea_pin(&idea_keep_id).unwrap();
        db.add_idea_comment(&idea_keep_id, "可结合 GIS 重建运河沿线银钱汇兑节点")
            .unwrap();
    }

    // 第二次重启客户端实例：验证所有增删改状态、主题、学者档案、回收站与 Cmd+K 检索 100% 持久化保留
    {
        let (db, _) = FolioDb::open_with_paths(Some(tmp_dir.clone())).expect("second launch");
        assert_eq!(db.theme_mode().unwrap(), ThemeMode::Dark);
        let scholar = db.scholar_profile().unwrap();
        assert_eq!(scholar.name, "王明远");
        assert_eq!(scholar.affiliation, "示例大学人文学院");

        let active_todos = db.list_todos(true).unwrap();
        assert_eq!(active_todos.len(), 1);
        assert_eq!(active_todos[0].id, todo_keep_id);
        assert_eq!(active_todos[0].title, "正式提交国家社科年度进展报告");
        assert_eq!(active_todos[0].deadline_type, DeadlineType::Official);
        assert_eq!(active_todos[0].priority, TodoPriority::High);
        assert!(active_todos[0].is_today_focus);
        assert_eq!(active_todos[0].status, TodoStatus::Open);

        let ideas = db.list_ideas().unwrap();
        assert_eq!(ideas.len(), 1);
        assert_eq!(ideas[0].id, idea_keep_id);
        assert_eq!(ideas[0].maturity_stage, "框架成型");
        assert!(ideas[0].is_pinned);
        assert_eq!(ideas[0].comments.len(), 1);

        // 软删除的待办躺在回收站且可一键恢复
        let trash = db.list_trash_items().unwrap();
        assert_eq!(trash.len(), 1);
        assert_eq!(trash[0].id, todo_del_id);
        db.restore_trash_item("todo", &todo_del_id).unwrap();
        assert_eq!(db.list_todos(true).unwrap().len(), 2);

        // Cmd+K 全局检索覆盖外围模块（教学/动态）及持久化实体
        let hits = db.global_search("运河城镇", 5).unwrap();
        assert!(hits.iter().any(|h| h.kind == SearchEntityKind::Idea));
        let feed_nav = db.global_search("rss", 5).unwrap();
        assert!(feed_nav.iter().any(|h| h.target_route == NavRoute::Feeds));
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

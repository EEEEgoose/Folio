use dioxus::prelude::*;
use folio_core::{
    BOOK_CHAPTER_STATUSES, LedgerEntityType, LedgerStage, map_writing_stage, NewBookChapterInput,
    NewSubmissionRoundInput, NewWritingInput, Project, SUBMISSION_RESULTS, SUBMISSION_STAGES,
    Visibility, Writing, WritingFundingLink, WritingType,
};

use crate::state::AppStore;
use crate::views::groups::EntityAttachmentsPanel;
use crate::views::topic_stream::{TimelineEventsPanel, TopicThoughtStreamPanel};
use crate::views::zotero::ZoteroLinksPanel;

#[component]
pub fn WritingsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut type_filter = use_signal(|| "all".to_string());
    let mut stage_filter = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);
    let mut active_writing_id = use_signal(|| Option::<String>::None);
    let mut show_create_modal = use_signal(|| false);

    let pending_jump = store.entity_jump_id.read().clone();
    if let Some(jid) = pending_jump {
        store.entity_jump_id.set(None);
        active_writing_id.set(Some(jid));
    }

    let (writings, rounds_map, projects, research_lines) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_writings().unwrap_or_default(),
            db.list_all_submission_rounds_map().unwrap_or_default(),
            db.list_projects().unwrap_or_default(),
            db.research_lines().unwrap_or_default(),
        )
    };

    let wip_count = writings
        .iter()
        .filter(|w| {
            w.is_active_focus
                && !matches!(
                    map_writing_stage(&w.status),
                    LedgerStage::Done | LedgerStage::Wait
                )
        })
        .count();
    let wait_count = writings
        .iter()
        .filter(|w| map_writing_stage(&w.status) == LedgerStage::Wait)
        .count();

    let q_lower = query.read().trim().to_lowercase();
    let filtered: Vec<Writing> = writings
        .iter()
        .filter(|w| {
            if *type_filter.read() != "all" && w.writing_type.as_str() != *type_filter.read() {
                return false;
            }
            let st = map_writing_stage(&w.status);
            if *stage_filter.read() != "all" && st.as_str() != *stage_filter.read() {
                return false;
            }
            if !q_lower.is_empty() {
                let hit = w.title.to_lowercase().contains(&q_lower)
                    || w.short_code.to_lowercase().contains(&q_lower)
                    || w.venue_tier_note.to_lowercase().contains(&q_lower)
                    || w.research_line.to_lowercase().contains(&q_lower)
                    || w.abstract_draft.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let selected_writing = active_writing_id
        .read()
        .as_ref()
        .and_then(|wid| writings.iter().find(|w| &w.id == wid).cloned());

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "写作管理（GB/T 7714 全文体）" }
                        span { class: "pill pill-brand", "共 {writings.len()} 篇/部" }
                        span { class: "pill pill-warning", "主攻 WIP {wip_count} / 2" }
                        span { class: "pill pill-internal", "外审/报送等待 {wait_count}" }
                    }
                    p { class: "page-subtitle",
                        "涵盖期刊论文 [J]、图书译著 [M]（分章字数汇总）、资政报告 [R]、学位论文 [D]、报纸理论 [N] 与会议论文 [C]"
                    }
                }
                button {
                    class: "ws-btn-primary",
                    onclick: move |_| show_create_modal.set(true),
                    "+ 新建写作任务"
                }
            }

            // 筛选面板
            div { class: "ws-card jr-filter-panel",
                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "文体分类" }
                    button {
                        class: if *type_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| type_filter.set("all".to_string()),
                        "全部 ({writings.len()})"
                    }
                    for wt in WritingType::ALL {
                        {
                            let wt_val = wt.as_str().to_string();
                            let cnt = writings.iter().filter(|w| w.writing_type == *wt).count();
                            rsx! {
                                button {
                                    key: "wt-{wt_val}",
                                    class: if *type_filter.read() == wt_val { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| type_filter.set(wt_val.clone()),
                                    "[{wt.gbt_code()}] {wt.label_zh()} ({cnt})"
                                }
                            }
                        }
                    }
                }
                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "管线阶段" }
                    button {
                        class: if *stage_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| stage_filter.set("all".to_string()),
                        "全部阶段"
                    }
                    for st in [
                        LedgerStage::Todo,
                        LedgerStage::Wait,
                        LedgerStage::Plan,
                        LedgerStage::Done,
                        LedgerStage::Hold,
                    ] {
                        {
                            let sv = st.as_str().to_string();
                            let cnt = writings.iter().filter(|w| map_writing_stage(&w.status) == st).count();
                            rsx! {
                                button {
                                    key: "stg-{sv}",
                                    class: if *stage_filter.read() == sv { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| stage_filter.set(sv.clone()),
                                    "{st.label_zh()} ({cnt})"
                                }
                            }
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr auto; gap: 8px;",
                    input {
                        class: "ws-input",
                        placeholder: "输入稿件标题、短编号（如 E1、C2、T1）、目标期刊级别或研究主线检索...",
                        value: "{query}",
                        oninput: move |e| query.set(e.value())
                    }
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            type_filter.set("all".to_string());
                            stage_filter.set("all".to_string());
                            query.set(String::new());
                        },
                        "重置"
                    }
                }
            }

            // 写作列表表格卡片
            div { class: "ws-card jr-table-card",
                div { class: "jr-table-status",
                    span { "当前匹配 {filtered.len()} / {writings.len()} 项写作任务（点击任一稿件维护投审稿轮次、专著章节或话题想法流）" }
                }
                div { class: "jr-table-scroll",
                    table { class: "jr-table",
                        thead {
                            tr {
                                th { style: "width: 36px;", "WIP" }
                                th { "编号 / 稿件题目" }
                                th { "文体 / 状态" }
                                th { "字数 / 轮次" }
                                th { "双轨节点 / 资助课题" }
                                th { style: "text-align: right;", "操作" }
                            }
                        }
                        tbody {
                            if filtered.is_empty() {
                                tr {
                                    td {
                                        colspan: "6",
                                        style: "padding: 36px 16px; text-align: center; color: var(--text-muted);",
                                        "未找到匹配的写作稿件。"
                                    }
                                }
                            } else {
                                for w in filtered {
                                    {
                                        let wid_wip = w.id.clone();
                                        let wid_open = w.id.clone();
                                        let wid_btn = w.id.clone();
                                        let w_rounds = rounds_map.get(&w.id);
                                        let round_cnt = w_rounds.map(|r| r.len()).unwrap_or(0);
                                        let latest_venue = w_rounds
                                            .and_then(|rs| rs.last())
                                            .map(|r| r.journal_name.clone())
                                            .unwrap_or_default();
                                        let stage = map_writing_stage(&w.status);
                                        let st_cls = match stage {
                                            LedgerStage::Done => "pill pill-success",
                                            LedgerStage::Wait => "pill pill-internal",
                                            LedgerStage::Todo => "pill pill-brand",
                                            LedgerStage::Plan => "pill pill-warning",
                                            LedgerStage::Hold => "pill pill-muted",
                                        };

                                        rsx! {
                                            tr { key: "{w.id}",
                                                td {
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: if w.is_active_focus { "color: var(--brand); font-size: 15px;" } else { "color: var(--text-muted); font-size: 15px;" },
                                                        title: "切换主攻 WIP（上限 2 篇）",
                                                        onclick: move |_| {
                                                            let res = store.db.read().borrow().toggle_writing_active_focus(&wid_wip);
                                                            match res {
                                                                Ok(_) => store.bump(),
                                                                Err(e) => store.show_toast(e.to_string()),
                                                            }
                                                        },
                                                        if w.is_active_focus { "🔥" } else { "☆" }
                                                    }
                                                }
                                                td {
                                                    style: "cursor: pointer; max-width: 440px;",
                                                    onclick: move |_| active_writing_id.set(Some(wid_open.clone())),
                                                    div { style: "display: flex; align-items: center; gap: 6px; flex-wrap: wrap;",
                                                        if !w.short_code.is_empty() {
                                                            span { class: "folio-version-pill", "{w.short_code}" }
                                                        }
                                                        span { style: "font-weight: 600;", "{w.title}" }
                                                    }
                                                    div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 2px;",
                                                        if !w.research_line.is_empty() {
                                                            "主线：{w.research_line} "
                                                        }
                                                        if !latest_venue.is_empty() {
                                                            "· 载体：{latest_venue} "
                                                        } else if !w.venue_tier_note.is_empty() {
                                                            "· {w.venue_tier_note} "
                                                        }
                                                        if !w.next_action.is_empty() {
                                                            "· 下一步：{w.next_action}"
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-direction: column; gap: 4px;",
                                                        span { class: "pill pill-muted", style: "width: fit-content;",
                                                            "[{w.writing_type.gbt_code()}] {w.writing_type.label_zh()}"
                                                        }
                                                        span { class: "{st_cls}", style: "width: fit-content;", "{w.status}" }
                                                    }
                                                }
                                                td {
                                                    div { style: "font-size: 12.5px;",
                                                        "{w.current_words} / {w.target_words} 字"
                                                    }
                                                    div { style: "font-size: 11.5px; color: var(--text-muted);",
                                                        if round_cnt > 0 {
                                                            "投审 {round_cnt} 轮"
                                                        } else if w.estimated_weeks > 0 {
                                                            "预计 {w.estimated_weeks} 周"
                                                        } else {
                                                            "—"
                                                        }
                                                        if w.assessment_points > 0 {
                                                            " · {w.assessment_points}分"
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-wrap: wrap; gap: 4px;",
                                                        if let Some(od) = &w.official_deadline {
                                                            span { class: "pill pill-official", "🔴 {od}" }
                                                        }
                                                        if let Some(id_dt) = &w.internal_target_date {
                                                            span { class: "pill pill-internal", "🔵 {id_dt}" }
                                                        }
                                                        for fl in &w.funding_links {
                                                            span { class: "pill pill-purple", "资助#{fl.rank} {fl.project_title.chars().take(10).collect::<String>()}" }
                                                        }
                                                        if w.promoted_achievement_id.is_some() {
                                                            span { class: "pill pill-success", "✓ 已入成果库" }
                                                        }
                                                    }
                                                }
                                                td { style: "text-align: right; white-space: nowrap;",
                                                    button {
                                                        class: "ws-btn-secondary",
                                                        style: "padding: 4px 10px; font-size: 12px;",
                                                        onclick: move |_| active_writing_id.set(Some(wid_btn.clone())),
                                                        "详情 / 轮次"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if *show_create_modal.read() {
                WritingFormModal {
                    existing: None,
                    projects: projects.clone(),
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| show_create_modal.set(false),
                }
            }

            if let Some(wrt) = selected_writing {
                WritingDetailDrawer {
                    key: "{wrt.id}",
                    writing: wrt,
                    projects,
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| active_writing_id.set(None),
                }
            }
        }
    }
}

#[component]
fn WritingDetailDrawer(
    writing: Writing,
    projects: Vec<Project>,
    research_lines: Vec<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let is_book = writing.writing_type == WritingType::Book;
    let mut tab = use_signal(|| if is_book { "chapters" } else { "rounds" }.to_string());
    let mut show_edit = use_signal(|| false);

    // 新增投稿轮次状态
    let mut sr_journal = use_signal(String::new);
    let mut sr_sub_at = use_signal(AppStore::today_ymd);
    let mut sr_stage = use_signal(|| "初审".to_string());
    let mut sr_result = use_signal(|| "审稿中".to_string());
    let mut sr_rev_due = use_signal(String::new);
    let mut sr_comments = use_signal(String::new);

    // 新增专著章节状态
    let mut ch_num = use_signal(|| "1".to_string());
    let mut ch_title = use_signal(String::new);
    let mut ch_plan = use_signal(|| "20000".to_string());
    let mut ch_actual = use_signal(|| "0".to_string());
    let mut ch_status = use_signal(|| "初稿".to_string());

    let (rounds, chapters) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_submission_rounds(&writing.id).unwrap_or_default(),
            db.list_book_chapters(&writing.id).unwrap_or_default(),
        )
    };

    let wid_prom = writing.id.clone();
    let wid_del = writing.id.clone();
    let wid_sr = writing.id.clone();
    let wid_ch = writing.id.clone();
    let author_default = writing.lead_author_name.clone();

    rsx! {
        div {
            class: "drawer-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "drawer-panel",
                style: "max-width: 640px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "drawer-header",
                    div {
                        div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 6px;",
                            if !writing.short_code.is_empty() {
                                span { class: "folio-version-pill", "{writing.short_code}" }
                            }
                            span { class: "pill pill-muted", "[{writing.writing_type.gbt_code()}] {writing.writing_type.label_zh()}" }
                            span { class: "pill pill-brand", "{writing.status}" }
                            span { class: "pill pill-internal", "{writing.current_words} / {writing.target_words} 字" }
                            {
                                let wvis = writing.visibility;
                                rsx! {
                                    span {
                                        class: if wvis.is_cloud_synced() { "pill pill-purple" } else { "pill pill-muted" },
                                        "{wvis.short_badge_zh()}"
                                    }
                                }
                            }
                        }
                        h3 { style: "margin: 0; font-size: 16.5px;", "{writing.title}" }
                    }
                    button { class: "icon-btn", onclick: move |_| on_close.call(()), "×" }
                }

                div { style: "padding: 10px 20px; border-bottom: 1px solid var(--border-light); background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px;",
                    div { class: "seg-tabs",
                        button {
                            class: if *tab.read() == "rounds" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("rounds".to_string()),
                            "📮 投审稿轮次 ({rounds.len()})"
                        }
                        if is_book {
                            button {
                                class: if *tab.read() == "chapters" { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| tab.set("chapters".to_string()),
                                "📚 专著分章 ({chapters.len()})"
                            }
                        }
                        button {
                            class: if *tab.read() == "thoughts" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("thoughts".to_string()),
                            "💭 话题想法流"
                        }
                        button {
                            class: if *tab.read() == "timeline" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("timeline".to_string()),
                            "⏱ 时间轴"
                        }
                    }
                    div { style: "display: flex; gap: 6px;",
                        button {
                            class: "ws-btn-secondary",
                            style: "padding: 4px 9px; font-size: 12px;",
                            onclick: move |_| show_edit.set(true),
                            "编辑稿件"
                        }
                        button {
                            class: "ws-btn-primary",
                            style: "padding: 4px 10px; font-size: 12px;",
                            onclick: move |_| {
                                let res = store.db.read().borrow_mut().promote_writing_to_achievement(&wid_prom, None, None);
                                match res {
                                    Ok(ach) => {
                                        store.bump();
                                        store.show_toast(format!("已转入成果认定库：{}", ach.title));
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            if writing.promoted_achievement_id.is_some() { "✓ 已入成果库" } else { "🏆 转入成果库" }
                        }
                        button {
                            class: "ws-btn-ghost",
                            style: "color: var(--danger);",
                            onclick: move |_| {
                                if store.db.read().borrow_mut().soft_delete_writing(&wid_del).is_ok() {
                                    store.bump();
                                    store.show_toast("稿件已移入回收站");
                                    on_close.call(());
                                }
                            },
                            "删除"
                        }
                    }
                }

                div { class: "drawer-body",
                    if !writing.abstract_draft.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 10px 12px; margin-bottom: 14px; font-size: 12.5px; white-space: pre-wrap; color: var(--text-secondary);",
                            "{writing.abstract_draft}"
                        }
                    }

                    if *tab.read() == "rounds" {
                        // 记录新投稿轮次
                        div { class: "ws-card", style: "padding: 12px 14px; margin-bottom: 14px;",
                            div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                                "+ 记录投审稿轮次（自动匹配 678 校定/外文期刊级别并同步稿件状态）"
                            }
                            div { class: "form-grid-2",
                                input {
                                    class: "ws-input",
                                    placeholder: "目标期刊名（如 历史研究 / Disasters）",
                                    value: "{sr_journal}",
                                    oninput: move |e| sr_journal.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    r#type: "date",
                                    value: "{sr_sub_at}",
                                    oninput: move |e| sr_sub_at.set(e.value())
                                }
                            }
                            div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 8px; margin-top: 8px;",
                                select {
                                    class: "ws-select",
                                    value: "{sr_stage}",
                                    onchange: move |e| sr_stage.set(e.value()),
                                    for st in SUBMISSION_STAGES {
                                        option { value: "{st}", "{st}" }
                                    }
                                }
                                select {
                                    class: "ws-select",
                                    value: "{sr_result}",
                                    onchange: move |e| sr_result.set(e.value()),
                                    for rs in SUBMISSION_RESULTS {
                                        option { value: "{rs}", "{rs}" }
                                    }
                                }
                                input {
                                    class: "ws-input",
                                    placeholder: "退修截止 YYYY-MM-DD",
                                    value: "{sr_rev_due}",
                                    oninput: move |e| sr_rev_due.set(e.value())
                                }
                            }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%; margin-top: 8px;",
                                rows: "2",
                                placeholder: "外审专家意见摘要或编辑部反馈备注...",
                                value: "{sr_comments}",
                                oninput: move |e| sr_comments.set(e.value())
                            }
                            div { style: "display: flex; justify-content: flex-end; margin-top: 8px;",
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 12px; font-size: 12px;",
                                    onclick: move |_| {
                                        let sub_s = sr_sub_at.read().trim().to_string();
                                        let rev_s = sr_rev_due.read().trim().to_string();
                                        let res = store.db.read().borrow_mut().add_submission_round(
                                            &wid_sr,
                                            &NewSubmissionRoundInput {
                                                journal_name: sr_journal.read().clone(),
                                                submitted_at: if sub_s.is_empty() { None } else { Some(sub_s) },
                                                review_stage: sr_stage.read().clone(),
                                                result: sr_result.read().clone(),
                                                revision_deadline: if rev_s.is_empty() { None } else { Some(rev_s) },
                                                reviewer_comments: sr_comments.read().clone(),
                                                ..Default::default()
                                            },
                                        );
                                        match res {
                                            Ok(r) => {
                                                sr_journal.set(String::new());
                                                sr_comments.set(String::new());
                                                store.bump();
                                                store.show_toast(format!("已记录第 {} 轮投稿（{}）", r.round_number, r.journal_name));
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "+ 保存投稿轮次"
                                }
                            }
                        }

                        if rounds.is_empty() {
                            div { style: "padding: 20px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                                "尚无投稿轮次记录"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 9px;",
                                for r in rounds {
                                    {
                                        let rid_del = r.id.clone();
                                        let res_cls = match r.result.as_str() {
                                            "正式录用" | "拟录用" => "pill pill-success",
                                            "退稿" | "自行撤稿" => "pill pill-official",
                                            "外审大修" | "外审小修" => "pill pill-warning",
                                            _ => "pill pill-internal",
                                        };
                                        rsx! {
                                            div {
                                                key: "{r.id}",
                                                class: "ws-subtle",
                                                style: "padding: 11px 13px;",
                                                div { style: "display: flex; justify-content: space-between; align-items: center;",
                                                    div { style: "display: flex; align-items: center; gap: 6px; flex-wrap: wrap;",
                                                        strong { "第 {r.round_number} 轮 · 《{r.journal_name}》" }
                                                        if !r.journal_tier_snapshot.is_empty() {
                                                            span { class: "pill pill-brand", "{r.journal_tier_snapshot}" }
                                                        }
                                                        span { class: "pill pill-muted", "{r.review_stage}" }
                                                        span { class: "{res_cls}", "{r.result}" }
                                                    }
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: "color: var(--danger);",
                                                        onclick: move |_| {
                                                            if store.db.read().borrow_mut().delete_submission_round(&rid_del).is_ok() {
                                                                store.bump();
                                                            }
                                                        },
                                                        "删除"
                                                    }
                                                }
                                                div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 4px;",
                                                    "投稿日期："
                                                    if let Some(sa) = &r.submitted_at { "{sa}" } else { "待补录" }
                                                    if let Some(rd) = &r.revision_deadline { " · 🔴 退修截止：{rd}" }
                                                    if let Some(dd) = &r.decision_date { " · 决定日期：{dd}" }
                                                }
                                                if !r.reviewer_comments.is_empty() {
                                                    div { style: "font-size: 12.5px; margin-top: 5px; color: var(--text-secondary);",
                                                        "{r.reviewer_comments}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else if *tab.read() == "chapters" {
                        div { class: "ws-card", style: "padding: 12px 14px; margin-bottom: 14px;",
                            div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                                "+ 新增专著/译著章节（保存后自动汇总全书目标与实际字数）"
                            }
                            div { style: "display: grid; grid-template-columns: 70px 1fr; gap: 8px; margin-bottom: 8px;",
                                input {
                                    class: "ws-input",
                                    r#type: "number",
                                    placeholder: "章号",
                                    value: "{ch_num}",
                                    oninput: move |e| ch_num.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    placeholder: "章节标题",
                                    value: "{ch_title}",
                                    oninput: move |e| ch_title.set(e.value())
                                }
                            }
                            div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr auto; gap: 8px;",
                                input {
                                    class: "ws-input",
                                    r#type: "number",
                                    placeholder: "计划字数",
                                    value: "{ch_plan}",
                                    oninput: move |e| ch_plan.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    r#type: "number",
                                    placeholder: "实际字数",
                                    value: "{ch_actual}",
                                    oninput: move |e| ch_actual.set(e.value())
                                }
                                select {
                                    class: "ws-select",
                                    value: "{ch_status}",
                                    onchange: move |e| ch_status.set(e.value()),
                                    for cs in BOOK_CHAPTER_STATUSES {
                                        option { value: "{cs}", "{cs}" }
                                    }
                                }
                                button {
                                    class: "ws-btn-primary",
                                    onclick: move |_| {
                                        let num = ch_num.read().parse::<i32>().unwrap_or(1);
                                        let res = store.db.read().borrow().add_book_chapter(
                                            &wid_ch,
                                            &NewBookChapterInput {
                                                chapter_number: num,
                                                title: ch_title.read().clone(),
                                                author_name: author_default.clone(),
                                                planned_words: ch_plan.read().parse().unwrap_or(20000),
                                                actual_words: ch_actual.read().parse().unwrap_or(0),
                                                status: ch_status.read().clone(),
                                            },
                                        );
                                        match res {
                                            Ok(_) => {
                                                ch_num.set((num + 1).to_string());
                                                ch_title.set(String::new());
                                                store.bump();
                                                store.show_toast("已添加章节并自动汇总全书字数");
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "添加"
                                }
                            }
                        }

                        for ch in chapters {
                            {
                                let cid_del = ch.id.clone();
                                rsx! {
                                    div {
                                        key: "{ch.id}",
                                        class: "ws-subtle",
                                        style: "padding: 9px 12px; margin-bottom: 7px; display: flex; justify-content: space-between; align-items: center;",
                                        div {
                                            div { style: "font-weight: 600;", "第 {ch.chapter_number} 章 · {ch.title}" }
                                            div { style: "font-size: 12px; color: var(--text-muted); margin-top: 2px;",
                                                "{ch.status} · 实际 {ch.actual_words} / 计划 {ch.planned_words} 字"
                                            }
                                        }
                                        button {
                                            class: "ws-btn-ghost",
                                            style: "color: var(--danger);",
                                            onclick: move |_| {
                                                if store.db.read().borrow().delete_book_chapter(&cid_del).is_ok() {
                                                    store.bump();
                                                }
                                            },
                                            "删除"
                                        }
                                    }
                                }
                            }
                        }
                    } else if *tab.read() == "thoughts" {
                        TopicThoughtStreamPanel {
                            entity_type: "writing".to_string(),
                            entity_id: writing.id.clone(),
                        }
                    } else {
                        TimelineEventsPanel {
                            entity_type: LedgerEntityType::Writing,
                            entity_id: writing.id.clone(),
                            events: writing.events.clone(),
                        }
                    }

                    ZoteroLinksPanel {
                        entity_type: "writing".to_string(),
                        entity_id: writing.id.clone(),
                    }

                    EntityAttachmentsPanel {
                        entity_type: "writing".to_string(),
                        entity_id: writing.id.clone(),
                        visibility: writing.visibility,
                    }
                }
            }

            if *show_edit.read() {
                WritingFormModal {
                    existing: Some(writing),
                    projects,
                    research_lines,
                    on_close: move |_| show_edit.set(false),
                }
            }
        }
    }
}

#[component]
fn WritingFormModal(
    existing: Option<Writing>,
    projects: Vec<Project>,
    research_lines: Vec<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let edit_id = existing.as_ref().map(|w| w.id.clone());
    let is_creating = edit_id.is_none();

    let mut short_code = use_signal(|| existing.as_ref().map(|w| w.short_code.clone()).unwrap_or_default());
    let mut title = use_signal(|| existing.as_ref().map(|w| w.title.clone()).unwrap_or_default());
    let mut wtype = use_signal(|| existing.as_ref().map(|w| w.writing_type).unwrap_or_default());
    let mut status = use_signal(|| {
        existing
            .as_ref()
            .map(|w| w.status.clone())
            .unwrap_or_else(|| WritingType::JournalPaper.statuses()[0].to_string())
    });
    let mut lang = use_signal(|| existing.as_ref().map(|w| w.language.clone()).unwrap_or_else(|| "中文".to_string()));
    let mut cur_words = use_signal(|| existing.as_ref().map(|w| w.current_words.to_string()).unwrap_or_else(|| "0".to_string()));
    let mut tgt_words = use_signal(|| existing.as_ref().map(|w| w.target_words.to_string()).unwrap_or_else(|| "15000".to_string()));
    let mut int_due = use_signal(|| existing.as_ref().and_then(|w| w.internal_target_date.clone()).unwrap_or_default());
    let mut off_due = use_signal(|| existing.as_ref().and_then(|w| w.official_deadline.clone()).unwrap_or_default());
    let mut line = use_signal(|| existing.as_ref().map(|w| w.research_line.clone()).unwrap_or_default());
    let mut tier_note = use_signal(|| existing.as_ref().map(|w| w.venue_tier_note.clone()).unwrap_or_default());
    let mut est_wks = use_signal(|| existing.as_ref().map(|w| w.estimated_weeks.to_string()).unwrap_or_else(|| "0".to_string()));
    let mut pts = use_signal(|| existing.as_ref().map(|w| w.assessment_points.to_string()).unwrap_or_else(|| "0".to_string()));
    let mut pts_conf = use_signal(|| existing.as_ref().map(|w| w.points_confirmed).unwrap_or(false));
    let mut next_act = use_signal(|| existing.as_ref().map(|w| w.next_action.clone()).unwrap_or_default());
    let mut abstract_txt = use_signal(|| existing.as_ref().map(|w| w.abstract_draft.clone()).unwrap_or_default());
    let mut funded_pid = use_signal(|| {
        existing
            .as_ref()
            .and_then(|w| w.funding_links.first().map(|f| f.project_id.clone()))
            .unwrap_or_default()
    });
    let mut vis_sig = use_signal(|| existing.as_ref().map(|w| w.visibility).unwrap_or_default());
    let prev_vis = existing.as_ref().map(|w| w.visibility);

    let cur_wt = *wtype.read();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px; max-height: 86vh; overflow-y: auto;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;",
                    if edit_id.is_some() { "编辑写作任务" } else { "新建写作任务" }
                }
                div { style: "display: grid; grid-template-columns: 100px 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "短编号" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "自动分配",
                            value: "{short_code}",
                            oninput: move |e| short_code.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "稿件标题 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{title}",
                            oninput: move |e| title.set(e.value())
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr 1fr 100px; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "文体分类 (GB/T 7714)" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{cur_wt.as_str()}",
                            onchange: move |e| {
                                if let Ok(wt) = e.value().parse::<WritingType>() {
                                    wtype.set(wt);
                                    status.set(wt.statuses()[0].to_string());
                                    if is_creating {
                                        tgt_words.set(wt.default_target_words().to_string());
                                    }
                                }
                            },
                            for wt in WritingType::ALL {
                                option { value: "{wt.as_str()}", "[{wt.gbt_code()}] {wt.label_zh()}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "当前状态" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{status}",
                            onchange: move |e| status.set(e.value()),
                            for st in cur_wt.statuses() {
                                option { value: "{st}", "{st}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "语种" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{lang}",
                            onchange: move |e| lang.set(e.value()),
                            option { value: "中文", "中文" }
                            option { value: "英文", "英文" }
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "当前字数" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{cur_words}",
                            oninput: move |e| cur_words.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "目标字数" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{tgt_words}",
                            oninput: move |e| tgt_words.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "预估剩余周数" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{est_wks}",
                            oninput: move |e| est_wks.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "🔵 内部计划节点" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "YYYY-MM-DD",
                            value: "{int_due}",
                            oninput: move |e| int_due.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "🔴 官方硬截止 / 退修期限" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "YYYY-MM-DD",
                            value: "{off_due}",
                            oninput: move |e| off_due.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "第一资助关联课题" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{funded_pid}",
                            onchange: move |e| funded_pid.set(e.value()),
                            option { value: "", "未绑定资助课题" }
                            for p in &projects {
                                option { key: "{p.id}", value: "{p.id}",
                                    if !p.short_code.is_empty() { "[{p.short_code}] {p.title}" } else { "{p.title}" }
                                }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "所属研究主线" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            list: "wrt-line-list",
                            value: "{line}",
                            oninput: move |e| line.set(e.value())
                        }
                        datalist { id: "wrt-line-list",
                            for rl in &research_lines {
                                option { value: "{rl}" }
                            }
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr 1fr auto; gap: 10px; align-items: end;",
                    div { class: "form-field",
                        label { class: "form-label", "目标载体级别备注" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 顶级 / SSCI 2区 / 省级采纳",
                            value: "{tier_note}",
                            oninput: move |e| tier_note.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "考核分值" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{pts}",
                            oninput: move |e| pts.set(e.value())
                        }
                    }
                    div { class: "form-field", style: "padding-bottom: 6px;",
                        label { style: "display: inline-flex; align-items: center; gap: 5px; cursor: pointer;",
                            input {
                                r#type: "checkbox",
                                checked: *pts_conf.read(),
                                onchange: move |e| pts_conf.set(e.checked())
                            }
                            "已认定"
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "下一步具体行动" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{next_act}",
                            oninput: move |e| next_act.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "公私边界与课题组可见性" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{vis_sig.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(v) = e.value().parse::<Visibility>() {
                                    vis_sig.set(v);
                                }
                            },
                            option { value: "private", "{Visibility::Private.label_zh()}" }
                            option { value: "lab_shared", "{Visibility::LabShared.label_zh()}" }
                            option { value: "faculty_only", "{Visibility::FacultyOnly.label_zh()}" }
                            option { value: "restricted", "{Visibility::Restricted.label_zh()}" }
                        }
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "摘要草稿 / 前期历程备注" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "3",
                        value: "{abstract_txt}",
                        oninput: move |e| abstract_txt.set(e.value())
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let fpid = funded_pid.read().clone();
                            let funding_links = if let Some(p) = projects.iter().find(|p| p.id == fpid) {
                                vec![WritingFundingLink {
                                    project_id: p.id.clone(),
                                    project_title: p.title.clone(),
                                    approval_number: if p.approval_number.is_empty() { None } else { Some(p.approval_number.clone()) },
                                    rank: 1,
                                }]
                            } else {
                                Vec::new()
                            };
                            let id_s = int_due.read().trim().to_string();
                            let od_s = off_due.read().trim().to_string();

                            let input = NewWritingInput {
                                short_code: short_code.read().clone(),
                                title: title.read().clone(),
                                subtitle: existing.as_ref().map(|w| w.subtitle.clone()).unwrap_or_default(),
                                writing_type: *wtype.read(),
                                status: status.read().clone(),
                                language: lang.read().clone(),
                                target_words: tgt_words.read().parse().unwrap_or(15000),
                                current_words: cur_words.read().parse().unwrap_or(0),
                                co_authors: existing.as_ref().map(|w| w.co_authors.clone()).unwrap_or_default(),
                                funding_links,
                                abstract_draft: abstract_txt.read().clone(),
                                current_blocker: existing.as_ref().map(|w| w.current_blocker.clone()).unwrap_or_default(),
                                next_action: next_act.read().clone(),
                                internal_target_date: if id_s.is_empty() { None } else { Some(id_s) },
                                official_deadline: if od_s.is_empty() { None } else { Some(od_s) },
                                type_meta: existing.as_ref().map(|w| w.type_meta.clone()).unwrap_or_default(),
                                research_line: line.read().clone(),
                                is_active_focus: existing.as_ref().map(|w| w.is_active_focus).unwrap_or(false),
                                estimated_weeks: est_wks.read().parse().unwrap_or(0),
                                assessment_points: pts.read().parse().unwrap_or(0),
                                points_confirmed: *pts_conf.read(),
                                related_codes: existing.as_ref().map(|w| w.related_codes.clone()).unwrap_or_default(),
                                venue_tier_note: tier_note.read().clone(),
                                events: existing.as_ref().map(|w| w.events.clone()).unwrap_or_default(),
                                visibility: *vis_sig.read(),
                            };
                            let next_vis = input.visibility;

                            let res = if let Some(id) = &edit_id {
                                store.db.read().borrow_mut().update_writing(id, &input)
                            } else {
                                store.db.read().borrow_mut().create_writing(&input)
                            };
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    let was_shared = prev_vis.map(|v| v.is_cloud_synced()).unwrap_or(false);
                                    if was_shared && !next_vis.is_cloud_synced() {
                                        store.show_toast("稿件已转为纯本机私密，已排入撤回墓碑清理队友端副本");
                                        store.trigger_sync_now(true);
                                    } else if next_vis.is_cloud_synced() {
                                        store.show_toast("共享稿件已保存并推入课题组同步队列");
                                        store.trigger_sync_now(true);
                                    } else {
                                        store.show_toast("写作稿件已保存（纯本机私密）");
                                    }
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存稿件"
                    }
                }
            }
        }
    }
}

use chrono::NaiveDate;
use dioxus::prelude::*;
use folio_core::{
    DeadlineType, Idea, NavRoute, NewIdeaInput, NewTodoInput, QuickCaptureMode, Todo, TodoPriority,
    TodoStatus, UpdateIdeaInput, UpdateTodoInput, Visibility, IDEA_INTENDED_OUTPUTS,
    IDEA_MATURITY_STAGES,
};

use crate::state::AppStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TodoTabFilter {
    Open,
    Official,
    Internal,
    Overdue,
    All,
}

#[component]
pub fn WorkbenchView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let today = AppStore::today_ymd();
    let today_date = NaiveDate::parse_from_str(&today, "%Y-%m-%d").ok();

    let (scholar, snap) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let scholar = db.scholar_profile().expect("load scholar profile");
        let snap = db.workbench_snapshot(&today).expect("workbench snapshot");
        (scholar, snap)
    };

    // 快速捕手状态
    let mut capture_mode = use_signal(|| QuickCaptureMode::Todo);
    let mut capture_text = use_signal(String::new);
    let mut capture_track = use_signal(|| DeadlineType::Internal);
    let mut capture_priority = use_signal(|| TodoPriority::Medium);
    let mut capture_focus = use_signal(|| false);

    // 待办筛选与新建/编辑弹窗状态
    let mut todo_tab = use_signal(|| TodoTabFilter::Open);
    let mut show_new_todo_modal = use_signal(|| false);
    let mut editing_todo = use_signal(|| Option::<Todo>::None);

    // 新建待办表单状态
    let mut nt_title = use_signal(String::new);
    let mut nt_desc = use_signal(String::new);
    let mut nt_due = use_signal(|| today.clone());
    let mut nt_planned = use_signal(String::new);
    let mut nt_track = use_signal(|| DeadlineType::Internal);
    let mut nt_prio = use_signal(|| TodoPriority::Medium);
    let mut nt_focus = use_signal(|| false);
    let mut nt_vis = use_signal(|| Visibility::Private);

    // 灵感速记表单与编辑弹窗状态
    let mut idea_title = use_signal(String::new);
    let mut idea_problem = use_signal(String::new);
    let mut idea_output = use_signal(|| "期刊论文".to_string());
    let mut editing_idea = use_signal(|| Option::<Idea>::None);

    let submit_quick_capture = move || {
        let raw = capture_text.read().clone();
        if raw.trim().is_empty() {
            return;
        }
        let mode = *capture_mode.read();
        let track = *capture_track.read();
        let prio = *capture_priority.read();
        let focus = *capture_focus.read();
        let today_s = AppStore::today_ymd();

        let res = store
            .db
            .read()
            .borrow_mut()
            .quick_capture(mode, &raw, track, prio, focus, &today_s);
        match res {
            Ok(_) => {
                capture_text.set(String::new());
                capture_focus.set(false);
                store.bump();
                store.show_toast(format!("已录入{}", mode.label_zh()));
            }
            Err(e) => store.show_toast(format!("录入失败：{e}")),
        }
    };

    let filtered_todos: Vec<Todo> = snap
        .all_todos
        .iter()
        .filter(|t| match *todo_tab.read() {
            TodoTabFilter::Open => t.status == TodoStatus::Open,
            TodoTabFilter::Official => {
                t.status == TodoStatus::Open && t.deadline_type == DeadlineType::Official
            }
            TodoTabFilter::Internal => {
                t.status == TodoStatus::Open && t.deadline_type == DeadlineType::Internal
            }
            TodoTabFilter::Overdue => {
                if t.status != TodoStatus::Open {
                    return false;
                }
                match (&t.due_date, today_date) {
                    (Some(ds), Some(td)) => NaiveDate::parse_from_str(ds, "%Y-%m-%d")
                        .map(|d| d < td)
                        .unwrap_or(false),
                    _ => false,
                }
            }
            TodoTabFilter::All => true,
        })
        .cloned()
        .collect();

    rsx! {
        div {
            // 顶部标题栏
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "今日工作台 · {scholar.name}" }
                        if snap.official_14d_count > 0 || snap.overdue_count > 0 {
                            span { class: "pill pill-official",
                                "● {snap.official_14d_count} 项官方硬截止临近"
                                if snap.overdue_count > 0 {
                                    " · {snap.overdue_count} 项逾期"
                                }
                            }
                        } else {
                            span { class: "pill pill-success", "● 未来 14 天无官方红线预警" }
                        }
                        if snap.streak_days > 0 {
                            span { class: "pill pill-brand", "连续推进 {snap.streak_days} 天" }
                        }
                    }
                    p { class: "page-subtitle",
                        "{snap.today} · 本地优先单机零延迟科研驾驶舱（双轨截止待办 + 选题灵感速记）"
                    }
                }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| store.navigate(NavRoute::Journals),
                        "浏览 678 校定期刊目录"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            nt_title.set(String::new());
                            nt_desc.set(String::new());
                            nt_due.set(AppStore::today_ymd());
                            nt_planned.set(String::new());
                            nt_track.set(DeadlineType::Internal);
                            nt_prio.set(TodoPriority::Medium);
                            nt_focus.set(false);
                            nt_vis.set(Visibility::Private);
                            show_new_todo_modal.set(true);
                        },
                        "+ 新建双轨待办"
                    }
                }
            }

            // 第一层：12 列不对称 Bento 驾驶舱
            div { class: "wb-bento-top",
                // 左卡（5/12）：紧迫态势与 14 天节点雷达
                div { class: "wb-hero-card",
                    div {
                        div { class: "wb-hero-head",
                            span { class: "wb-hero-title", "紧迫态势与 14 天双轨节点雷达" }
                            div { style: "display: flex; gap: 6px; font-size: 11px;",
                                span {
                                    style: "padding: 2px 7px; border-radius: 999px; background: rgba(255,255,255,0.14);",
                                    "3天内 {snap.within_3d_count}"
                                }
                                span {
                                    style: "padding: 2px 7px; border-radius: 999px; background: rgba(255,255,255,0.14);",
                                    "14天共 {snap.official_14d_count + snap.internal_14d_count}"
                                }
                            }
                        }
                        div { class: "wb-hero-kpis",
                            div { class: "wb-hero-kpi-box",
                                div { class: "wb-hero-kpi-num ws-serif-num", style: "color: #ffb3b7;", "{snap.official_14d_count}" }
                                div { class: "wb-hero-kpi-label", "红标·官方硬截止" }
                            }
                            div { class: "wb-hero-kpi-box",
                                div { class: "wb-hero-kpi-num ws-serif-num", style: "color: #c2daf8;", "{snap.internal_14d_count}" }
                                div { class: "wb-hero-kpi-label", "蓝标·内部节点" }
                            }
                            div { class: "wb-hero-kpi-box",
                                div { class: "wb-hero-kpi-num ws-serif-num", "{snap.open_todo_count}" }
                                div { class: "wb-hero-kpi-label", "进行中（高优 {snap.high_priority_open_count}）" }
                            }
                            div { class: "wb-hero-kpi-box",
                                div { class: "wb-hero-kpi-num ws-serif-num", "{snap.overdue_count}" }
                                div { class: "wb-hero-kpi-label", "待清理逾期" }
                            }
                        }
                    }

                    // 14 天每日柱状雷达条
                    div {
                        div { class: "wb-radar-strip",
                            for slot in &snap.radar_14d {
                                {
                                    let total = slot.official_count + slot.internal_count;
                                    let bar_h = match total {
                                        0 => 6,
                                        1 => 18,
                                        2 => 26,
                                        _ => 34,
                                    };
                                    let bar_bg = if slot.official_count > 0 {
                                        "#ff9ea3"
                                    } else if slot.internal_count > 0 {
                                        "rgba(194, 218, 248, 0.88)"
                                    } else {
                                        "rgba(255, 255, 255, 0.18)"
                                    };
                                    rsx! {
                                        div {
                                            key: "{slot.date}",
                                            class: "wb-radar-slot",
                                            title: "{slot.date}：官方硬截止 {slot.official_count} / 内部节点 {slot.internal_count}",
                                            div {
                                                class: "wb-radar-bar",
                                                style: "height: {bar_h}px; background: {bar_bg};"
                                            }
                                            span { class: "wb-radar-day", "{slot.day_label}" }
                                        }
                                    }
                                }
                            }
                        }
                        if !snap.nearest_deadlines.is_empty() {
                            div { style: "margin-top: 9px; display: flex; flex-direction: column; gap: 4px; font-size: 12px;",
                                for (item, days_left) in snap.nearest_deadlines.iter().take(2) {
                                    {
                                        let dot_color = if item.deadline_type == DeadlineType::Official { "#ff9ea3" } else { "#b3cef2" };
                                        let day_txt = if *days_left < 0 {
                                            format!("已逾期 {} 天", -days_left)
                                        } else if *days_left == 0 {
                                            "今天截止".to_string()
                                        } else {
                                            format!("{days_left} 天后")
                                        };
                                        rsx! {
                                            div {
                                                key: "near-{item.id}",
                                                style: "display: flex; justify-content: space-between; gap: 8px; color: rgba(255,245,245,0.92);",
                                                span { style: "overflow: hidden; text-overflow: ellipsis; white-space: nowrap;",
                                                    span { style: "color: {dot_color}; margin-right: 5px;", "●" }
                                                    "{item.title}"
                                                }
                                                span { style: "flex-shrink: 0; opacity: 0.85;", "{day_txt}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 中卡（4/12）：近 21 天科研推进热力
                div { class: "ws-card wb-bento-card",
                    div {
                        div { class: "wb-card-title-row",
                            span { class: "wb-card-title", "近 21 天科研推进热力" }
                            span { class: "pill pill-success", "近 7 天日志 {snap.weekly_log_count} 篇" }
                        }
                        div { class: "wb-heatmap-grid",
                            for cell in &snap.heatmap_21d {
                                {
                                    let cls = format!(
                                        "wb-heat-cell lv-{}{}",
                                        cell.level,
                                        if cell.is_today { " today" } else { "" }
                                    );
                                    rsx! {
                                        div {
                                            key: "{cell.date}",
                                            class: "{cls}",
                                            title: "{cell.date} · 推进积分 {cell.score}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { style: "display: flex; justify-content: space-between; font-size: 12px; color: var(--text-secondary); padding-top: 8px; border-top: 1px solid var(--border-light);",
                        span { "活跃灵感池：" strong { class: "ws-serif-num", style: "color: var(--text-primary);", "{snap.active_idea_count}" } " 项" }
                        span { "累计完成待办：" strong { class: "ws-serif-num", style: "color: var(--text-primary);", "{snap.done_todo_count}" } " 项" }
                    }
                }

                // 右卡（3/12）：科研四件套管线与考核总账脉搏
                div { class: "ws-card wb-bento-card",
                    div {
                        div { class: "wb-card-title-row",
                            span { class: "wb-card-title", "科研管线与考核总账" }
                            button {
                                class: "ws-btn-ghost",
                                style: "padding: 2px 6px;",
                                onclick: move |_| store.navigate(NavRoute::Ledger),
                                "总账 →"
                            }
                        }
                        div { style: "display: flex; flex-direction: column; gap: 7px; margin-top: 4px; font-size: 12.5px;",
                            div {
                                class: "ws-subtle",
                                style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; cursor: pointer;",
                                onclick: move |_| store.navigate(NavRoute::Ledger),
                                span { style: "color: var(--text-secondary);", "考核已认定 / 含待认" }
                                if snap.score_summary.has_profile {
                                    strong { class: "ws-serif-num", style: "font-size: 14.5px; color: var(--success);",
                                        "{snap.score_summary.sure} / {snap.score_summary.confirmed_plus_pending} {snap.score_summary.metric_unit}"
                                    }
                                } else {
                                    span { style: "font-size: 12px; color: var(--brand);", "去配置/导入 →" }
                                }
                            }
                            div {
                                class: "ws-subtle",
                                style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; cursor: pointer;",
                                onclick: move |_| store.navigate(NavRoute::Projects),
                                span { style: "color: var(--text-secondary);", "课题项目（在研/总数）" }
                                strong { class: "ws-serif-num", "{snap.active_project_count} / {snap.project_count} 项" }
                            }
                            div {
                                class: "ws-subtle",
                                style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; cursor: pointer;",
                                onclick: move |_| store.navigate(NavRoute::Writings),
                                span { style: "color: var(--text-secondary);", "写作管线 / 已发成果" }
                                strong { class: "ws-serif-num",
                                    "{snap.writing_count} 篇（在审 {snap.in_review_writing_count}）· 成果 {snap.achievement_count}"
                                }
                            }
                        }
                    }
                    div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 8px; display: flex; justify-content: space-between;",
                        span { "校定期刊 {snap.rep_journal_count} / 全库 {snap.total_journal_count}" }
                        span { "Outbox {snap.outbox_pending_count}" }
                    }
                }
            }

            // 第二层：统一快速捕手（Quick Capture）
            div { class: "ws-card wb-capture-card",
                div { class: "wb-capture-top",
                    div { style: "display: flex; align-items: center; gap: 10px; flex-wrap: wrap;",
                        span { style: "font-weight: 600; font-size: 13.5px;", "⚡ 快速捕手" }
                        div { class: "seg-tabs",
                            for m in [QuickCaptureMode::Todo, QuickCaptureMode::Idea, QuickCaptureMode::ResearchLog] {
                                button {
                                    class: if *capture_mode.read() == m { "seg-tab active" } else { "seg-tab" },
                                    onclick: move |_| capture_mode.set(m),
                                    "{m.label_zh()}"
                                }
                            }
                        }
                    }
                    span { style: "font-size: 11.5px; color: var(--text-muted);",
                        "速记语法：!12-25 或 !2026-12-25 设日期 · !硬 设官方红标 · #标签 · @关联课题/稿件"
                    }
                }
                div { class: "wb-capture-form",
                    input {
                        class: "ws-input wb-capture-input",
                        placeholder: match *capture_mode.read() {
                            QuickCaptureMode::Todo => "例如：提交《历史研究》外审退修稿 !12-20 !硬 #退修 @近代江南",
                            QuickCaptureMode::Idea => "例如：晚清江北运河漕运转型中的基层绅商博弈 #清史 #国家社科储备",
                            QuickCaptureMode::ResearchLog => "例如：完成第三章地方档案史料核校与脚注补齐 #档案核校 @书稿",
                        },
                        value: "{capture_text}",
                        oninput: move |e| capture_text.set(e.value()),
                        onkeydown: {
                            let mut submit = submit_quick_capture;
                            move |e| {
                                if e.key() == Key::Enter {
                                    submit();
                                }
                            }
                        }
                    }
                    if *capture_mode.read() == QuickCaptureMode::Todo {
                        select {
                            class: "ws-select",
                            value: "{capture_track.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(dt) = e.value().parse::<DeadlineType>() {
                                    capture_track.set(dt);
                                }
                            },
                            option { value: "internal", "🔵 蓝标·内部计划节点" }
                            option { value: "official", "🔴 红标·官方硬截止" }
                        }
                        select {
                            class: "ws-select",
                            value: "{capture_priority.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(p) = e.value().parse::<TodoPriority>() {
                                    capture_priority.set(p);
                                }
                            },
                            option { value: "high", "高优" }
                            option { value: "medium", "常规" }
                            option { value: "low", "低优" }
                        }
                        label {
                            style: "display: inline-flex; align-items: center; gap: 4px; font-size: 12.5px; color: var(--text-secondary); cursor: pointer;",
                            input {
                                r#type: "checkbox",
                                checked: *capture_focus.read(),
                                onchange: move |e| capture_focus.set(e.checked())
                            }
                            "今日焦点"
                        }
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: {
                            let mut submit = submit_quick_capture;
                            move |_| submit()
                        },
                        "立即录入"
                    }
                }
            }

            // 第三层：主双栏（左：Top 3 今日焦点 + 双轨截止待办清单；右：灵感速记池 + 近期科研日志）
            div { class: "wb-columns",
                // 左栏：待办闭环
                div { style: "display: flex; flex-direction: column; gap: 16px;",
                    // 今日焦点 Top 3
                    if !snap.focus_todos.is_empty() {
                        div { class: "ws-card", style: "padding: 15px 16px;",
                            div { class: "wb-card-title-row",
                                div { style: "display: flex; align-items: center; gap: 8px;",
                                    span { class: "wb-card-title", "🎯 今日焦点（Top 3）" }
                                    span { class: "pill pill-brand", "{snap.focus_todos.len()} / 3" }
                                }
                                span { style: "font-size: 11.5px; color: var(--text-muted);",
                                    "支持一键「完成并记日志」联动推进热力图"
                                }
                            }
                            for ft in &snap.focus_todos {
                                {
                                    let id_toggle = ft.id.clone();
                                    let id_log = ft.id.clone();
                                    let is_official = ft.deadline_type == DeadlineType::Official;
                                    rsx! {
                                        div { key: "focus-{ft.id}", class: "todo-focus-item",
                                            div { style: "display: flex; align-items: flex-start; gap: 10px; min-width: 0;",
                                                button {
                                                    class: "todo-check",
                                                    title: "标记完成",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow_mut().toggle_todo_status(&id_toggle).is_ok() {
                                                            store.bump();
                                                        }
                                                    },
                                                    ""
                                                }
                                                div { style: "min-width: 0;",
                                                    div { class: "todo-title", "{ft.title}" }
                                                    div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-top: 4px;",
                                                        span {
                                                            class: if is_official { "pill pill-official" } else { "pill pill-internal" },
                                                            if is_official { "● 官方硬截止" } else { "● 内部节点" }
                                                            if let Some(d) = &ft.due_date {
                                                                " {d}"
                                                            }
                                                        }
                                                        if let Some(link) = &ft.linked_entity_title {
                                                            span { class: "pill pill-muted", "@{link}" }
                                                        }
                                                        for tag in &ft.tags {
                                                            span { class: "pill pill-brand", "#{tag}" }
                                                        }
                                                    }
                                                }
                                            }
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 4px 10px; font-size: 12px;",
                                                onclick: move |_| {
                                                    let td = AppStore::today_ymd();
                                                    let res = store.db.read().borrow_mut().complete_todo_with_log(&id_log, &td);
                                                    match res {
                                                        Ok(_) => {
                                                            store.bump();
                                                            store.show_toast("已完成待办并自动记入今日科研日志");
                                                        }
                                                        Err(e) => store.show_toast(format!("操作失败：{e}")),
                                                    }
                                                },
                                                "✓ 完成并记日志"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 双轨截止待办主清单
                    div { class: "ws-card", style: "padding: 15px 16px;",
                        div { class: "wb-card-title-row", style: "flex-wrap: wrap;",
                            span { class: "wb-card-title", "双轨截止待办清单" }
                            div { class: "seg-tabs",
                                button {
                                    class: if *todo_tab.read() == TodoTabFilter::Open { "seg-tab active" } else { "seg-tab" },
                                    onclick: move |_| todo_tab.set(TodoTabFilter::Open),
                                    "进行中 ({snap.open_todo_count})"
                                }
                                button {
                                    class: if *todo_tab.read() == TodoTabFilter::Official { "seg-tab active" } else { "seg-tab" },
                                    onclick: move |_| todo_tab.set(TodoTabFilter::Official),
                                    "🔴 官方硬截止"
                                }
                                button {
                                    class: if *todo_tab.read() == TodoTabFilter::Internal { "seg-tab active" } else { "seg-tab" },
                                    onclick: move |_| todo_tab.set(TodoTabFilter::Internal),
                                    "🔵 内部节点"
                                }
                                if snap.overdue_count > 0 {
                                    button {
                                        class: if *todo_tab.read() == TodoTabFilter::Overdue { "seg-tab active" } else { "seg-tab" },
                                        onclick: move |_| todo_tab.set(TodoTabFilter::Overdue),
                                        "已逾期 ({snap.overdue_count})"
                                    }
                                }
                                button {
                                    class: if *todo_tab.read() == TodoTabFilter::All { "seg-tab active" } else { "seg-tab" },
                                    onclick: move |_| todo_tab.set(TodoTabFilter::All),
                                    "全部"
                                }
                            }
                        }

                        if filtered_todos.is_empty() {
                            div {
                                class: "ws-subtle",
                                style: "padding: 26px 16px; text-align: center; color: var(--text-muted); font-size: 13px;",
                                "当前筛选下暂无待办事项。上方「快速捕手」或右上角「+ 新建双轨待办」可随时录入。"
                            }
                        } else {
                            for item in filtered_todos {
                                {
                                    let is_done = item.status == TodoStatus::Done;
                                    let days_left = item.due_date.as_deref().and_then(|ds| {
                                        let d = NaiveDate::parse_from_str(ds, "%Y-%m-%d").ok()?;
                                        Some((d - today_date?).num_days())
                                    });
                                    let is_official = item.deadline_type == DeadlineType::Official;
                                    let is_urgent_official = !is_done && is_official && days_left.map(|d| d <= 3).unwrap_or(false);

                                    let row_cls = if is_done {
                                        "todo-item is-done"
                                    } else if is_urgent_official {
                                        "todo-item track-official-urgent"
                                    } else if is_official {
                                        "todo-item track-official"
                                    } else {
                                        "todo-item track-internal"
                                    };

                                    let id_chk = item.id.clone();
                                    let id_focus = item.id.clone();
                                    let id_log = item.id.clone();
                                    let id_del = item.id.clone();
                                    let item_for_edit = item.clone();

                                    rsx! {
                                        div { key: "{item.id}", class: "{row_cls}",
                                            div { style: "display: flex; align-items: flex-start; gap: 10px; min-width: 0; flex: 1;",
                                                button {
                                                    class: if is_done { "todo-check checked" } else { "todo-check" },
                                                    onclick: move |_| {
                                                        if store.db.read().borrow_mut().toggle_todo_status(&id_chk).is_ok() {
                                                            store.bump();
                                                        }
                                                    },
                                                    if is_done { "✓" } else { "" }
                                                }
                                                div { style: "min-width: 0; flex: 1;",
                                                    div {
                                                        class: if is_done { "todo-title done" } else { "todo-title" },
                                                        "{item.title}"
                                                    }
                                                    if !item.description.is_empty() {
                                                        div { style: "font-size: 12px; color: var(--text-secondary); margin-top: 2px;",
                                                            "{item.description}"
                                                        }
                                                    }
                                                    div { style: "display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-top: 5px;",
                                                        span {
                                                            class: if is_urgent_official {
                                                                "pill pill-official-urgent"
                                                            } else if is_official {
                                                                "pill pill-official"
                                                            } else {
                                                                "pill pill-internal"
                                                            },
                                                            "{item.deadline_type.label_zh()}"
                                                            if let Some(due) = &item.due_date {
                                                                " · {due}"
                                                            }
                                                            if !is_done {
                                                                if let Some(dl) = days_left {
                                                                    if dl < 0 {
                                                                        "（逾期 {-dl} 天）"
                                                                    } else if dl == 0 {
                                                                        "（今天）"
                                                                    } else if dl <= 14 {
                                                                        "（{dl}天后）"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        if item.priority == TodoPriority::High {
                                                            span { class: "pill pill-warning", "高优" }
                                                        }
                                                        if item.is_today_focus && !is_done {
                                                            span { class: "pill pill-brand", "★ 今日焦点" }
                                                        }
                                                        if item.visibility != Visibility::Private {
                                                            span { class: "pill pill-purple", "{item.visibility.short_badge_zh()}" }
                                                        }
                                                        if let Some(link) = &item.linked_entity_title {
                                                            span { class: "pill pill-muted", "@{link}" }
                                                        }
                                                        for tag in &item.tags {
                                                            span { class: "pill pill-muted", "#{tag}" }
                                                        }
                                                    }
                                                }
                                            }

                                            div { style: "display: flex; align-items: center; gap: 3px; flex-shrink: 0;",
                                                if !is_done {
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        title: "切换今日焦点 (Top 3)",
                                                        onclick: move |_| {
                                                            let focus_res = store.db.read().borrow().toggle_todo_focus(&id_focus);
                                                            match focus_res {
                                                                Ok(_) => store.bump(),
                                                                Err(e) => store.show_toast(e.to_string()),
                                                            }
                                                        },
                                                        if item.is_today_focus { "★" } else { "☆" }
                                                    }
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        title: "完成并记入科研日志",
                                                        onclick: move |_| {
                                                            let td = AppStore::today_ymd();
                                                            if store.db.read().borrow_mut().complete_todo_with_log(&id_log, &td).is_ok() {
                                                                store.bump();
                                                                store.show_toast("已完成并记入科研日志");
                                                            }
                                                        },
                                                        "记日志"
                                                    }
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    onclick: move |_| editing_todo.set(Some(item_for_edit.clone())),
                                                    "编辑"
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--danger);",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow_mut().soft_delete_todo(&id_del).is_ok() {
                                                            store.bump();
                                                            store.show_toast("待办已移入回收站（可在回收站恢复）");
                                                        }
                                                    },
                                                    "删除"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 右栏：灵感速记池 + 近期科研推进日志
                div { style: "display: flex; flex-direction: column; gap: 16px;",
                    // 灵感速记卡
                    div { class: "ws-card", style: "padding: 15px 16px;",
                        div { class: "wb-card-title-row",
                            div { style: "display: flex; align-items: center; gap: 8px;",
                                span { class: "wb-card-title", "💡 灵感速记与选题池" }
                                span { class: "pill pill-warning", "{snap.active_idea_count} 项活跃" }
                            }
                            button {
                                class: "ws-btn-ghost",
                                onclick: move |_| store.navigate(NavRoute::Ideas),
                                "进入完整灵感库 →"
                            }
                        }

                        // 内联灵感速记表单
                        div { class: "ws-subtle", style: "padding: 10px 12px; margin-bottom: 12px;",
                            input {
                                class: "ws-input",
                                style: "width: 100%; margin-bottom: 7px;",
                                placeholder: "记录一闪而过的论文选题或申报切入点...",
                                value: "{idea_title}",
                                oninput: move |e| idea_title.set(e.value())
                            }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%; rows: 2; resize: vertical; margin-bottom: 7px;",
                                rows: "2",
                                placeholder: "核心问题意识 / 史料或数据可行性简记（选填）",
                                value: "{idea_problem}",
                                oninput: move |e| idea_problem.set(e.value())
                            }
                            div { style: "display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                select {
                                    class: "ws-select",
                                    style: "font-size: 12px; padding: 5px 9px;",
                                    value: "{idea_output}",
                                    onchange: move |e| idea_output.set(e.value()),
                                    for opt in IDEA_INTENDED_OUTPUTS {
                                        option { value: "{opt}", "目标：{opt}" }
                                    }
                                }
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 12px; font-size: 12.5px;",
                                    onclick: move |_| {
                                        let t = idea_title.read().clone();
                                        if t.trim().is_empty() {
                                            store.show_toast("请先输入选题灵感标题");
                                            return;
                                        }
                                        let p = idea_problem.read().clone();
                                        let out = idea_output.read().clone();
                                        let res = store.db.read().borrow_mut().create_idea(&NewIdeaInput {
                                            title: t,
                                            problem_statement: p,
                                            intended_output: out,
                                            ..Default::default()
                                        });
                                        match res {
                                            Ok(_) => {
                                                idea_title.set(String::new());
                                                idea_problem.set(String::new());
                                                store.bump();
                                                store.show_toast("灵感已保存至本地选题池");
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "+ 保存灵感"
                                }
                            }
                        }

                        if snap.recent_ideas.is_empty() {
                            div { style: "padding: 16px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                                "暂无选题灵感记录，随手记下一条吧"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 8px;",
                                for idea in &snap.recent_ideas {
                                    {
                                        let id_stage = idea.id.clone();
                                        let id_pin = idea.id.clone();
                                        let id_del = idea.id.clone();
                                        let idea_for_edit = idea.clone();
                                        rsx! {
                                            div {
                                                key: "{idea.id}",
                                                class: "ws-subtle",
                                                style: "padding: 10px 12px;",
                                                div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px;",
                                                    div { style: "font-weight: 600; font-size: 13.5px;",
                                                        if idea.is_pinned {
                                                            span { style: "color: var(--brand); margin-right: 4px;", "📌" }
                                                        }
                                                        "{idea.title}"
                                                    }
                                                    select {
                                                        class: "ws-select",
                                                        style: "padding: 2px 6px; font-size: 11.5px;",
                                                        value: "{idea.maturity_stage}",
                                                        onchange: move |e| {
                                                            if store.db.read().borrow_mut().set_idea_stage(&id_stage, &e.value()).is_ok() {
                                                                store.bump();
                                                            }
                                                        },
                                                        for st in IDEA_MATURITY_STAGES {
                                                            option { value: "{st}", "{st}" }
                                                        }
                                                    }
                                                }
                                                if !idea.problem_statement.is_empty() {
                                                    div { style: "font-size: 12px; color: var(--text-secondary); margin-top: 4px;",
                                                        "{idea.problem_statement}"
                                                    }
                                                }
                                                div { style: "display: flex; justify-content: space-between; align-items: center; margin-top: 7px;",
                                                    div { style: "display: flex; flex-wrap: wrap; gap: 5px;",
                                                        span { class: "pill pill-muted", "{idea.intended_output}" }
                                                        if idea.visibility != Visibility::Private {
                                                            span { class: "pill pill-purple", "{idea.visibility.short_badge_zh()}" }
                                                        }
                                                        for tag in &idea.tags {
                                                            span { class: "pill pill-brand", "#{tag}" }
                                                        }
                                                    }
                                                    div { style: "display: flex; gap: 2px;",
                                                        button {
                                                            class: "ws-btn-ghost",
                                                            onclick: move |_| {
                                                                if store.db.read().borrow().toggle_idea_pin(&id_pin).is_ok() {
                                                                    store.bump();
                                                                }
                                                            },
                                                            if idea.is_pinned { "取消置顶" } else { "置顶" }
                                                        }
                                                        button {
                                                            class: "ws-btn-ghost",
                                                            onclick: move |_| editing_idea.set(Some(idea_for_edit.clone())),
                                                            "编辑"
                                                        }
                                                        button {
                                                            class: "ws-btn-ghost",
                                                            style: "color: var(--danger);",
                                                            onclick: move |_| {
                                                                if store.db.read().borrow_mut().soft_delete_idea(&id_del).is_ok() {
                                                                    store.bump();
                                                                    store.show_toast("灵感已移入回收站");
                                                                }
                                                            },
                                                            "删除"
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

                    // 近期科研推进日志
                    div { class: "ws-card", style: "padding: 15px 16px;",
                        div { class: "wb-card-title-row",
                            span { class: "wb-card-title", "📓 近期科研推进日志" }
                            button {
                                class: "ws-btn-ghost",
                                onclick: move |_| {
                                    store.ideas_jump_tab.set(Some("logs".to_string()));
                                    store.navigate(NavRoute::Ideas);
                                },
                                "全部日志 →"
                            }
                        }
                        if snap.recent_logs.is_empty() {
                            div { style: "padding: 14px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                                "完成焦点待办或通过「快速捕手 → 科研日志」录入后自动汇总在此"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 7px;",
                                for log in &snap.recent_logs {
                                    {
                                        let id_del = log.id.clone();
                                        rsx! {
                                            div {
                                                key: "{log.id}",
                                                style: "padding: 8px 10px; border-bottom: 1px solid var(--border-light); display: flex; justify-content: space-between; align-items: flex-start; gap: 8px;",
                                                div {
                                                    div { style: "font-size: 11.5px; color: var(--text-muted);",
                                                        "{log.log_date}"
                                                        if log.word_count_delta != 0 {
                                                            " · +{log.word_count_delta} 字"
                                                        }
                                                    }
                                                    div { style: "font-size: 13px; color: var(--text-primary); margin-top: 2px;",
                                                        "{log.content}"
                                                    }
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--text-muted);",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().soft_delete_research_log(&id_del).is_ok() {
                                                            store.bump();
                                                        }
                                                    },
                                                    "×"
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

            // 新建双轨待办弹窗
            if *show_new_todo_modal.read() {
                div {
                    class: "modal-backdrop",
                    onclick: move |_| show_new_todo_modal.set(false),
                    div {
                        class: "modal-card",
                        style: "padding: 18px 20px;",
                        onclick: move |e| e.stop_propagation(),
                        h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "新建双轨截止待办" }
                        div { class: "form-field",
                            label { class: "form-label", "待办标题 *" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                autofocus: true,
                                placeholder: "如：国家社科年度进展报告定稿提交",
                                value: "{nt_title}",
                                oninput: move |e| nt_title.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "补充说明（选填）" }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%;",
                                rows: "2",
                                value: "{nt_desc}",
                                oninput: move |e| nt_desc.set(e.value())
                            }
                        }
                        div { class: "form-grid-2",
                            div { class: "form-field",
                                label { class: "form-label", "截止轨道类型" }
                                select {
                                    class: "ws-select",
                                    style: "width: 100%;",
                                    value: "{nt_track.read().as_str()}",
                                    onchange: move |e| {
                                        if let Ok(dt) = e.value().parse() {
                                            nt_track.set(dt);
                                        }
                                    },
                                    option { value: "internal", "🔵 蓝标·内部计划节点" }
                                    option { value: "official", "🔴 红标·官方硬截止" }
                                }
                            }
                            div { class: "form-field",
                                label { class: "form-label", "截止日期 (YYYY-MM-DD)" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    r#type: "date",
                                    value: "{nt_due}",
                                    oninput: move |e| nt_due.set(e.value())
                                }
                            }
                        }
                        div { class: "form-grid-2",
                            div { class: "form-field",
                                label { class: "form-label", "优先级" }
                                select {
                                    class: "ws-select",
                                    style: "width: 100%;",
                                    value: "{nt_prio.read().as_str()}",
                                    onchange: move |e| {
                                        if let Ok(p) = e.value().parse() {
                                            nt_prio.set(p);
                                        }
                                    },
                                    option { value: "high", "高优" }
                                    option { value: "medium", "常规" }
                                    option { value: "low", "低优" }
                                }
                            }
                            div { class: "form-field",
                                label { class: "form-label", "数据公私边界" }
                                select {
                                    class: "ws-select",
                                    style: "width: 100%;",
                                    value: "{nt_vis.read().as_str()}",
                                    onchange: move |e| {
                                        if let Ok(v) = e.value().parse() {
                                            nt_vis.set(v);
                                        }
                                    },
                                    option { value: "private", "仅自己私密（纯本机不上云）" }
                                    option { value: "lab_shared", "课题组共享（入同步队列）" }
                                    option { value: "faculty_only", "仅组内教师可见" }
                                }
                            }
                        }
                        label {
                            style: "display: inline-flex; align-items: center; gap: 6px; font-size: 13px; margin-bottom: 14px; cursor: pointer;",
                            input {
                                r#type: "checkbox",
                                checked: *nt_focus.read(),
                                onchange: move |e| nt_focus.set(e.checked())
                            }
                            "加入「今日焦点（Top 3）」"
                        }
                        div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                            button {
                                class: "ws-btn-secondary",
                                onclick: move |_| show_new_todo_modal.set(false),
                                "取消"
                            }
                            button {
                                class: "ws-btn-primary",
                                onclick: move |_| {
                                    let due_s = nt_due.read().trim().to_string();
                                    let pl_s = nt_planned.read().trim().to_string();
                                    let res = store.db.read().borrow_mut().create_todo(&NewTodoInput {
                                        title: nt_title.read().clone(),
                                        description: nt_desc.read().clone(),
                                        priority: *nt_prio.read(),
                                        is_today_focus: *nt_focus.read(),
                                        planned_date: if pl_s.is_empty() { None } else { Some(pl_s) },
                                        due_date: if due_s.is_empty() { None } else { Some(due_s) },
                                        deadline_type: *nt_track.read(),
                                        visibility: *nt_vis.read(),
                                        ..Default::default()
                                    });
                                    match res {
                                        Ok(_) => {
                                            show_new_todo_modal.set(false);
                                            store.bump();
                                            store.show_toast("已创建双轨待办");
                                        }
                                        Err(e) => store.show_toast(e.to_string()),
                                    }
                                },
                                "创建待办"
                            }
                        }
                    }
                }
            }

            // 编辑待办弹窗
            if let Some(todo) = editing_todo.read().clone() {
                TodoEditModal {
                    todo,
                    on_close: move |_| editing_todo.set(None),
                }
            }

            // 编辑灵感弹窗
            if let Some(idea) = editing_idea.read().clone() {
                IdeaEditModal {
                    idea,
                    on_close: move |_| editing_idea.set(None),
                }
            }
        }
    }
}

#[component]
pub fn TodoEditModal(todo: Todo, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let id = todo.id.clone();
    let mut title = use_signal(|| todo.title.clone());
    let mut desc = use_signal(|| todo.description.clone());
    let mut due = use_signal(|| todo.due_date.clone().unwrap_or_default());
    let planned = use_signal(|| todo.planned_date.clone().unwrap_or_default());
    let mut track = use_signal(|| todo.deadline_type);
    let mut prio = use_signal(|| todo.priority);
    let mut focus = use_signal(|| todo.is_today_focus);
    let mut vis = use_signal(|| todo.visibility);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "编辑双轨截止待办" }
                div { class: "form-field",
                    label { class: "form-label", "待办标题 *" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        value: "{title}",
                        oninput: move |e| title.set(e.value())
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "补充说明" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "2",
                        value: "{desc}",
                        oninput: move |e| desc.set(e.value())
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "截止轨道类型" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{track.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(dt) = e.value().parse() {
                                    track.set(dt);
                                }
                            },
                            option { value: "internal", "🔵 蓝标·内部计划节点" }
                            option { value: "official", "🔴 红标·官方硬截止" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "截止日期" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "date",
                            value: "{due}",
                            oninput: move |e| due.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "优先级" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{prio.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(p) = e.value().parse() {
                                    prio.set(p);
                                }
                            },
                            option { value: "high", "高优" }
                            option { value: "medium", "常规" }
                            option { value: "low", "低优" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "数据公私边界（共享改私密自动发撤回墓碑）" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{vis.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(v) = e.value().parse() {
                                    vis.set(v);
                                }
                            },
                            option { value: "private", "仅自己私密（纯本机）" }
                            option { value: "lab_shared", "课题组共享" }
                            option { value: "faculty_only", "仅组内教师可见" }
                        }
                    }
                }
                label {
                    style: "display: inline-flex; align-items: center; gap: 6px; font-size: 13px; margin-bottom: 14px; cursor: pointer;",
                    input {
                        r#type: "checkbox",
                        checked: *focus.read(),
                        onchange: move |e| focus.set(e.checked())
                    }
                    "设为「今日焦点」"
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| on_close.call(()),
                        "取消"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let due_s = due.read().trim().to_string();
                            let pl_s = planned.read().trim().to_string();
                            let res = store.db.read().borrow_mut().update_todo(
                                &id,
                                &UpdateTodoInput {
                                    title: title.read().clone(),
                                    description: desc.read().clone(),
                                    priority: *prio.read(),
                                    is_today_focus: *focus.read(),
                                    planned_date: if pl_s.is_empty() { None } else { Some(pl_s) },
                                    due_date: if due_s.is_empty() { None } else { Some(due_s) },
                                    deadline_type: *track.read(),
                                    visibility: *vis.read(),
                                },
                            );
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("待办修改已持久化保存");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存修改"
                    }
                }
            }
        }
    }
}

#[component]
pub fn IdeaEditModal(idea: Idea, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let id = idea.id.clone();
    let mut title = use_signal(|| idea.title.clone());
    let mut problem = use_signal(|| idea.problem_statement.clone());
    let mut feasibility = use_signal(|| idea.feasibility_note.clone());
    let mut output = use_signal(|| idea.intended_output.clone());
    let mut source = use_signal(|| idea.source_note.clone());
    let mut stage = use_signal(|| idea.maturity_stage.clone());
    let mut vis = use_signal(|| idea.visibility);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;", "编辑选题灵感" }
                div { class: "form-field",
                    label { class: "form-label", "选题标题 *" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        value: "{title}",
                        oninput: move |e| title.set(e.value())
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "核心问题意识 / 研究假说" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "3",
                        value: "{problem}",
                        oninput: move |e| problem.set(e.value())
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "史料 / 数据可行性与方法备注" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "2",
                        value: "{feasibility}",
                        oninput: move |e| feasibility.set(e.value())
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "成熟度阶段" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{stage}",
                            onchange: move |e| stage.set(e.value()),
                            for st in IDEA_MATURITY_STAGES {
                                option { value: "{st}", "{st}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "拟产出形态" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{output}",
                            onchange: move |e| output.set(e.value()),
                            for opt in IDEA_INTENDED_OUTPUTS {
                                option { value: "{opt}", "{opt}" }
                            }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "文献来源 / 启发线索" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{source}",
                            oninput: move |e| source.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "数据公私边界" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{vis.read().as_str()}",
                            onchange: move |e| {
                                if let Ok(v) = e.value().parse() {
                                    vis.set(v);
                                }
                            },
                            option { value: "private", "仅自己私密（纯本机）" }
                            option { value: "lab_shared", "课题组共享" }
                            option { value: "faculty_only", "仅组内教师可见" }
                        }
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| on_close.call(()),
                        "取消"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let res = store.db.read().borrow_mut().update_idea(
                                &id,
                                &UpdateIdeaInput {
                                    title: title.read().clone(),
                                    problem_statement: problem.read().clone(),
                                    feasibility_note: feasibility.read().clone(),
                                    intended_output: output.read().clone(),
                                    source_note: source.read().clone(),
                                    maturity_stage: stage.read().clone(),
                                    visibility: *vis.read(),
                                },
                            );
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("选题灵感已更新");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存修改"
                    }
                }
            }
        }
    }
}

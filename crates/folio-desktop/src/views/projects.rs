use dioxus::prelude::*;
use folio_core::{
    ACHIEVEMENT_TYPES, JOURNAL_TIERS, LedgerEntityType, NewProjectInput, Project,
    ProjectClosingEvaluation, ProjectClosingRequirement, ProjectFundingOverview, Visibility,
    PROJECT_LEVELS, PROJECT_STATUSES,
};

use crate::state::AppStore;
use crate::views::groups::EntityAttachmentsPanel;
use crate::views::topic_stream::{TimelineEventsPanel, TopicThoughtStreamPanel};
use crate::views::zotero::ZoteroLinksPanel;

#[component]
pub fn ProjectsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut level_filter = use_signal(|| "all".to_string());
    let mut status_filter = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);
    let mut active_project_id = use_signal(|| Option::<String>::None);
    let mut show_create_modal = use_signal(|| false);

    let pending_jump = store.entity_jump_id.read().clone();
    if let Some(jid) = pending_jump {
        store.entity_jump_id.set(None);
        active_project_id.set(Some(jid));
    }

    let (projects, evals, categories, research_lines) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let projs = db.list_projects().unwrap_or_default();
        let mut ev_map = Vec::with_capacity(projs.len());
        for p in &projs {
            if let Ok(ev) = db.evaluate_project_closing_db(&p.id) {
                ev_map.push((p.id.clone(), ev));
            }
        }
        let cats = db.all_project_categories().unwrap_or_default();
        let lines = db.research_lines().unwrap_or_default();
        (projs, ev_map, cats, lines)
    };

    let q_lower = query.read().trim().to_lowercase();
    let filtered: Vec<Project> = projects
        .iter()
        .filter(|p| {
            if *level_filter.read() != "all" && p.level != *level_filter.read() {
                return false;
            }
            if *status_filter.read() != "all" && p.status != *status_filter.read() {
                return false;
            }
            if !q_lower.is_empty() {
                let hit = p.title.to_lowercase().contains(&q_lower)
                    || p.short_code.to_lowercase().contains(&q_lower)
                    || p.approval_number.to_lowercase().contains(&q_lower)
                    || p.category.to_lowercase().contains(&q_lower)
                    || p.research_line.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let ongoing_count = projects
        .iter()
        .filter(|p| matches!(p.status.as_str(), "在研推进" | "中期检查" | "结项准备"))
        .count();

    let selected_project = active_project_id
        .read()
        .as_ref()
        .and_then(|pid| projects.iter().find(|p| &p.id == pid).cloned());

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "课题项目管理" }
                        span { class: "pill pill-brand", "共 {projects.len()} 项" }
                        span { class: "pill pill-success", "在研推进 {ongoing_count} 项" }
                    }
                    p { class: "page-subtitle",
                        "纵向与横向课题全周期管理 · 自动关联论文/专著/资政成果实时核验结项硬指标达标进度"
                    }
                }
                button {
                    class: "ws-btn-primary",
                    onclick: move |_| show_create_modal.set(true),
                    "+ 新建课题项目"
                }
            }

            // 筛选栏
            div { class: "ws-card jr-filter-panel",
                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "项目级别" }
                    button {
                        class: if *level_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| level_filter.set("all".to_string()),
                        "全部级别 ({projects.len()})"
                    }
                    for lv in PROJECT_LEVELS {
                        {
                            let lv_s = (*lv).to_string();
                            let cnt = projects.iter().filter(|p| p.level == lv_s).count();
                            rsx! {
                                button {
                                    key: "plv-{lv}",
                                    class: if *level_filter.read() == lv_s { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| level_filter.set(lv_s.clone()),
                                    "{lv} ({cnt})"
                                }
                            }
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 2fr 1fr auto; gap: 8px;",
                    input {
                        class: "ws-input",
                        placeholder: "检索课题名称、短编号（如 J1）、立项批准号、类别或研究主线...",
                        value: "{query}",
                        oninput: move |e| query.set(e.value())
                    }
                    select {
                        class: "ws-select",
                        value: "{status_filter}",
                        onchange: move |e| status_filter.set(e.value()),
                        option { value: "all", "全部推进状态" }
                        for st in PROJECT_STATUSES {
                            option { value: "{st}", "{st}" }
                        }
                    }
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            level_filter.set("all".to_string());
                            status_filter.set("all".to_string());
                            query.set(String::new());
                        },
                        "重置"
                    }
                }
            }

            // 课题卡片列表
            if filtered.is_empty() {
                div {
                    class: "ws-card",
                    style: "padding: 40px 20px; text-align: center; color: var(--text-muted);",
                    "暂无匹配的课题项目。可点击右上角「+ 新建课题项目」，或前往「科研总账」一键无损导入存量总账 JSON。"
                }
            } else {
                div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(430px, 1fr)); gap: 14px;",
                    for p in filtered {
                        {
                            let pid_open = p.id.clone();
                            let pid_pin = p.id.clone();
                            let ev: Option<&ProjectClosingEvaluation> = evals
                                .iter()
                                .find(|(id, _)| id == &p.id)
                                .map(|(_, e)| e);
                            let req_total = ev.map(|e| e.total_required).unwrap_or(0);
                            let req_met = ev.map(|e| e.total_met).unwrap_or(0);
                            let pct = ev.map(|e| e.progress_pct).unwrap_or(100);
                            let all_met = ev.map(|e| e.all_met).unwrap_or(true);

                            let lv_cls = match p.level.as_str() {
                                "国家级" => "pill pill-official",
                                "省部级" => "pill pill-brand",
                                "市厅与校级" => "pill pill-internal",
                                _ => "pill pill-muted",
                            };

                            rsx! {
                                div {
                                    key: "{p.id}",
                                    class: "ws-card",
                                    style: "padding: 16px 18px; display: flex; flex-direction: column; justify-content: space-between; gap: 10px;",
                                    div {
                                        div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px;",
                                            div { style: "display: flex; flex-wrap: wrap; gap: 5px; align-items: center;",
                                                if !p.short_code.is_empty() {
                                                    span { class: "folio-version-pill", style: "font-size: 11px; font-weight: 700;", "{p.short_code}" }
                                                }
                                                span { class: "{lv_cls}", "{p.level}" }
                                                span { class: "pill pill-muted", "{p.status}" }
                                                if p.assessment_points > 0 {
                                                    span {
                                                        class: if p.points_confirmed { "pill pill-success" } else { "pill pill-warning" },
                                                        if p.points_confirmed {
                                                            "已认定 {p.assessment_points} 分"
                                                        } else {
                                                            "预估 {p.assessment_points} 分"
                                                        }
                                                    }
                                                }
                                            }
                                            button {
                                                class: "ws-btn-ghost",
                                                onclick: move |_| {
                                                    if store.db.read().borrow().toggle_entity_pin("project", &pid_pin).is_ok() {
                                                        store.bump();
                                                    }
                                                },
                                                if p.is_pinned { "📌" } else { "☆" }
                                            }
                                        }

                                        div {
                                            style: "font-size: 15.5px; font-weight: 700; margin-top: 8px; cursor: pointer;",
                                            onclick: {
                                                let pid = pid_open.clone();
                                                move |_| active_project_id.set(Some(pid.clone()))
                                            },
                                            "{p.title}"
                                        }

                                        div { style: "font-size: 12px; color: var(--text-secondary); margin-top: 4px;",
                                            "{p.category}"
                                            if !p.approval_number.is_empty() {
                                                " · 批准号 "
                                                strong { style: "font-family: ui-monospace, monospace;", "{p.approval_number}" }
                                            }
                                            if !p.research_line.is_empty() {
                                                " · 主线：{p.research_line}"
                                            }
                                        }

                                        if !p.exemption_rule_note.is_empty() {
                                            div {
                                                class: "ws-subtle",
                                                style: "padding: 7px 10px; margin-top: 8px; font-size: 12px; color: var(--text-secondary);",
                                                "💡 {p.exemption_rule_note}"
                                            }
                                        }
                                    }

                                    // 结项硬指标进度条与底部操作栏
                                    div { style: "padding-top: 10px; border-top: 1px solid var(--border-light);",
                                        div { style: "display: flex; justify-content: space-between; font-size: 12px; margin-bottom: 5px;",
                                            span { style: "color: var(--text-secondary);",
                                                if req_total > 0 {
                                                    "结项硬指标核验：已达标 {req_met} / {req_total} 项"
                                                } else {
                                                    "结项指标：未设硬性篇数约束"
                                                }
                                            }
                                            span {
                                                style: if all_met { "color: var(--success); font-weight: 600;" } else { "color: var(--warning); font-weight: 600;" },
                                                if req_total > 0 {
                                                    if all_met { "✓ 全部达标 (100%)" } else { "{pct}% · 待补缺口" }
                                                } else {
                                                    "关联成果 {ev.map(|e| e.published_count).unwrap_or(0)} 项"
                                                }
                                            }
                                        }
                                        if req_total > 0 {
                                            div { style: "height: 6px; border-radius: 999px; background: var(--bg-subtle); overflow: hidden; margin-bottom: 8px;",
                                                div {
                                                    style: format!(
                                                        "height: 100%; width: {}%; background: {};",
                                                        pct.clamp(4, 100),
                                                        if all_met { "var(--success)" } else { "var(--brand)" }
                                                    )
                                                }
                                            }
                                        }
                                        div { style: "display: flex; justify-content: space-between; align-items: center; font-size: 11.5px; color: var(--text-muted);",
                                            span {
                                                if let Some(sd) = &p.start_date { "{sd}" } else { "待定" }
                                                " → "
                                                if let Some(ed) = p.effective_end_date() { "{ed}" } else { "长期" }
                                            }
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 4px 10px; font-size: 12px;",
                                                onclick: move |_| active_project_id.set(Some(pid_open.clone())),
                                                "结项核验与详情 →"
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
                ProjectFormModal {
                    existing: None,
                    categories: categories.clone(),
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| show_create_modal.set(false),
                }
            }

            if let Some(proj) = selected_project {
                ProjectDetailDrawer {
                    key: "{proj.id}",
                    project: proj,
                    categories,
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| active_project_id.set(None),
                }
            }
        }
    }
}

#[component]
fn ProjectDetailDrawer(
    project: Project,
    categories: Vec<String>,
    research_lines: Vec<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let mut tab = use_signal(|| "closing".to_string());
    let mut show_edit = use_signal(|| false);

    // 新增结项硬指标表单
    let mut req_label = use_signal(String::new);
    let mut req_type = use_signal(|| "期刊论文".to_string());
    let mut req_tier = use_signal(|| "any".to_string());
    let mut req_cnt = use_signal(|| "1".to_string());
    let mut req_first = use_signal(|| true);

    // 新增子任务表单
    let mut sub_title = use_signal(String::new);
    let mut sub_due = use_signal(String::new);

    let (eval, subtasks) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.evaluate_project_closing_db(&project.id).ok(),
            db.list_project_subtasks(&project.id).unwrap_or_default(),
        )
    };

    let pid_del = project.id.clone();
    let proj_for_req = project.clone();
    let pid_sub = project.id.clone();
    let proj_vis = project.visibility;

    rsx! {
        div {
            class: "drawer-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "drawer-panel",
                style: "max-width: 620px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "drawer-header",
                    div {
                        div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 6px;",
                            if !project.short_code.is_empty() {
                                span { class: "folio-version-pill", "{project.short_code}" }
                            }
                            span { class: "pill pill-brand", "{project.level}" }
                            span { class: "pill pill-muted", "{project.status}" }
                            span {
                                class: if proj_vis.is_cloud_synced() { "pill pill-purple" } else { "pill pill-muted" },
                                "{proj_vis.short_badge_zh()}"
                            }
                            if !project.approval_number.is_empty() {
                                span { class: "pill pill-internal", "批准号 {project.approval_number}" }
                            }
                        }
                        h3 { style: "margin: 0; font-size: 16.5px;", "{project.title}" }
                    }
                    button { class: "icon-btn", onclick: move |_| on_close.call(()), "×" }
                }

                div { style: "padding: 10px 20px; border-bottom: 1px solid var(--border-light); background: var(--bg-subtle); display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px;",
                    div { class: "seg-tabs",
                        button {
                            class: if *tab.read() == "closing" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("closing".to_string()),
                            "🎯 结项硬指标核验"
                        }
                        button {
                            class: if *tab.read() == "subtasks" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("subtasks".to_string()),
                            "📋 子任务与时间轴 ({subtasks.len()})"
                        }
                        button {
                            class: if *tab.read() == "thoughts" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| tab.set("thoughts".to_string()),
                            "💭 话题延伸想法流"
                        }
                    }
                    div { style: "display: flex; gap: 6px;",
                        button {
                            class: "ws-btn-secondary",
                            style: "padding: 4px 10px; font-size: 12px;",
                            onclick: move |_| show_edit.set(true),
                            "编辑课题"
                        }
                        button {
                            class: "ws-btn-ghost",
                            style: "color: var(--danger);",
                            onclick: move |_| {
                                if store.db.read().borrow_mut().soft_delete_project(&pid_del).is_ok() {
                                    store.bump();
                                    store.show_toast("课题已移入回收站");
                                    on_close.call(());
                                }
                            },
                            "删除"
                        }
                    }
                }

                div { class: "drawer-body",
                    if *tab.read() == "closing" {
                        if !project.exemption_rule_note.is_empty() {
                            div {
                                style: "padding: 10px 13px; border-radius: 9px; background: var(--success-soft); border: 1px solid var(--success-border); color: var(--success); font-size: 12.5px; margin-bottom: 14px;",
                                strong { "免于鉴定 / 结项执行要点：" }
                                "{project.exemption_rule_note}"
                            }
                        }

                        if let Some(ev) = eval {
                            div { style: "display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; margin-bottom: 14px;",
                                div { class: "ws-subtle", style: "padding: 8px 10px; text-align: center;",
                                    div { class: "ws-serif-num", style: "font-size: 18px; font-weight: 700; color: var(--brand);", "{ev.progress_pct}%" }
                                    div { style: "font-size: 11px; color: var(--text-muted);", "综合达标率" }
                                }
                                div { class: "ws-subtle", style: "padding: 8px 10px; text-align: center;",
                                    div { class: "ws-serif-num", style: "font-size: 18px; font-weight: 700; color: var(--success);", "{ev.published_count}" }
                                    div { style: "font-size: 11px; color: var(--text-muted);", "已入库成果" }
                                }
                                div { class: "ws-subtle", style: "padding: 8px 10px; text-align: center;",
                                    div { class: "ws-serif-num", style: "font-size: 18px; font-weight: 700; color: var(--info);", "{ev.in_review_count}" }
                                    div { style: "font-size: 11px; color: var(--text-muted);", "在审/报送稿件" }
                                }
                                div { class: "ws-subtle", style: "padding: 8px 10px; text-align: center;",
                                    div { class: "ws-serif-num", style: "font-size: 18px; font-weight: 700;", "{ev.drafting_count}" }
                                    div { style: "font-size: 11px; color: var(--text-muted);", "在写储备稿件" }
                                }
                            }

                            if ev.checks.is_empty() {
                                div { class: "ws-subtle", style: "padding: 18px; text-align: center; color: var(--text-muted); font-size: 12.5px; margin-bottom: 14px;",
                                    "当前尚未配置量化结项硬指标，可在下方新增（如：CSSCI 一级期刊论文 ≥ 2 篇且第一标注）。"
                                }
                            } else {
                                div { style: "display: flex; flex-direction: column; gap: 9px; margin-bottom: 16px;",
                                    for chk in ev.checks {
                                        div {
                                            key: "{chk.requirement.id}",
                                            class: "ws-subtle",
                                            style: "padding: 11px 13px;",
                                            div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 8px;",
                                                div { style: "font-weight: 600; font-size: 13.5px;", "{chk.requirement.label}" }
                                                span {
                                                    class: if chk.met { "pill pill-success" } else { "pill pill-official" },
                                                    if chk.met {
                                                        "✓ 已达标 ({chk.matched_published}/{chk.requirement.required_count})"
                                                    } else {
                                                        "差 {chk.shortfall} 项 ({chk.matched_published}/{chk.requirement.required_count})"
                                                    }
                                                }
                                            }
                                            div { style: "font-size: 12px; color: var(--text-secondary); margin-top: 5px; display: flex; flex-wrap: wrap; gap: 8px;",
                                                span { "成果类型：{chk.requirement.achievement_type}" }
                                                span { "最低级别：{chk.requirement.min_tier}" }
                                                if chk.requirement.require_first_funding {
                                                    span { class: "pill pill-brand", "要求第一标注" }
                                                }
                                                span { "在审后备 {chk.matched_in_review} · 在写 {chk.matched_drafting}" }
                                            }
                                            if !chk.requirement.notes.is_empty() {
                                                div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 4px;",
                                                    "备注：{chk.requirement.notes}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // 追加结项硬指标表单
                        div { class: "ws-card", style: "padding: 12px 14px;",
                            div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;", "+ 新增结项硬指标条款" }
                            input {
                                class: "ws-input",
                                style: "width: 100%; margin-bottom: 8px;",
                                placeholder: "条款描述（如：阶段成果：CSSCI 来源期刊论文 2 篇）",
                                value: "{req_label}",
                                oninput: move |e| req_label.set(e.value())
                            }
                            div { class: "form-grid-2",
                                select {
                                    class: "ws-select",
                                    value: "{req_type}",
                                    onchange: move |e| req_type.set(e.value()),
                                    option { value: "any", "不限成果类型 (any)" }
                                    for at in ACHIEVEMENT_TYPES {
                                        option { value: "{at}", "{at}" }
                                    }
                                }
                                select {
                                    class: "ws-select",
                                    value: "{req_tier}",
                                    onchange: move |e| req_tier.set(e.value()),
                                    option { value: "any", "不限校定级别 (any)" }
                                    for tr in JOURNAL_TIERS {
                                        option { value: "{tr}", "最低：{tr}" }
                                    }
                                }
                            }
                            div { style: "display: flex; justify-content: space-between; align-items: center; margin-top: 8px; gap: 8px;",
                                div { style: "display: flex; align-items: center; gap: 10px;",
                                    input {
                                        class: "ws-input",
                                        style: "width: 72px;",
                                        r#type: "number",
                                        value: "{req_cnt}",
                                        oninput: move |e| req_cnt.set(e.value())
                                    }
                                    label { style: "font-size: 12.5px; display: inline-flex; align-items: center; gap: 4px; cursor: pointer;",
                                        input {
                                            r#type: "checkbox",
                                            checked: *req_first.read(),
                                            onchange: move |e| req_first.set(e.checked())
                                        }
                                        "必须第一资助标注"
                                    }
                                }
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 12px; font-size: 12px;",
                                    onclick: move |_| {
                                        let lbl = req_label.read().trim().to_string();
                                        if lbl.is_empty() {
                                            store.show_toast("请填写指标描述");
                                            return;
                                        }
                                        let mut reqs = proj_for_req.closing_requirements.clone();
                                        reqs.push(ProjectClosingRequirement {
                                            id: format!("req-{}", reqs.len() + 1),
                                            label: lbl,
                                            min_tier: req_tier.read().clone(),
                                            achievement_type: req_type.read().clone(),
                                            required_count: req_cnt.read().parse::<i32>().unwrap_or(1).max(1),
                                            require_first_funding: *req_first.read(),
                                            notes: String::new(),
                                        });
                                        let input = project_to_input(&proj_for_req, Some(reqs));
                                        if store.db.read().borrow_mut().update_project(&proj_for_req.id, &input).is_ok() {
                                            req_label.set(String::new());
                                            store.bump();
                                            store.show_toast("已添加结项硬指标并重新对账");
                                        }
                                    },
                                    "+ 添加指标"
                                }
                            }
                        }
                    } else if *tab.read() == "subtasks" {
                        div { style: "margin-bottom: 18px;",
                            div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;", "📋 课题分工与阶段子任务" }
                            div { style: "display: flex; gap: 6px; margin-bottom: 10px;",
                                input {
                                    class: "ws-input",
                                    style: "flex: 1;",
                                    placeholder: "新增子任务（如：完成第一阶段档案整理与田野访谈）",
                                    value: "{sub_title}",
                                    oninput: move |e| sub_title.set(e.value())
                                }
                                input {
                                    class: "ws-input",
                                    style: "width: 136px;",
                                    r#type: "date",
                                    value: "{sub_due}",
                                    oninput: move |e| sub_due.set(e.value())
                                }
                                button {
                                    class: "ws-btn-primary",
                                    style: "padding: 5px 12px; font-size: 12px;",
                                    onclick: move |_| {
                                        let due = sub_due.read().clone();
                                        let res = store.db.read().borrow().add_project_subtask(
                                            &pid_sub,
                                            &sub_title.read(),
                                            if due.trim().is_empty() { None } else { Some(due.trim()) },
                                        );
                                        match res {
                                            Ok(_) => {
                                                sub_title.set(String::new());
                                                store.bump();
                                            }
                                            Err(e) => store.show_toast(e.to_string()),
                                        }
                                    },
                                    "添加"
                                }
                            }
                            for st in subtasks {
                                {
                                    let sid_cyc = st.id.clone();
                                    let sid_del = st.id.clone();
                                    let st_cls = match st.status.as_str() {
                                        "已完成" => "pill pill-success",
                                        "进行中" => "pill pill-internal",
                                        _ => "pill pill-muted",
                                    };
                                    rsx! {
                                        div {
                                            key: "{st.id}",
                                            class: "ws-subtle",
                                            style: "padding: 8px 11px; margin-bottom: 6px; display: flex; justify-content: space-between; align-items: center;",
                                            div { style: "display: flex; align-items: center; gap: 8px;",
                                                button {
                                                    class: "{st_cls}",
                                                    style: "cursor: pointer;",
                                                    title: "点击循环切换状态",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().cycle_project_subtask_status(&sid_cyc).is_ok() {
                                                            store.bump();
                                                        }
                                                    },
                                                    "{st.status}"
                                                }
                                                span { "{st.title}" }
                                                if let Some(d) = &st.due_date {
                                                    span { style: "font-size: 11.5px; color: var(--text-muted);", "截止 {d}" }
                                                }
                                            }
                                            button {
                                                class: "ws-btn-ghost",
                                                style: "color: var(--danger);",
                                                onclick: move |_| {
                                                    if store.db.read().borrow().delete_project_subtask(&sid_del).is_ok() {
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

                        TimelineEventsPanel {
                            entity_type: LedgerEntityType::Project,
                            entity_id: project.id.clone(),
                            events: project.events.clone(),
                        }
                    } else {
                        TopicThoughtStreamPanel {
                            entity_type: "project".to_string(),
                            entity_id: project.id.clone(),
                        }
                    }

                    ZoteroLinksPanel {
                        entity_type: "project".to_string(),
                        entity_id: project.id.clone(),
                    }

                    EntityAttachmentsPanel {
                        entity_type: "project".to_string(),
                        entity_id: project.id.clone(),
                        visibility: proj_vis,
                    }
                }
            }

            if *show_edit.read() {
                ProjectFormModal {
                    existing: Some(project),
                    categories,
                    research_lines,
                    on_close: move |_| show_edit.set(false),
                }
            }
        }
    }
}

fn project_to_input(
    p: &Project,
    override_reqs: Option<Vec<ProjectClosingRequirement>>,
) -> NewProjectInput {
    NewProjectInput {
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
        closing_requirements: override_reqs.unwrap_or_else(|| p.closing_requirements.clone()),
        funding_overview: p.funding_overview.clone(),
        members: p.members.clone(),
        research_line: p.research_line.clone(),
        assessment_points: p.assessment_points,
        points_confirmed: p.points_confirmed,
        related_codes: p.related_codes.clone(),
        events: p.events.clone(),
        visibility: p.visibility,
    }
}

#[component]
fn ProjectFormModal(
    existing: Option<Project>,
    categories: Vec<String>,
    research_lines: Vec<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let base = existing
        .as_ref()
        .map(|p| project_to_input(p, None))
        .unwrap_or_default();
    let edit_id = existing.as_ref().map(|p| p.id.clone());

    let mut short_code = use_signal(|| base.short_code.clone());
    let mut title = use_signal(|| base.title.clone());
    let mut app_no = use_signal(|| base.approval_number.clone());
    let mut cat = use_signal(|| base.category.clone());
    let mut level = use_signal(|| base.level.clone());
    let mut status = use_signal(|| base.status.clone());
    let mut start_date = use_signal(|| base.start_date.clone().unwrap_or_default());
    let mut end_date = use_signal(|| base.official_end_date.clone().unwrap_or_default());
    let mut line = use_signal(|| base.research_line.clone());
    let mut pts = use_signal(|| base.assessment_points.to_string());
    let mut pts_conf = use_signal(|| base.points_confirmed);
    let mut budget = use_signal(|| {
        base.funding_overview
            .total_budget
            .map(|b| b.to_string())
            .unwrap_or_default()
    });
    let mut note = use_signal(|| base.exemption_rule_note.clone());
    let mut vis_sig = use_signal(|| base.visibility);
    let prev_vis = existing.as_ref().map(|p| p.visibility);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;",
                    if edit_id.is_some() { "编辑课题项目" } else { "新建课题项目" }
                }
                div { style: "display: grid; grid-template-columns: 110px 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "短编号" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "自动 J1..",
                            value: "{short_code}",
                            oninput: move |e| short_code.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "课题名称 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{title}",
                            oninput: move |e| title.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "项目类别" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            list: "proj-cat-list",
                            value: "{cat}",
                            oninput: move |e| cat.set(e.value())
                        }
                        datalist { id: "proj-cat-list",
                            for c in &categories {
                                option { value: "{c}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "立项批准号" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 26BZS001",
                            value: "{app_no}",
                            oninput: move |e| app_no.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "项目级别" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{level}",
                            onchange: move |e| level.set(e.value()),
                            for lv in PROJECT_LEVELS {
                                option { value: "{lv}", "{lv}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "推进状态" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{status}",
                            onchange: move |e| status.set(e.value()),
                            for st in PROJECT_STATUSES {
                                option { value: "{st}", "{st}" }
                            }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "立项日期 (YYYY-MM-DD / YYYY-MM)" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2026-08-31",
                            value: "{start_date}",
                            oninput: move |e| start_date.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "结项截止日期" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2028-08-31",
                            value: "{end_date}",
                            oninput: move |e| end_date.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "所属研究主线" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            list: "proj-line-list",
                            value: "{line}",
                            oninput: move |e| line.set(e.value())
                        }
                        datalist { id: "proj-line-list",
                            for rl in &research_lines {
                                option { value: "{rl}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "经费总额（万元）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            r#type: "number",
                            value: "{budget}",
                            oninput: move |e| budget.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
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
                    div { class: "form-field", style: "display: flex; align-items: flex-end; padding-bottom: 6px;",
                        label { style: "display: inline-flex; align-items: center; gap: 6px; cursor: pointer;",
                            input {
                                r#type: "checkbox",
                                checked: *pts_conf.read(),
                                onchange: move |e| pts_conf.set(e.checked())
                            }
                            "分值已正式认定"
                        }
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "公私边界与课题组云协同可见性" }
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
                div { class: "form-field",
                    label { class: "form-label", "免鉴定条款 / 结项执行备忘" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "2",
                        value: "{note}",
                        oninput: move |e| note.set(e.value())
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let mut input = base.clone();
                            input.short_code = short_code.read().clone();
                            input.title = title.read().clone();
                            input.approval_number = app_no.read().clone();
                            input.category = cat.read().clone();
                            input.level = level.read().clone();
                            input.status = status.read().clone();
                            let sd = start_date.read().trim().to_string();
                            let ed = end_date.read().trim().to_string();
                            input.start_date = if sd.is_empty() { None } else { Some(sd) };
                            input.official_end_date = if ed.is_empty() { None } else { Some(ed) };
                            input.research_line = line.read().clone();
                            input.assessment_points = pts.read().trim().parse::<i32>().unwrap_or(0);
                            input.points_confirmed = *pts_conf.read();
                            input.exemption_rule_note = note.read().clone();
                            let next_vis = *vis_sig.read();
                            input.visibility = next_vis;
                            input.funding_overview = ProjectFundingOverview {
                                total_budget: budget.read().trim().parse::<f64>().ok(),
                                ..base.funding_overview.clone()
                            };

                            let res = if let Some(id) = &edit_id {
                                store.db.read().borrow_mut().update_project(id, &input)
                            } else {
                                store.db.read().borrow_mut().create_project(&input)
                            };
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    let was_shared = prev_vis.map(|v| v.is_cloud_synced()).unwrap_or(false);
                                    if was_shared && !next_vis.is_cloud_synced() {
                                        store.show_toast("课题已切换为纯本机私密，已生成撤回墓碑 (tombstone_revoke) 清理队友副本");
                                        store.trigger_sync_now(true);
                                    } else if next_vis.is_cloud_synced() {
                                        store.show_toast("共享课题已保存并写入同步队列");
                                        store.trigger_sync_now(true);
                                    } else {
                                        store.show_toast("课题项目已保存（纯本机私密）");
                                    }
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存课题"
                    }
                }
            }
        }
    }
}

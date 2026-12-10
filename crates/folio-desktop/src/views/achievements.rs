use std::fs;

use chrono::Local;
use dioxus::prelude::*;
use folio_core::{
    ACHIEVEMENT_TYPES, Achievement, CitationStyle, format_achievement_citation,
    NewAchievementInput, Project,
};

use crate::state::AppStore;

#[component]
pub fn AchievementsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut type_filter = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);
    let mut cite_style = use_signal(|| CitationStyle::Gbt7714);
    let mut show_create = use_signal(|| false);
    let mut editing_ach = use_signal(|| Option::<Achievement>::None);

    let pending_jump = store.entity_jump_id.read().clone();
    if let Some(jq) = pending_jump {
        store.entity_jump_id.set(None);
        query.set(jq);
    }

    let (achievements, projects, research_lines) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_achievements().unwrap_or_default(),
            db.list_projects().unwrap_or_default(),
            db.research_lines().unwrap_or_default(),
        )
    };

    let q_lower = query.read().trim().to_lowercase();
    let filtered: Vec<Achievement> = achievements
        .iter()
        .filter(|a| {
            if *type_filter.read() != "all" && a.achievement_type != *type_filter.read() {
                return false;
            }
            if !q_lower.is_empty() {
                let hit = a.title.to_lowercase().contains(&q_lower)
                    || a.short_code.to_lowercase().contains(&q_lower)
                    || a.venue_name.to_lowercase().contains(&q_lower)
                    || a.authors_text.to_lowercase().contains(&q_lower)
                    || a.doi.to_lowercase().contains(&q_lower);
                if !hit {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let backups_dir = store.paths.read().backups_dir.clone();

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "成果认定库" }
                        span { class: "pill pill-success", "已收录 {achievements.len()} 项科研成果" }
                    }
                    p { class: "page-subtitle",
                        "沉淀已正式发表论文、出版专著、资政采纳批示等 9 类成果 · 自动支撑课题结项对账与三种学术引文格式生成"
                    }
                }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            let csv_res = store.db.read().borrow().export_achievements_csv();
                            match csv_res {
                                Ok(csv) => {
                                    let fname = format!("achievements_{}.csv", Local::now().format("%Y%m%d_%H%M%S"));
                                    let dest = backups_dir.join(&fname);
                                    match fs::write(&dest, csv) {
                                        Ok(_) => store.show_toast(format!("已导出 CSV 至 {}", dest.display())),
                                        Err(e) => store.show_toast(format!("写入 CSV 失败：{e}")),
                                    }
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "📤 导出成果 CSV"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| show_create.set(true),
                        "+ 登记科研成果"
                    }
                }
            }

            // 筛选与引文体例栏
            div { class: "ws-card jr-filter-panel",
                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "成果类别" }
                    button {
                        class: if *type_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| type_filter.set("all".to_string()),
                        "全部 ({achievements.len()})"
                    }
                    for at in ACHIEVEMENT_TYPES {
                        {
                            let ats = (*at).to_string();
                            let cnt = achievements.iter().filter(|a| a.achievement_type == ats).count();
                            if cnt == 0 && *type_filter.read() != ats {
                                rsx! {}
                            } else {
                                rsx! {
                                    button {
                                        key: "at-{at}",
                                        class: if *type_filter.read() == ats { "filter-chip active" } else { "filter-chip" },
                                        onclick: move |_| type_filter.set(ats.clone()),
                                        "{at} ({cnt})"
                                    }
                                }
                            }
                        }
                    }
                }
                div { style: "display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;",
                    input {
                        class: "ws-input",
                        style: "flex: 1; min-width: 260px;",
                        placeholder: "检索成果题目、短编号、发表期刊/采纳部门、作者或 DOI...",
                        value: "{query}",
                        oninput: move |e| query.set(e.value())
                    }
                    div { style: "display: flex; align-items: center; gap: 6px;",
                        span { style: "font-size: 12px; color: var(--text-muted);", "引文预览体例：" }
                        div { class: "seg-tabs",
                            button {
                                class: if *cite_style.read() == CitationStyle::Gbt7714 { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| cite_style.set(CitationStyle::Gbt7714),
                                "GB/T 7714"
                            }
                            button {
                                class: if *cite_style.read() == CitationStyle::HistoryFootnote { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| cite_style.set(CitationStyle::HistoryFootnote),
                                "历史学脚注"
                            }
                            button {
                                class: if *cite_style.read() == CitationStyle::Apa { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| cite_style.set(CitationStyle::Apa),
                                "APA"
                            }
                        }
                    }
                }
            }

            if filtered.is_empty() {
                div {
                    class: "ws-card",
                    style: "padding: 40px 20px; text-align: center; color: var(--text-muted);",
                    "暂无匹配的科研成果。可手工登记、从写作任务一键晋升，或在「科研总账」导入存量总账 JSON。"
                }
            } else {
                div { style: "display: flex; flex-direction: column; gap: 10px;",
                    for a in filtered {
                        {
                            let aid_del = a.id.clone();
                            let ach_edit = a.clone();
                            let cite_text = format_achievement_citation(&a, *cite_style.read());
                            rsx! {
                                div {
                                    key: "{a.id}",
                                    class: "ws-card",
                                    style: "padding: 14px 18px;",
                                    div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 12px;",
                                        div { style: "min-width: 0; flex: 1;",
                                            div { style: "display: flex; flex-wrap: wrap; align-items: center; gap: 6px;",
                                                if !a.short_code.is_empty() {
                                                    span { class: "folio-version-pill", "{a.short_code}" }
                                                }
                                                span { class: "pill pill-muted", "{a.achievement_type}" }
                                                if !a.journal_tier_snapshot.is_empty() {
                                                    span { class: "pill pill-brand", "{a.journal_tier_snapshot}" }
                                                }
                                                if a.assessment_points > 0 {
                                                    span {
                                                        class: if a.points_confirmed { "pill pill-success" } else { "pill pill-internal" },
                                                        if a.points_confirmed {
                                                            "✓ 已认定 {a.assessment_points} 分"
                                                        } else {
                                                            "待认定 {a.assessment_points} 分"
                                                        }
                                                    }
                                                }
                                                for (_, ptitle, rank) in &a.project_links {
                                                    span { class: "pill pill-purple",
                                                        "课题第{rank}资助：{ptitle.chars().take(14).collect::<String>()}"
                                                    }
                                                }
                                            }
                                            div { style: "font-size: 15px; font-weight: 700; margin-top: 6px;", "{a.title}" }
                                            div { style: "font-size: 12.5px; color: var(--text-secondary); margin-top: 3px;",
                                                "{a.authors_text} · "
                                                strong { "{a.venue_name}" }
                                                if let Some(pd) = &a.published_date { " · {pd}" }
                                                if !a.doi.is_empty() { " · DOI: {a.doi}" }
                                            }
                                            div {
                                                class: "ws-subtle",
                                                style: "padding: 6px 10px; margin-top: 8px; font-size: 12px; color: var(--text-secondary); font-family: Georgia, 'Songti SC', serif;",
                                                "{cite_text}"
                                            }
                                        }

                                        div { style: "display: flex; gap: 4px; flex-shrink: 0;",
                                            button {
                                                class: "ws-btn-ghost",
                                                onclick: move |_| editing_ach.set(Some(ach_edit.clone())),
                                                "编辑"
                                            }
                                            button {
                                                class: "ws-btn-ghost",
                                                style: "color: var(--danger);",
                                                onclick: move |_| {
                                                    if store.db.read().borrow_mut().soft_delete_achievement(&aid_del).is_ok() {
                                                        store.bump();
                                                        store.show_toast("成果已移入回收站");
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

            if *show_create.read() {
                AchievementFormModal {
                    existing: None,
                    projects: projects.clone(),
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| show_create.set(false),
                }
            }

            if let Some(ach) = editing_ach.read().clone() {
                AchievementFormModal {
                    existing: Some(ach),
                    projects,
                    research_lines: research_lines.iter().map(|r| r.name.clone()).collect(),
                    on_close: move |_| editing_ach.set(None),
                }
            }
        }
    }
}

#[component]
fn AchievementFormModal(
    existing: Option<Achievement>,
    projects: Vec<Project>,
    research_lines: Vec<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let edit_id = existing.as_ref().map(|a| a.id.clone());

    let mut short_code = use_signal(|| existing.as_ref().map(|a| a.short_code.clone()).unwrap_or_default());
    let mut title = use_signal(|| existing.as_ref().map(|a| a.title.clone()).unwrap_or_default());
    let mut atype = use_signal(|| existing.as_ref().map(|a| a.achievement_type.clone()).unwrap_or_else(|| "期刊论文".to_string()));
    let mut authors = use_signal(|| existing.as_ref().map(|a| a.authors_text.clone()).unwrap_or_default());
    let mut venue = use_signal(|| existing.as_ref().map(|a| a.venue_name.clone()).unwrap_or_default());
    let mut tier = use_signal(|| existing.as_ref().map(|a| a.journal_tier_snapshot.clone()).unwrap_or_default());
    let mut pub_date = use_signal(|| existing.as_ref().and_then(|a| a.published_date.clone()).unwrap_or_default());
    let mut vol = use_signal(|| existing.as_ref().map(|a| a.volume_issue_pages.clone()).unwrap_or_default());
    let mut doi = use_signal(|| existing.as_ref().map(|a| a.doi.clone()).unwrap_or_default());
    let mut line = use_signal(|| existing.as_ref().map(|a| a.research_line.clone()).unwrap_or_default());
    let mut pts = use_signal(|| existing.as_ref().map(|a| a.assessment_points.to_string()).unwrap_or_else(|| "0".to_string()));
    let mut pts_conf = use_signal(|| existing.as_ref().map(|a| a.points_confirmed).unwrap_or(false));
    let mut notes = use_signal(|| existing.as_ref().map(|a| a.notes.clone()).unwrap_or_default());
    let mut funded_pid = use_signal(|| {
        existing
            .as_ref()
            .and_then(|a| a.project_links.first().map(|(pid, _, _)| pid.clone()))
            .unwrap_or_default()
    });
    let mut funding_rank = use_signal(|| {
        existing
            .as_ref()
            .and_then(|a| a.project_links.first().map(|(_, _, r)| r.to_string()))
            .unwrap_or_else(|| "1".to_string())
    });

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px; max-height: 86vh; overflow-y: auto;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 14px 0; font-size: 16px;",
                    if edit_id.is_some() { "编辑科研成果" } else { "登记科研成果" }
                }
                div { style: "display: grid; grid-template-columns: 100px 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "编号" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{short_code}",
                            oninput: move |e| short_code.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "成果名称 *" }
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
                        label { class: "form-label", "成果类型" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{atype}",
                            onchange: move |e| atype.set(e.value()),
                            for at in ACHIEVEMENT_TYPES {
                                option { value: "{at}", "{at}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "全部作者（留空默认本人）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{authors}",
                            oninput: move |e| authors.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "发表载体 / 期刊 / 采纳部门" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "输入校定目录刊名将自动快照级别",
                            value: "{venue}",
                            oninput: move |e| venue.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "校定级别 / 批示层级" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 顶级 / 一级 / 省级采纳",
                            value: "{tier}",
                            oninput: move |e| tier.set(e.value())
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "发表/采纳日期" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2026-10",
                            value: "{pub_date}",
                            oninput: move |e| pub_date.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "卷期页码" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "2026(4): 15-32",
                            value: "{vol}",
                            oninput: move |e| vol.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "DOI" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            value: "{doi}",
                            oninput: move |e| doi.set(e.value())
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 2fr 1fr; gap: 10px;",
                    div { class: "form-field",
                        label { class: "form-label", "关联资助课题（联动结项硬指标核验）" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{funded_pid}",
                            onchange: move |e| funded_pid.set(e.value()),
                            option { value: "", "未绑定课题资助" }
                            for p in &projects {
                                option { key: "{p.id}", value: "{p.id}",
                                    if !p.short_code.is_empty() { "[{p.short_code}] {p.title}" } else { "{p.title}" }
                                }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "资助标注位次" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{funding_rank}",
                            onchange: move |e| funding_rank.set(e.value()),
                            option { value: "1", "第 1 资助标注" }
                            option { value: "2", "第 2 资助标注" }
                        }
                    }
                }
                div { style: "display: grid; grid-template-columns: 1fr 1fr auto; gap: 10px; align-items: end;",
                    div { class: "form-field",
                        label { class: "form-label", "研究主线" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            list: "ach-line-list",
                            value: "{line}",
                            oninput: move |e| line.set(e.value())
                        }
                        datalist { id: "ach-line-list",
                            for rl in &research_lines {
                                option { value: "{rl}" }
                            }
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
                div { class: "form-field",
                    label { class: "form-label", "备注" }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%;",
                        rows: "2",
                        value: "{notes}",
                        oninput: move |e| notes.set(e.value())
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px;",
                    button { class: "ws-btn-secondary", onclick: move |_| on_close.call(()), "取消" }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let fpid = funded_pid.read().clone();
                            let rank = funding_rank.read().parse::<i32>().unwrap_or(1);
                            let project_funding_links = if !fpid.is_empty() {
                                vec![(fpid, rank)]
                            } else {
                                Vec::new()
                            };
                            let pd = pub_date.read().trim().to_string();

                            let input = NewAchievementInput {
                                short_code: short_code.read().clone(),
                                title: title.read().clone(),
                                achievement_type: atype.read().clone(),
                                authors_text: authors.read().clone(),
                                first_affiliation: existing.as_ref().map(|a| a.first_affiliation.clone()).unwrap_or_else(|| "示例高校".to_string()),
                                journal_id: None,
                                venue_name: venue.read().clone(),
                                journal_tier_snapshot: tier.read().clone(),
                                published_date: if pd.is_empty() { None } else { Some(pd) },
                                published_year: None,
                                volume_issue_pages: vol.read().clone(),
                                doi: doi.read().clone(),
                                notes: notes.read().clone(),
                                research_line: line.read().clone(),
                                assessment_points: pts.read().parse().unwrap_or(0),
                                points_confirmed: *pts_conf.read(),
                                related_codes: existing.as_ref().map(|a| a.related_codes.clone()).unwrap_or_default(),
                                events: existing.as_ref().map(|a| a.events.clone()).unwrap_or_default(),
                                project_funding_links,
                                visibility: existing.as_ref().map(|a| a.visibility).unwrap_or_default(),
                            };

                            let res = if let Some(id) = &edit_id {
                                store.db.read().borrow_mut().update_achievement(id, &input)
                            } else {
                                store.db.read().borrow_mut().create_achievement(&input)
                            };
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("科研成果已保存");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存成果"
                    }
                }
            }
        }
    }
}

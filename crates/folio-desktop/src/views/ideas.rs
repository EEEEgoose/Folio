use dioxus::prelude::*;
use folio_core::{
    Idea, NewIdeaInput, NewResearchLogInput, Visibility, IDEA_INTENDED_OUTPUTS,
    IDEA_MATURITY_STAGES,
};

use crate::state::AppStore;
use crate::views::workbench::IdeaEditModal;

#[component]
pub fn IdeasView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut active_tab = use_signal(|| "ideas".to_string());
    let pending_tab = store.ideas_jump_tab.read().clone();
    if let Some(jump_tab) = pending_tab {
        store.ideas_jump_tab.set(None);
        active_tab.set(jump_tab);
    }

    let mut stage_filter = use_signal(|| "all".to_string());
    let mut editing_idea = use_signal(|| Option::<Idea>::None);

    // 新建灵感表单
    let mut title = use_signal(String::new);
    let mut problem = use_signal(String::new);
    let mut feasibility = use_signal(String::new);
    let mut output = use_signal(|| "期刊论文".to_string());
    let mut vis = use_signal(|| Visibility::Private);

    // 新建科研日志表单
    let mut log_date = use_signal(AppStore::today_ymd);
    let mut log_content = use_signal(String::new);
    let mut log_words = use_signal(|| "0".to_string());

    // 批注输入
    let mut comment_target = use_signal(|| Option::<String>::None);
    let mut comment_text = use_signal(String::new);

    let (ideas, logs) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_ideas().unwrap_or_default(),
            db.list_research_logs(100).unwrap_or_default(),
        )
    };

    let filtered_ideas: Vec<Idea> = ideas
        .iter()
        .filter(|i| *stage_filter.read() == "all" || i.maturity_stage == *stage_filter.read())
        .cloned()
        .collect();

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "灵感与科研日志" }
                        span { class: "pill pill-warning", "选题池 {ideas.len()} 项" }
                        span { class: "pill pill-success", "推进日志 {logs.len()} 篇" }
                    }
                    p { class: "page-subtitle",
                        "捕捉一闪而过的学术问题意识、文献批注与每日写作推进记录，默认本机私密保存"
                    }
                }
                div { class: "seg-tabs",
                    button {
                        class: if *active_tab.read() != "logs" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| active_tab.set("ideas".to_string()),
                        "💡 选题灵感池 ({ideas.len()})"
                    }
                    button {
                        class: if *active_tab.read() == "logs" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| active_tab.set("logs".to_string()),
                        "📓 科研推进日志 ({logs.len()})"
                    }
                }
            }

            if *active_tab.read() != "logs" {
                div { class: "wb-columns",
                    // 左：灵感列表 + 阶段过滤
                    div { class: "ws-card", style: "padding: 16px;",
                        div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 14px;",
                            button {
                                class: if *stage_filter.read() == "all" { "filter-chip active" } else { "filter-chip" },
                                onclick: move |_| stage_filter.set("all".to_string()),
                                "全部阶段 ({ideas.len()})"
                            }
                            for st in IDEA_MATURITY_STAGES {
                                {
                                    let st_s = (*st).to_string();
                                    let cnt = ideas.iter().filter(|i| i.maturity_stage == st_s).count();
                                    rsx! {
                                        button {
                                            key: "st-{st}",
                                            class: if *stage_filter.read() == st_s { "filter-chip active" } else { "filter-chip" },
                                            onclick: move |_| stage_filter.set(st_s.clone()),
                                            "{st} ({cnt})"
                                        }
                                    }
                                }
                            }
                        }

                        if filtered_ideas.is_empty() {
                            div {
                                class: "ws-subtle",
                                style: "padding: 32px 16px; text-align: center; color: var(--text-muted);",
                                "当前阶段下暂无选题灵感，可在右侧卡片录入新选题。"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 10px;",
                                for idea in filtered_ideas {
                                    {
                                        let id_stage = idea.id.clone();
                                        let id_pin = idea.id.clone();
                                        let id_del = idea.id.clone();
                                        let id_cmt_btn = idea.id.clone();
                                        let id_cmt_save = idea.id.clone();
                                        let idea_edit = idea.clone();
                                        let show_cmt = comment_target.read().as_deref() == Some(idea.id.as_str());

                                        rsx! {
                                            div {
                                                key: "{idea.id}",
                                                class: "ws-subtle",
                                                style: "padding: 13px 15px;",
                                                div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 10px;",
                                                    div {
                                                        div { style: "font-size: 15px; font-weight: 600;",
                                                            if idea.is_pinned {
                                                                span { style: "margin-right: 5px;", "📌" }
                                                            }
                                                            "{idea.title}"
                                                        }
                                                        div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-top: 5px;",
                                                            span { class: "pill pill-brand", "拟产出：{idea.intended_output}" }
                                                            span {
                                                                class: if idea.visibility == Visibility::Private { "pill pill-muted" } else { "pill pill-purple" },
                                                                "{idea.visibility.short_badge_zh()}"
                                                            }
                                                            for tag in &idea.tags {
                                                                span { class: "pill pill-muted", "#{tag}" }
                                                            }
                                                        }
                                                    }
                                                    select {
                                                        class: "ws-select",
                                                        style: "padding: 4px 8px; font-size: 12px;",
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
                                                    div { style: "margin-top: 8px; font-size: 13px; color: var(--text-primary);",
                                                        strong { style: "color: var(--text-secondary);", "问题意识：" }
                                                        "{idea.problem_statement}"
                                                    }
                                                }
                                                if !idea.feasibility_note.is_empty() {
                                                    div { style: "margin-top: 4px; font-size: 12.5px; color: var(--text-secondary);",
                                                        strong { "史料与方法：" }
                                                        "{idea.feasibility_note}"
                                                    }
                                                }
                                                if !idea.source_note.is_empty() {
                                                    div { style: "margin-top: 4px; font-size: 12px; color: var(--text-muted);",
                                                        "启发来源：{idea.source_note}"
                                                    }
                                                }

                                                if !idea.comments.is_empty() {
                                                    div { style: "margin-top: 9px; padding-top: 8px; border-top: 1px dashed var(--border-strong); display: flex; flex-direction: column; gap: 5px;",
                                                        for c in &idea.comments {
                                                            div { key: "{c.id}", style: "font-size: 12px; color: var(--text-secondary);",
                                                                strong { "{c.user_name}：" }
                                                                "{c.content}"
                                                            }
                                                        }
                                                    }
                                                }

                                                if show_cmt {
                                                    div { style: "display: flex; gap: 6px; margin-top: 8px;",
                                                        input {
                                                            class: "ws-input",
                                                            style: "flex: 1;",
                                                            placeholder: "追加延伸思考或文献批注...",
                                                            value: "{comment_text}",
                                                            oninput: move |e| comment_text.set(e.value())
                                                        }
                                                        button {
                                                            class: "ws-btn-primary",
                                                            style: "padding: 5px 11px; font-size: 12px;",
                                                            onclick: move |_| {
                                                                let txt = comment_text.read().clone();
                                                                if store.db.read().borrow().add_idea_comment(&id_cmt_save, &txt).is_ok() {
                                                                    comment_text.set(String::new());
                                                                    comment_target.set(None);
                                                                    store.bump();
                                                                }
                                                            },
                                                            "添加批注"
                                                        }
                                                    }
                                                }

                                                div { style: "display: flex; justify-content: flex-end; gap: 4px; margin-top: 8px;",
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        onclick: move |_| {
                                                            if comment_target.read().as_deref() == Some(id_cmt_btn.as_str()) {
                                                                comment_target.set(None);
                                                            } else {
                                                                comment_target.set(Some(id_cmt_btn.clone()));
                                                            }
                                                        },
                                                        "批注 ({idea.comments.len()})"
                                                    }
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
                                                        onclick: move |_| editing_idea.set(Some(idea_edit.clone())),
                                                        "编辑"
                                                    }
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: "color: var(--danger);",
                                                        onclick: move |_| {
                                                            if store.db.read().borrow_mut().soft_delete_idea(&id_del).is_ok() {
                                                                store.bump();
                                                                store.show_toast("选题灵感已移入回收站");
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

                    // 右：新建选题灵感卡片
                    div { class: "ws-card", style: "padding: 16px;",
                        h3 { style: "margin: 0 0 12px 0; font-size: 15px;", "+ 深度录入选题灵感" }
                        div { class: "form-field",
                            label { class: "form-label", "选题标题 *" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                placeholder: "拟定工作题目或核心研究对象",
                                value: "{title}",
                                oninput: move |e| title.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "核心问题意识 / 学术对话切入点" }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%;",
                                rows: "3",
                                placeholder: "既有研究有何盲区？拟回应哪一核心理论争鸣？",
                                value: "{problem}",
                                oninput: move |e| problem.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "史料 / 田野 / 数据可行性评估" }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%;",
                                rows: "2",
                                placeholder: "核心档案或样本获取路径...",
                                value: "{feasibility}",
                                oninput: move |e| feasibility.set(e.value())
                            }
                        }
                        div { class: "form-grid-2",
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
                                    option { value: "private", "本机私密（不上云）" }
                                    option { value: "lab_shared", "课题组共享" }
                                    option { value: "faculty_only", "仅组内教师可见" }
                                }
                            }
                        }
                        button {
                            class: "ws-btn-primary",
                            style: "width: 100%;",
                            onclick: move |_| {
                                let res = store.db.read().borrow_mut().create_idea(&NewIdeaInput {
                                    title: title.read().clone(),
                                    problem_statement: problem.read().clone(),
                                    feasibility_note: feasibility.read().clone(),
                                    intended_output: output.read().clone(),
                                    visibility: *vis.read(),
                                    ..Default::default()
                                });
                                match res {
                                    Ok(_) => {
                                        title.set(String::new());
                                        problem.set(String::new());
                                        feasibility.set(String::new());
                                        store.bump();
                                        store.show_toast("新选题灵感已入库");
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            "保存至本地选题池"
                        }
                    }
                }
            } else {
                // 科研推进日志页签
                div { class: "wb-columns",
                    div { class: "ws-card", style: "padding: 16px;",
                        h3 { style: "margin: 0 0 12px 0; font-size: 15px;", "科研推进时间流" }
                        if logs.is_empty() {
                            div {
                                class: "ws-subtle",
                                style: "padding: 28px 16px; text-align: center; color: var(--text-muted);",
                                "暂无推进日志，右侧可记录今日阅读、田野或写作字数增量。"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 8px;",
                                for l in logs {
                                    {
                                        let id_del = l.id.clone();
                                        rsx! {
                                            div {
                                                key: "{l.id}",
                                                class: "ws-subtle",
                                                style: "padding: 11px 14px; display: flex; justify-content: space-between; align-items: flex-start; gap: 10px;",
                                                div {
                                                    div { style: "display: flex; gap: 8px; align-items: center; font-size: 12px; color: var(--text-muted);",
                                                        strong { style: "color: var(--brand);", "{l.log_date}" }
                                                        if l.word_count_delta != 0 {
                                                            span { class: "pill pill-success", "+{l.word_count_delta} 字" }
                                                        }
                                                        if let Some(link) = &l.linked_entity_title {
                                                            span { class: "pill pill-muted", "@{link}" }
                                                        }
                                                    }
                                                    div { style: "font-size: 13.5px; margin-top: 4px;", "{l.content}" }
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--danger);",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().soft_delete_research_log(&id_del).is_ok() {
                                                            store.bump();
                                                            store.show_toast("日志已移入回收站");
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

                    div { class: "ws-card", style: "padding: 16px;",
                        h3 { style: "margin: 0 0 12px 0; font-size: 15px;", "+ 记录科研推进日志" }
                        div { class: "form-grid-2",
                            div { class: "form-field",
                                label { class: "form-label", "日志日期" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    r#type: "date",
                                    value: "{log_date}",
                                    oninput: move |e| log_date.set(e.value())
                                }
                            }
                            div { class: "form-field",
                                label { class: "form-label", "今日净增字数" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    r#type: "number",
                                    value: "{log_words}",
                                    oninput: move |e| log_words.set(e.value())
                                }
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "推进纪要 *" }
                            textarea {
                                class: "ws-textarea",
                                style: "width: 100%;",
                                rows: "4",
                                placeholder: "记录今日史料梳理进展、核心论证突破或审稿意见回应...",
                                value: "{log_content}",
                                oninput: move |e| log_content.set(e.value())
                            }
                        }
                        button {
                            class: "ws-btn-primary",
                            style: "width: 100%;",
                            onclick: move |_| {
                                let words = log_words.read().trim().parse::<i32>().unwrap_or(0);
                                let res = store.db.read().borrow_mut().create_research_log(&NewResearchLogInput {
                                    log_date: log_date.read().clone(),
                                    content: log_content.read().clone(),
                                    word_count_delta: words,
                                    linked_entity_title: None,
                                    visibility: Visibility::Private,
                                    tags: Vec::new(),
                                });
                                match res {
                                    Ok(_) => {
                                        log_content.set(String::new());
                                        log_words.set("0".to_string());
                                        store.bump();
                                        store.show_toast("科研日志已保存并更新 21 天热力图");
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            "保存推进日志"
                        }
                    }
                }
            }

            if let Some(idea) = editing_idea.read().clone() {
                IdeaEditModal {
                    idea,
                    on_close: move |_| editing_idea.set(None),
                }
            }
        }
    }
}

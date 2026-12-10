use dioxus::prelude::*;
use folio_core::{
    LedgerEntityType, LedgerTimelineEvent, PROJECT_TOPIC_PRESETS, TIMELINE_EVENT_KINDS,
    WRITING_TOPIC_PRESETS,
};

use crate::state::AppStore;

/// 分组话题延伸想法流组件（挂载于课题项目与写作稿件详情抽屉内）
#[component]
pub fn TopicThoughtStreamPanel(entity_type: String, entity_id: String) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let presets = if entity_type == "project" {
        PROJECT_TOPIC_PRESETS
    } else {
        WRITING_TOPIC_PRESETS
    };

    let mut topic_input = use_signal(|| presets[0].to_string());
    let mut note_content = use_signal(String::new);

    let groups = store
        .db
        .read()
        .borrow()
        .list_topic_note_groups(&entity_type, &entity_id)
        .unwrap_or_default();

    let et_for_add = entity_type.clone();
    let eid_for_add = entity_id.clone();

    rsx! {
        div {
            div { class: "ws-subtle", style: "padding: 12px; margin-bottom: 14px;",
                div { style: "font-size: 12px; font-weight: 600; color: var(--text-secondary); margin-bottom: 6px;",
                    "选择或输入话题分组"
                }
                div { style: "display: flex; flex-wrap: wrap; gap: 5px; margin-bottom: 8px;",
                    for p in presets {
                        {
                            let ps = (*p).to_string();
                            let active = *topic_input.read() == ps;
                            rsx! {
                                button {
                                    key: "preset-{p}",
                                    class: if active { "filter-chip active" } else { "filter-chip" },
                                    onclick: move |_| topic_input.set(ps.clone()),
                                    "{p}"
                                }
                            }
                        }
                    }
                }
                input {
                    class: "ws-input",
                    style: "width: 100%; margin-bottom: 7px;",
                    placeholder: "自定义话题名称（留空默认归入「通用延伸思考」）",
                    value: "{topic_input}",
                    oninput: move |e| topic_input.set(e.value())
                }
                textarea {
                    class: "ws-textarea",
                    style: "width: 100%; margin-bottom: 8px;",
                    rows: "2",
                    placeholder: "记录写作/课题推进中冒出的新论据、文献对话或延伸选题构想...",
                    value: "{note_content}",
                    oninput: move |e| note_content.set(e.value())
                }
                div { style: "display: flex; justify-content: flex-end;",
                    button {
                        class: "ws-btn-primary",
                        style: "padding: 5px 12px; font-size: 12.5px;",
                        onclick: move |_| {
                            let res = store.db.read().borrow().append_topic_note(
                                &et_for_add,
                                &eid_for_add,
                                &topic_input.read(),
                                &note_content.read(),
                            );
                            match res {
                                Ok(_) => {
                                    note_content.set(String::new());
                                    store.bump();
                                    store.show_toast("延伸思考已追加至当前话题流");
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "+ 追加话题思考"
                    }
                }
            }

            if groups.is_empty() {
                div { style: "padding: 20px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                    "当前暂无话题延伸思考记录。推进过程中冒出的支线灵感可随时按话题沉淀在此，并支持一键孵化至选题池。"
                }
            } else {
                div { style: "display: flex; flex-direction: column; gap: 12px;",
                    for grp in groups {
                        div {
                            key: "tgrp-{grp.topic}",
                            class: "ws-card",
                            style: "padding: 12px 14px;",
                            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                                div { style: "display: flex; align-items: center; gap: 6px;",
                                    strong { style: "font-size: 13.5px;", "# {grp.topic}" }
                                    span { class: "pill pill-muted", "{grp.notes.len()} 条" }
                                }
                                if grp.adopted_count > 0 {
                                    span { class: "pill pill-success", "已采纳 {grp.adopted_count}" }
                                }
                            }
                            div { style: "display: flex; flex-direction: column; gap: 8px;",
                                for (idx, note) in grp.notes.iter().enumerate() {
                                    {
                                        let nid_adopt = note.id.clone();
                                        let nid_prom = note.id.clone();
                                        let nid_del = note.id.clone();
                                        let has_promoted = note.promoted_idea_id.is_some();
                                        rsx! {
                                            div {
                                                key: "{note.id}",
                                                class: "ws-subtle",
                                                style: "padding: 9px 11px;",
                                                div { style: "display: flex; justify-content: space-between; align-items: center; font-size: 11.5px; color: var(--text-muted); margin-bottom: 4px;",
                                                    span { "#{idx + 1} · {note.author_name}" }
                                                    div { style: "display: flex; gap: 5px;",
                                                        if note.is_adopted {
                                                            span { class: "pill pill-success", "✓ 已采纳吸收" }
                                                        }
                                                        if has_promoted {
                                                            span { class: "pill pill-warning", "💡 已转选题池" }
                                                        }
                                                    }
                                                }
                                                div { style: "font-size: 13px; white-space: pre-wrap;", "{note.content}" }
                                                div { style: "display: flex; justify-content: flex-end; gap: 4px; margin-top: 6px;",
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        onclick: move |_| {
                                                            if store.db.read().borrow().toggle_topic_note_adopted(&nid_adopt).is_ok() {
                                                                store.bump();
                                                            }
                                                        },
                                                        if note.is_adopted { "取消采纳" } else { "标记采纳" }
                                                    }
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: "color: var(--brand);",
                                                        onclick: move |_| {
                                                            let res = store.db.read().borrow_mut().promote_topic_note_to_idea(&nid_prom);
                                                            match res {
                                                                Ok(idea) => {
                                                                    store.bump();
                                                                    store.show_toast(format!("已孵化至选题灵感池：{}", idea.title));
                                                                }
                                                                Err(e) => store.show_toast(e.to_string()),
                                                            }
                                                        },
                                                        if has_promoted { "已孵化灵感" } else { "💡 孵化为选题灵感" }
                                                    }
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: "color: var(--danger);",
                                                        onclick: move |_| {
                                                            if store.db.read().borrow().delete_topic_note(&nid_del).is_ok() {
                                                                store.bump();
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
            }
        }
    }
}

/// 统一时间轴节点维护面板（课题 / 写作 / 成果通用）
#[component]
pub fn TimelineEventsPanel(
    entity_type: LedgerEntityType,
    entity_id: String,
    events: Vec<LedgerTimelineEvent>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let mut ev_date = use_signal(AppStore::today_ymd);
    let mut ev_kind = use_signal(|| "进展".to_string());
    let mut ev_text = use_signal(String::new);

    rsx! {
        div {
            div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                "⏱ 关键时间轴节点（{events.len()}）"
            }
            div { style: "display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 10px;",
                input {
                    class: "ws-input",
                    style: "width: 136px;",
                    placeholder: "YYYY-MM-DD",
                    value: "{ev_date}",
                    oninput: move |e| ev_date.set(e.value())
                }
                select {
                    class: "ws-select",
                    value: "{ev_kind}",
                    onchange: move |e| ev_kind.set(e.value()),
                    for k in TIMELINE_EVENT_KINDS {
                        option { value: "{k}", "{k}" }
                    }
                }
                input {
                    class: "ws-input",
                    style: "flex: 1; min-width: 160px;",
                    placeholder: "节点说明（如：一审退修 / 提交中期报告）",
                    value: "{ev_text}",
                    oninput: move |e| ev_text.set(e.value())
                }
                button {
                    class: "ws-btn-secondary",
                    style: "padding: 5px 11px; font-size: 12px;",
                    onclick: move |_| {
                        let ev = LedgerTimelineEvent {
                            id: None,
                            d: ev_date.read().trim().to_string(),
                            k: ev_kind.read().clone(),
                            t: ev_text.read().trim().to_string(),
                            reminder: None,
                        };
                        let res = store.db.read().borrow().append_timeline_event(entity_type, &entity_id, ev);
                        match res {
                            Ok(_) => {
                                ev_text.set(String::new());
                                store.bump();
                                store.show_toast("已追加时间轴节点");
                            }
                            Err(e) => store.show_toast(e.to_string()),
                        }
                    },
                    "+ 记录节点"
                }
            }

            if events.is_empty() {
                div { style: "font-size: 12px; color: var(--text-muted); padding: 8px 0;",
                    "暂无手动记录节点"
                }
            } else {
                div { style: "display: flex; flex-direction: column; gap: 6px;",
                    for (idx, ev) in events.iter().enumerate() {
                        div {
                            key: "ev-{idx}-{ev.d}",
                            class: "ws-subtle",
                            style: "padding: 7px 10px; display: flex; align-items: center; gap: 8px; font-size: 12.5px;",
                            span { style: "font-family: ui-monospace, monospace; font-weight: 600; color: var(--brand);", "{ev.d}" }
                            span { class: "pill pill-muted", "{ev.k}" }
                            span { style: "color: var(--text-primary);",
                                if ev.t.is_empty() { "—" } else { "{ev.t}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

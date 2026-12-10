use std::time::Instant;

use dioxus::prelude::*;
use folio_core::{GlobalSearchHit, NavRoute, SearchEntityKind};

use crate::state::AppStore;

#[component]
pub fn CmdKModal() -> Element {
    let mut store = use_context::<AppStore>();
    if !*store.cmdk_open.read() {
        return rsx! {};
    }

    let mut query = use_signal(String::new);
    let _rev = *store.revision.read();
    let q_val = query.read().clone();

    let t0 = Instant::now();
    let hits: Vec<GlobalSearchHit> = if q_val.trim().is_empty() {
        Vec::new()
    } else {
        store
            .db
            .read()
            .borrow()
            .global_search(&q_val, 6)
            .unwrap_or_default()
    };
    let elapsed_us = t0.elapsed().as_micros();

    let mut jump_to_hit = move |hit: GlobalSearchHit| {
        if hit.target_route == NavRoute::Journals {
            store.journal_jump_query.set(hit.focus_query);
        } else if hit.target_route == NavRoute::Ideas {
            store.ideas_jump_tab.set(hit.focus_query);
        } else if matches!(hit.target_route, NavRoute::Projects | NavRoute::Writings | NavRoute::Achievements) {
            store.entity_jump_id.set(hit.focus_query);
        }
        store.navigate(hit.target_route);
    };

    let first_hit = hits.first().cloned();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| store.cmdk_open.set(false),
            div {
                class: "modal-card",
                onclick: move |e| e.stop_propagation(),

                div { class: "cmdk-input-bar",
                    span { style: "color: var(--text-muted); font-size: 15px;", "⌕" }
                    input {
                        class: "cmdk-input",
                        autofocus: true,
                        placeholder: "检索 678 校定期刊 / 外文 SSCI / 双轨待办 / 选题灵感 / 模块跳转...",
                        value: "{query}",
                        oninput: move |e| query.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Escape {
                                store.cmdk_open.set(false);
                            } else if e.key() == Key::Enter {
                                if let Some(hit) = first_hit.clone() {
                                    jump_to_hit(hit);
                                }
                            }
                        }
                    }
                    button {
                        class: "kbd-tag",
                        style: "cursor: pointer;",
                        onclick: move |_| store.cmdk_open.set(false),
                        "ESC"
                    }
                }

                div { class: "cmdk-body",
                    if q_val.trim().is_empty() {
                        div { style: "padding: 12px 10px; color: var(--text-secondary); font-size: 12.5px;",
                            div { style: "font-weight: 600; color: var(--text-primary); margin-bottom: 8px;",
                                "本地 SQLite 毫秒级全局检索提示"
                            }
                            div { style: "margin-bottom: 6px;", "• 输入刊名或 ISSN，如「中国社会科学」「历史研究」「American Political」「0003-0554」" }
                            div { style: "margin-bottom: 6px;", "• 输入待办或选题灵感关键词，直接定位双轨截止任务与研究笔记" }
                            div { "• 输入模块名如「教学」「动态」「Zotero」「设置」快速切换工作区（外围模块已全部保留）" }
                        }
                    } else if hits.is_empty() {
                        div { style: "padding: 24px 12px; text-align: center; color: var(--text-muted);",
                            "未找到匹配「{q_val}」的本地记录"
                        }
                    } else {
                        for kind in [
                            SearchEntityKind::ModuleNav,
                            SearchEntityKind::Project,
                            SearchEntityKind::Writing,
                            SearchEntityKind::Achievement,
                            SearchEntityKind::Journal,
                            SearchEntityKind::Todo,
                            SearchEntityKind::Idea,
                            SearchEntityKind::ResearchLog,
                        ] {
                            {
                                let group_items: Vec<GlobalSearchHit> = hits
                                    .iter()
                                    .filter(|h| h.kind == kind)
                                    .cloned()
                                    .collect();
                                if group_items.is_empty() {
                                    rsx! {}
                                } else {
                                    rsx! {
                                        div { style: "margin-bottom: 8px;",
                                            div {
                                                style: "font-size: 11px; font-weight: 600; color: var(--text-muted); padding: 4px 10px;",
                                                "{kind.group_label_zh()}（{group_items.len()}）"
                                            }
                                            for item in group_items {
                                                {
                                                    let hit_clone = item.clone();
                                                    let badge_cls = match item.kind {
                                                        SearchEntityKind::Project => "pill pill-purple",
                                                        SearchEntityKind::Writing => "pill pill-internal",
                                                        SearchEntityKind::Achievement => "pill pill-success",
                                                        SearchEntityKind::Journal => "pill pill-brand",
                                                        SearchEntityKind::Todo if item.badge.contains("红标") => "pill pill-official",
                                                        SearchEntityKind::Todo => "pill pill-internal",
                                                        SearchEntityKind::Idea => "pill pill-warning",
                                                        _ => "pill pill-muted",
                                                    };
                                                    rsx! {
                                                        button {
                                                            key: "{item.id}",
                                                            class: "cmdk-hit",
                                                            onclick: move |_| jump_to_hit(hit_clone.clone()),
                                                            div { style: "min-width: 0;",
                                                                div { style: "font-size: 13.5px; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;",
                                                                    "{item.title}"
                                                                }
                                                                div { style: "font-size: 11.5px; color: var(--text-muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;",
                                                                    "{item.subtitle}"
                                                                }
                                                            }
                                                            span { class: "{badge_cls}", "{item.badge}" }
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

                div { class: "cmdk-footer",
                    span { "100% 本机 SQLite 离线检索 · 回车直达首条结果" }
                    span {
                        if !q_val.trim().is_empty() {
                            "共 {hits.len()} 条 · 耗时 {elapsed_us} µs"
                        } else {
                            "⌘K / Ctrl+K 随时唤起"
                        }
                    }
                }
            }
        }
    }
}

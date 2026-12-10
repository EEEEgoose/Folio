use std::time::Duration;

use dioxus::prelude::*;
use folio_core::{
    parse_crossref_works_json, parse_rss_or_atom_xml, FeedItem, NavRoute, NewFeedSourceInput,
    ParsedFeedEntry, Visibility,
};

use crate::state::AppStore;

#[component]
pub fn FeedsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut filter_tab = use_signal(|| "all".to_string());
    let mut query = use_signal(String::new);
    let mut show_add_source = use_signal(|| false);
    let mut polling = use_signal(|| false);
    let mut active_note_id = use_signal(|| Option::<String>::None);
    let mut note_draft = use_signal(String::new);
    let mut rec_draft = use_signal(String::new);

    // 新增订阅源表单
    let mut src_name = use_signal(String::new);
    let mut src_type = use_signal(|| "crossref".to_string());
    let mut src_url = use_signal(String::new);
    let mut src_issn = use_signal(String::new);
    let mut src_cat = use_signal(|| "期刊最新目录".to_string());

    let cur_tab = filter_tab.read().clone();
    let (sources, all_items) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_feed_sources().unwrap_or_default(),
            db.list_feed_items(
                cur_tab == "unread",
                cur_tab == "starred",
                cur_tab == "recommended",
            )
            .unwrap_or_default(),
        )
    };

    let q = query.read().trim().to_lowercase();
    let items: Vec<FeedItem> = all_items
        .into_iter()
        .filter(|it| {
            q.is_empty()
                || it.title.to_lowercase().contains(&q)
                || it.source_name.to_lowercase().contains(&q)
                || it.authors.to_lowercase().contains(&q)
                || it.summary.to_lowercase().contains(&q)
        })
        .collect();

    let unread_total = store
        .db
        .read()
        .borrow()
        .list_feed_items(true, false, false)
        .map(|v| v.len())
        .unwrap_or(0);

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "科研动态与期刊最新目录雷达" }
                        span { class: "pill pill-brand", "订阅源 {sources.len()} 个" }
                        span { class: "pill pill-internal", "未读 {unread_total} 篇" }
                    }
                    p { class: "page-subtitle",
                        "本机按需轮询学术期刊 RSS / Atom 与 Crossref ISSN 最新发表目录 · 支持星标批注、组内好文推荐及一键转化为「选题灵感」"
                    }
                }
                div { style: "display: flex; gap: 8px; flex-wrap: wrap;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| {
                            let cur = *show_add_source.read();
                            show_add_source.set(!cur);
                        },
                        if *show_add_source.read() { "收起订阅源表单" } else { "+ 新增 RSS / Crossref 订阅源" }
                    }
                    button {
                        class: "ws-btn-primary",
                        disabled: *polling.read(),
                        onclick: move |_| {
                            let srcs = store.db.read().borrow().list_feed_sources().unwrap_or_default();
                            if srcs.is_empty() {
                                store.show_toast("请先添加 RSS 或 Crossref ISSN 订阅源");
                                show_add_source.set(true);
                                return;
                            }
                            polling.set(true);
                            let db_rc = store.db.read().clone();
                            let mut st = store;
                            spawn(async move {
                                let client = reqwest::Client::builder()
                                    .timeout(Duration::from_secs(12))
                                    .user_agent("Folio-Scholar-Workstation/0.1 (mailto:scholar@folio.local)")
                                    .build()
                                    .unwrap_or_default();
                                let mut added_total = 0usize;
                                let mut err_count = 0usize;

                                for src in srcs.into_iter().filter(|s| s.is_active) {
                                    let target_url = if src.source_type == "crossref" {
                                        format!(
                                            "https://api.crossref.org/journals/{}/works?rows=15&sort=published&order=desc",
                                            src.issn.trim()
                                        )
                                    } else {
                                        src.feed_url.trim().to_string()
                                    };

                                    match client.get(&target_url).send().await {
                                        Ok(resp) if resp.status().is_success() => {
                                            if let Ok(text) = resp.text().await {
                                                let parsed = if src.source_type == "crossref" {
                                                    parse_crossref_works_json(&text)
                                                } else {
                                                    parse_rss_or_atom_xml(&text)
                                                };
                                                if let Ok(n) = db_rc.borrow().ingest_parsed_feed_entries(&src.id, &parsed) {
                                                    added_total += n;
                                                }
                                            }
                                        }
                                        Ok(resp) => {
                                            err_count += 1;
                                            let _ = db_rc
                                                .borrow()
                                                .record_feed_fetch_error(&src.id, &format!("HTTP {}", resp.status()));
                                        }
                                        Err(e) => {
                                            err_count += 1;
                                            let _ = db_rc
                                                .borrow()
                                                .record_feed_fetch_error(&src.id, &e.to_string());
                                        }
                                    }
                                }

                                polling.set(false);
                                st.bump();
                                if err_count > 0 {
                                    st.show_toast(format!(
                                        "轮询结束：新增 {added_total} 篇动态（{err_count} 个源网络受限，已记录状态）"
                                    ));
                                } else {
                                    st.show_toast(format!("全部订阅源刷新完成：新增 {added_total} 篇学术动态"));
                                }
                            });
                        },
                        if *polling.read() { "↻ 正在拉取最新目录..." } else { "↻ 立即轮询全部订阅源" }
                    }
                }
            }

            // 新增订阅源折叠卡
            if *show_add_source.read() {
                div { class: "ws-card", style: "padding: 14px 16px; margin-bottom: 14px;",
                    div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 10px;",
                        strong { style: "font-size: 14px;", "📡 配置期刊 RSS / Atom 或 Crossref ISSN 订阅源" }
                        button {
                            class: "ws-btn-ghost",
                            style: "font-size: 12px;",
                            onclick: move |_| {
                                let db_rc = store.db.read();
                                let db = db_rc.borrow();
                                let src = db
                                    .list_feed_sources()
                                    .ok()
                                    .and_then(|v| v.into_iter().next())
                                    .or_else(|| {
                                        db.create_feed_source(&NewFeedSourceInput {
                                            name: "International Organization (Crossref ISSN)".to_string(),
                                            source_type: "crossref".to_string(),
                                            feed_url: String::new(),
                                            issn: "0020-8183".to_string(),
                                            category: "SSCI 顶刊最新目录".to_string(),
                                            linked_journal_id: None,
                                            visibility: Visibility::Private,
                                        })
                                        .ok()
                                    });
                                if let Some(s) = src {
                                    let sample = vec![
                                        ParsedFeedEntry {
                                            guid: "10.1017/S002081832600012X".to_string(),
                                            title: "Digital Trade Governance and Supply Chain Resilience in Regional Agreements".to_string(),
                                            url: "https://doi.org/10.1017/S002081832600012X".to_string(),
                                            authors: "Helen V. Milner, Edward D. Mansfield".to_string(),
                                            summary: "考察区域数字贸易协定中的数据跨境流动条款如何重塑发展中经济体制造业韧性与制度型开放。".to_string(),
                                            published_at: Some(AppStore::today_ymd()),
                                            doi: "10.1017/S002081832600012X".to_string(),
                                        },
                                        ParsedFeedEntry {
                                            guid: "cfp-2026-digital-humanities".to_string(),
                                            title: "【专栏征稿】人工智能时代的人文社科研究方法论创新（截稿 2026-12-30）".to_string(),
                                            url: "https://example.org/cfp-2026".to_string(),
                                            authors: "编辑部征稿启事".to_string(),
                                            summary: "重点关注计算社会科学、历史文献数字化考据与全球南方治理比较研究。".to_string(),
                                            published_at: Some(AppStore::today_ymd()),
                                            doi: String::new(),
                                        },
                                    ];
                                    let _ = db.ingest_parsed_feed_entries(&s.id, &sample);
                                }
                                drop(db);
                                drop(db_rc);
                                show_add_source.set(false);
                                store.bump();
                                store.show_toast("已创建示例订阅源并载入 2 篇本地演示动态");
                            },
                            "⚡ 一键载入示例期刊订阅与离线动态"
                        }
                    }

                    div { style: "display: grid; grid-template-columns: 140px 1.2fr 1.4fr 150px auto; gap: 8px;",
                        select {
                            class: "ws-select",
                            value: "{src_type}",
                            onchange: move |e| src_type.set(e.value()),
                            option { value: "crossref", "Crossref ISSN" }
                            option { value: "rss", "RSS / Atom XML" }
                        }
                        input {
                            class: "ws-input",
                            placeholder: "订阅源名称（如 APSR / 世界经济与政治）*",
                            value: "{src_name}",
                            oninput: move |e| src_name.set(e.value())
                        }
                        if *src_type.read() == "crossref" {
                            input {
                                class: "ws-input",
                                style: "font-family: ui-monospace, monospace;",
                                placeholder: "期刊 ISSN（如 0003-0554）*",
                                value: "{src_issn}",
                                oninput: move |e| src_issn.set(e.value())
                            }
                        } else {
                            input {
                                class: "ws-input",
                                placeholder: "https://.../rss.xml *",
                                value: "{src_url}",
                                oninput: move |e| src_url.set(e.value())
                            }
                        }
                        select {
                            class: "ws-select",
                            value: "{src_cat}",
                            onchange: move |e| src_cat.set(e.value()),
                            option { value: "期刊最新目录", "期刊最新目录" }
                            option { value: "SSCI 顶刊追踪", "SSCI 顶刊追踪" }
                            option { value: "征稿启事 (CFP)", "征稿启事 (CFP)" }
                            option { value: "智库与政策动态", "智库与政策动态" }
                        }
                        button {
                            class: "ws-btn-primary",
                            onclick: move |_| {
                                let res = store.db.read().borrow().create_feed_source(&NewFeedSourceInput {
                                    name: src_name.read().clone(),
                                    source_type: src_type.read().clone(),
                                    feed_url: src_url.read().clone(),
                                    issn: src_issn.read().clone(),
                                    category: src_cat.read().clone(),
                                    linked_journal_id: None,
                                    visibility: Visibility::Private,
                                });
                                match res {
                                    Ok(_) => {
                                        src_name.set(String::new());
                                        src_url.set(String::new());
                                        src_issn.set(String::new());
                                        show_add_source.set(false);
                                        store.bump();
                                        store.show_toast("已添加订阅源，可点击右上角「立即轮询」抓取最新目录");
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            "添加订阅"
                        }
                    }
                }
            }

            // 已配置订阅源芯片栏
            if !sources.is_empty() {
                div { class: "ws-card", style: "padding: 10px 14px; margin-bottom: 14px; display: flex; gap: 8px; flex-wrap: wrap; align-items: center;",
                    span { style: "font-size: 12px; color: var(--text-muted); font-weight: 600;", "已订阅源：" }
                    for s in &sources {
                        {
                            let sid_del = s.id.clone();
                            let kind_tag = if s.source_type == "crossref" {
                                format!("ISSN {}", s.issn)
                            } else {
                                "RSS".to_string()
                            };
                            rsx! {
                                div {
                                    key: "fsrc-{s.id}",
                                    class: "ws-subtle",
                                    style: "padding: 4px 9px; display: inline-flex; align-items: center; gap: 6px; font-size: 12px;",
                                    strong { "{s.name}" }
                                    span { class: "pill pill-muted", "{kind_tag} · {s.item_count}篇" }
                                    if !s.last_error.is_empty() {
                                        span { class: "pill pill-warning", title: "{s.last_error}", "待重试" }
                                    }
                                    button {
                                        class: "ws-btn-ghost",
                                        style: "color: var(--danger); padding: 0 4px;",
                                        title: "删除订阅源",
                                        onclick: move |_| {
                                            if store.db.read().borrow().delete_feed_source(&sid_del).is_ok() {
                                                store.bump();
                                                store.show_toast("已移除该订阅源");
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

            // 筛选与关键词检索栏
            div { class: "ws-card", style: "padding: 10px 14px; margin-bottom: 14px; display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;",
                div { class: "seg-tabs",
                    button {
                        class: if cur_tab == "all" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| filter_tab.set("all".to_string()),
                        "全部动态"
                    }
                    button {
                        class: if cur_tab == "unread" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| filter_tab.set("unread".to_string()),
                        "未读 ({unread_total})"
                    }
                    button {
                        class: if cur_tab == "starred" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| filter_tab.set("starred".to_string()),
                        "★ 星标收藏"
                    }
                    button {
                        class: if cur_tab == "recommended" { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| filter_tab.set("recommended".to_string()),
                        "🔥 课题组荐读"
                    }
                }
                input {
                    class: "ws-input",
                    style: "width: 260px;",
                    placeholder: "检索论文标题、作者、摘要或期刊...",
                    value: "{query}",
                    oninput: move |e| query.set(e.value())
                }
            }

            // 动态条目流
            if items.is_empty() {
                div {
                    class: "ws-card",
                    style: "padding: 36px 20px; text-align: center; color: var(--text-muted);",
                    "当前视图暂无科研动态。点击右上角「+ 新增 RSS / Crossref 订阅源」（支持一键载入示例动态）开始追踪。"
                }
            } else {
                div { style: "display: flex; flex-direction: column; gap: 10px;",
                    for it in items {
                        {
                            let iid_star = it.id.clone();
                            let iid_read = it.id.clone();
                            let iid_note_btn = it.id.clone();
                            let iid_note_save = it.id.clone();
                            let iid_idea = it.id.clone();
                            let cur_star = it.is_starred;
                            let cur_read = it.is_read;
                            let cur_ann = it.annotation.clone();
                            let cur_rec = it.recommend_note.clone();
                            let url_open = it.url.clone();
                            let editing_this = active_note_id.read().as_deref() == Some(it.id.as_str());

                            rsx! {
                                div {
                                    key: "fitm-{it.id}",
                                    class: "ws-card",
                                    style: if cur_read {
                                        "padding: 14px 16px; opacity: 0.84;"
                                    } else {
                                        "padding: 14px 16px; border-left: 3px solid var(--brand);"
                                    },

                                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 6px;",
                                        div { style: "display: flex; gap: 6px; flex-wrap: wrap; align-items: center;",
                                            span { class: "pill pill-brand", "{it.source_name}" }
                                            span { class: "pill pill-muted", "{it.source_category}" }
                                            if !cur_read {
                                                span { class: "pill pill-internal", "未读" }
                                            }
                                            if it.is_recommended {
                                                span { class: "pill pill-warning", "🔥 {it.recommended_by_name} 荐读" }
                                            }
                                            if it.promoted_idea_id.is_some() {
                                                span { class: "pill pill-success", "✓ 已转选题灵感" }
                                            }
                                        }
                                        span { style: "font-size: 11.5px; color: var(--text-muted); font-family: ui-monospace, monospace;",
                                            "{it.published_at.clone().unwrap_or_else(|| it.created_at.chars().take(10).collect())}"
                                        }
                                    }

                                    h3 { style: "margin: 0 0 5px 0; font-size: 15px;", "{it.title}" }
                                    if !it.authors.is_empty() {
                                        div { style: "font-size: 12px; color: var(--text-secondary); margin-bottom: 5px;",
                                            "作者：{it.authors}"
                                            if !it.doi.is_empty() { " · DOI: {it.doi}" }
                                        }
                                    }
                                    if !it.summary.is_empty() {
                                        p { style: "margin: 0 0 8px 0; font-size: 12.5px; color: var(--text-secondary); line-height: 1.55;",
                                            "{it.summary}"
                                        }
                                    }

                                    if !it.annotation.is_empty() || !it.recommend_note.is_empty() {
                                        div { class: "ws-subtle", style: "padding: 7px 10px; margin-bottom: 8px; font-size: 12px;",
                                            if !it.annotation.is_empty() {
                                                div { "📌 个人批注：{it.annotation}" }
                                            }
                                            if !it.recommend_note.is_empty() {
                                                div { style: "color: var(--brand); margin-top: 2px;",
                                                    "🔥 荐读理由：{it.recommend_note}"
                                                }
                                            }
                                        }
                                    }

                                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; padding-top: 8px; border-top: 1px solid var(--border-subtle);",
                                        div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 4px 10px; font-size: 12px;",
                                                onclick: move |_| {
                                                    if store.db.read().borrow().set_feed_item_state(&iid_star, None, Some(!cur_star), None, None).is_ok() {
                                                        store.bump();
                                                    }
                                                },
                                                if cur_star { "★ 已星标" } else { "☆ 星标收藏" }
                                            }
                                            button {
                                                class: "ws-btn-ghost",
                                                style: "padding: 4px 9px; font-size: 12px;",
                                                onclick: move |_| {
                                                    if store.db.read().borrow().set_feed_item_state(&iid_read, Some(!cur_read), None, None, None).is_ok() {
                                                        store.bump();
                                                    }
                                                },
                                                if cur_read { "标为未读" } else { "✓ 标为已读" }
                                            }
                                            button {
                                                class: "ws-btn-ghost",
                                                style: "padding: 4px 9px; font-size: 12px;",
                                                onclick: move |_| {
                                                    if editing_this {
                                                        active_note_id.set(None);
                                                    } else {
                                                        note_draft.set(cur_ann.clone());
                                                        rec_draft.set(cur_rec.clone());
                                                        active_note_id.set(Some(iid_note_btn.clone()));
                                                    }
                                                },
                                                "📝 批注 / 课题组荐读"
                                            }
                                            if !url_open.is_empty() {
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "padding: 4px 9px; font-size: 12px;",
                                                    onclick: move |_| {
                                                        let _ = open::that_detached(&url_open);
                                                    },
                                                    "原文链接 ↗"
                                                }
                                            }
                                        }

                                        if it.promoted_idea_id.is_some() {
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 4px 11px; font-size: 12px;",
                                                onclick: move |_| store.navigate(NavRoute::Ideas),
                                                "前往选题灵感库 →"
                                            }
                                        } else {
                                            button {
                                                class: "ws-btn-primary",
                                                style: "padding: 4px 12px; font-size: 12px;",
                                                onclick: move |_| {
                                                    let res = store.db.read().borrow_mut().promote_feed_item_to_idea(&iid_idea, Visibility::Private);
                                                    match res {
                                                        Ok(idea) => {
                                                            store.bump();
                                                            store.show_toast(format!("已转化为选题灵感：{}", idea.title));
                                                        }
                                                        Err(e) => store.show_toast(e.to_string()),
                                                    }
                                                },
                                                "💡 一键转为选题灵感"
                                            }
                                        }
                                    }

                                    if editing_this {
                                        div { class: "ws-subtle", style: "padding: 10px; margin-top: 8px; display: grid; grid-template-columns: 1fr 1fr auto; gap: 6px;",
                                            input {
                                                class: "ws-input",
                                                placeholder: "个人阅读批注（留存本机）...",
                                                value: "{note_draft}",
                                                oninput: move |e| note_draft.set(e.value())
                                            }
                                            input {
                                                class: "ws-input",
                                                placeholder: "课题组荐读理由（填写即标记为荐读）...",
                                                value: "{rec_draft}",
                                                oninput: move |e| rec_draft.set(e.value())
                                            }
                                            button {
                                                class: "ws-btn-primary",
                                                style: "padding: 4px 12px; font-size: 12px;",
                                                onclick: move |_| {
                                                    let rec = rec_draft.read().trim().to_string();
                                                    let rec_opt = if rec.is_empty() { None } else { Some(rec.as_str()) };
                                                    if store
                                                        .db
                                                        .read()
                                                        .borrow()
                                                        .set_feed_item_state(
                                                            &iid_note_save,
                                                            Some(true),
                                                            None,
                                                            Some(&note_draft.read()),
                                                            rec_opt,
                                                        )
                                                        .is_ok()
                                                    {
                                                        active_note_id.set(None);
                                                        store.bump();
                                                        store.show_toast("已保存动态批注与荐读状态");
                                                    }
                                                },
                                                "保存"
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

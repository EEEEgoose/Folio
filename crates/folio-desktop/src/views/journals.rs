use std::time::Instant;

use dioxus::prelude::*;
use folio_core::{
    compute_tier_counts, filter_journals, CustomJournalInput, Journal, JournalCatalogVersion,
    JournalFilter, JournalLabIntelligence, EN_DIRECTORY_INDEXES, ZH_DIRECTORY_INDEXES,
};

use crate::state::AppStore;

#[component]
pub fn JournalsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let mut filter = use_signal(JournalFilter::default);
    let mut drawer_journal_id = use_signal(|| Option::<String>::None);
    let mut show_add_modal = use_signal(|| false);

    // 若从 Cmd+K 跳转携带了查询词，则自动填入检索框
    let pending_jump = store.journal_jump_query.read().clone();
    if let Some(jump_q) = pending_jump {
        store.journal_jump_query.set(None);
        let mut f = filter.write();
        *f = JournalFilter {
            query: jump_q,
            ..Default::default()
        };
    }

    let (catalog, journals): (JournalCatalogVersion, Vec<Journal>) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let catalog = db.catalog_version().expect("load catalog");
        let journals = db.list_journals().expect("load journals");
        (catalog, journals)
    };

    let rep_count = journals.iter().filter(|j| j.id.starts_with("rep2025-")).count();
    let zh_count = journals.iter().filter(|j| j.language == "zh").count();
    let en_count = journals.iter().filter(|j| j.language == "en").count();

    let cur_filter = filter.read().clone();
    let t0 = Instant::now();
    let tier_counts = compute_tier_counts(&journals, &cur_filter);
    let matched_refs = filter_journals(&journals, &cur_filter);
    let matched_total = matched_refs.len();
    let displayed_journals: Vec<Journal> = matched_refs.into_iter().take(150).cloned().collect();
    let filter_us = t0.elapsed().as_micros();

    let visible_categories = catalog
        .categories
        .iter()
        .filter(|c| {
            cur_filter.discipline_group_id == "all" || c.group == cur_filter.discipline_group_id
        })
        .cloned()
        .collect::<Vec<_>>();

    let active_drawer_journal = drawer_journal_id
        .read()
        .as_ref()
        .and_then(|jid| journals.iter().find(|j| &j.id == jid).cloned());

    let rep_only_active = cur_filter.selected_indexes.len() == 1
        && cur_filter.selected_indexes[0] == "校定目录";

    rsx! {
        div {
            // 头部栏
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "期刊目录（中 / 外文）" }
                        button {
                            class: if rep_only_active { "filter-chip active" } else { "pill pill-brand" },
                            style: "cursor: pointer;",
                            title: "点击一键筛选高校 2025 版 678 种代表作期刊",
                            onclick: move |_| {
                                let mut f = filter.write();
                                if f.selected_indexes.len() == 1 && f.selected_indexes[0] == "校定目录" {
                                    f.selected_indexes.clear();
                                } else {
                                    f.language = "zh".to_string();
                                    f.selected_indexes = vec!["校定目录".to_string()];
                                }
                            },
                            "校定 2025 目录 {rep_count} 种"
                        }
                        span { class: "pill pill-muted",
                            "全库共 {journals.len()} 种（中文 {zh_count} · 外文 {en_count}）"
                        }
                    }
                    p { class: "page-subtitle",
                        "{catalog.name} · 支持离线毫秒级多维筛选、ISSN 检索与课题组选刊投稿情报持久化"
                    }
                }
                div { style: "display: flex; gap: 8px;",
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| show_add_modal.set(true),
                        "+ 新增 / 合并刊物"
                    }
                }
            }

            // 四行多维毫秒级筛选面板
            div { class: "ws-card jr-filter-panel",
                // 第 1 行：语种分段切换 + 收藏/情报快捷过滤
                div { class: "jr-filter-row", style: "justify-content: space-between;",
                    div { style: "display: flex; align-items: center; gap: 8px; flex-wrap: wrap;",
                        span { class: "jr-row-label", "期刊语种" }
                        div { class: "seg-tabs",
                            button {
                                class: if cur_filter.language == "all" { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| filter.write().language = "all".to_string(),
                                "全部 ({journals.len()})"
                            }
                            button {
                                class: if cur_filter.language == "zh" { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| {
                                    let mut f = filter.write();
                                    f.language = "zh".to_string();
                                    f.jcr_quartile = "all".to_string();
                                    f.cas_partition = "all".to_string();
                                },
                                "中文期刊 ({zh_count})"
                            }
                            button {
                                class: if cur_filter.language == "en" { "seg-tab active" } else { "seg-tab" },
                                onclick: move |_| {
                                    let mut f = filter.write();
                                    f.language = "en".to_string();
                                    f.tier = "all".to_string();
                                },
                                "外文期刊 ({en_count})"
                            }
                        }
                    }
                    div { style: "display: flex; gap: 6px; flex-wrap: wrap;",
                        button {
                            class: if cur_filter.favorites_only { "filter-chip active" } else { "filter-chip" },
                            onclick: move |_| {
                                let next = !filter.read().favorites_only;
                                filter.write().favorites_only = next;
                            },
                            "★ 仅看收藏"
                        }
                        button {
                            class: if cur_filter.has_intel_only { "filter-chip active" } else { "filter-chip" },
                            onclick: move |_| {
                                let next = !filter.read().has_intel_only;
                                filter.write().has_intel_only = next;
                            },
                            "✓ 已有投稿情报"
                        }
                    }
                }

                // 第 2 行：目录与索引多选并集（OR Union）
                div { class: "jr-filter-row",
                    span { class: "jr-row-label", "目录与索引" }
                    button {
                        class: if cur_filter.selected_indexes.is_empty() { "filter-chip active" } else { "filter-chip" },
                        onclick: move |_| filter.write().selected_indexes.clear(),
                        "全部"
                    }
                    if cur_filter.language != "en" {
                        for (idx_id, idx_label) in ZH_DIRECTORY_INDEXES {
                            {
                                let id_s = (*idx_id).to_string();
                                let is_sel = cur_filter.selected_indexes.contains(&id_s);
                                rsx! {
                                    button {
                                        key: "idx-{idx_id}",
                                        class: if is_sel { "filter-chip active" } else { "filter-chip" },
                                        onclick: move |_| {
                                            let mut f = filter.write();
                                            if let Some(pos) = f.selected_indexes.iter().position(|x| x == &id_s) {
                                                f.selected_indexes.remove(pos);
                                            } else {
                                                f.selected_indexes.push(id_s.clone());
                                            }
                                        },
                                        "{idx_label}"
                                    }
                                }
                            }
                        }
                    }
                    if cur_filter.language != "zh" {
                        for (idx_id, idx_label) in EN_DIRECTORY_INDEXES {
                            {
                                let id_s = (*idx_id).to_string();
                                let is_sel = cur_filter.selected_indexes.contains(&id_s);
                                rsx! {
                                    button {
                                        key: "idx-{idx_id}",
                                        class: if is_sel { "filter-chip active-purple" } else { "filter-chip" },
                                        onclick: move |_| {
                                            let mut f = filter.write();
                                            if let Some(pos) = f.selected_indexes.iter().position(|x| x == &id_s) {
                                                f.selected_indexes.remove(pos);
                                            } else {
                                                f.selected_indexes.push(id_s.clone());
                                            }
                                        },
                                        "{idx_label}"
                                    }
                                }
                            }
                        }
                    }
                    if cur_filter.selected_indexes.len() > 1 {
                        span { style: "font-size: 11.5px; color: var(--text-muted);",
                            "（并集展示所选 {cur_filter.selected_indexes.len()} 项目录）"
                        }
                    }
                }

                // 第 3 行：校定级别（带实时统计数）与外文 JCR/中科院分区
                div { class: "jr-filter-row",
                    if cur_filter.language != "en" {
                        span { class: "jr-row-label", "校定级别" }
                        button {
                            class: if cur_filter.tier == "all" { "filter-chip active" } else { "filter-chip" },
                            onclick: move |_| filter.write().tier = "all".to_string(),
                            "全部级别"
                        }
                        for (lv, cnt) in &tier_counts {
                            {
                                let lv_s = lv.clone();
                                let is_active = cur_filter.tier == lv_s;
                                rsx! {
                                    button {
                                        key: "tier-{lv}",
                                        class: if is_active { "filter-chip active" } else { "filter-chip" },
                                        onclick: move |_| {
                                            let mut f = filter.write();
                                            if f.tier == lv_s {
                                                f.tier = "all".to_string();
                                            } else {
                                                f.tier = lv_s.clone();
                                            }
                                        },
                                        "{lv} ({cnt})"
                                    }
                                }
                            }
                        }
                    }
                    if cur_filter.language != "zh" {
                        span { class: "jr-row-label", style: "margin-left: 6px;", "外文分区" }
                        select {
                            class: "ws-select",
                            style: "padding: 4px 10px; font-size: 12px;",
                            value: "{cur_filter.jcr_quartile}",
                            onchange: move |e| filter.write().jcr_quartile = e.value(),
                            option { value: "all", "全部 JCR 分区" }
                            option { value: "Q1", "JCR Q1" }
                            option { value: "Q2", "JCR Q2" }
                            option { value: "Q3", "JCR Q3" }
                            option { value: "Q4", "JCR Q4" }
                        }
                        select {
                            class: "ws-select",
                            style: "padding: 4px 10px; font-size: 12px;",
                            value: "{cur_filter.cas_partition}",
                            onchange: move |e| filter.write().cas_partition = e.value(),
                            option { value: "all", "全部中科院分区" }
                            option { value: "1区", "中科院 1区" }
                            option { value: "2区", "中科院 2区" }
                            option { value: "3区", "中科院 3区" }
                            option { value: "4区", "中科院 4区" }
                        }
                    }
                }

                // 第 4 行：关键词 / 5 大学科群 / 21 个一级学科 / 重置
                div { class: "jr-search-grid",
                    input {
                        class: "ws-input",
                        placeholder: "输入刊名、中文译名、ISSN（如 0003-0554）、出版商、细分方向或序号...",
                        value: "{cur_filter.query}",
                        oninput: move |e| filter.write().query = e.value()
                    }
                    select {
                        class: "ws-select",
                        value: "{cur_filter.discipline_group_id}",
                        onchange: move |e| {
                            let mut f = filter.write();
                            f.discipline_group_id = e.value();
                            f.category_id = "all".to_string();
                        },
                        option { value: "all", "全部 5 大学科群" }
                        for g in &catalog.groups {
                            option { key: "{g.id}", value: "{g.id}", "{g.name}" }
                        }
                    }
                    select {
                        class: "ws-select",
                        value: "{cur_filter.category_id}",
                        onchange: move |e| filter.write().category_id = e.value(),
                        option { value: "all", "全部 21 个一级学科" }
                        for c in &visible_categories {
                            option { key: "{c.id}", value: "{c.id}", "{c.name}" }
                        }
                    }
                    button {
                        class: "ws-btn-secondary",
                        disabled: cur_filter.is_default(),
                        onclick: move |_| filter.set(JournalFilter::default()),
                        "重置"
                    }
                }
            }

            // 结果数据表
            div { class: "ws-card jr-table-card",
                div { class: "jr-table-status",
                    span {
                        "当前匹配 "
                        strong { style: "color: var(--text-primary);", "{matched_total}" }
                        " / {journals.len()} 种期刊（点击「情报」维护选刊投稿经验与审稿周期）"
                    }
                    span { class: "pill pill-success",
                        "本地筛选耗时 {filter_us} µs"
                    }
                }

                div { class: "jr-table-scroll",
                    table { class: "jr-table",
                        thead {
                            tr {
                                th { style: "width: 36px;", "" }
                                th { "期刊名称 / ISSN" }
                                th { "级别 / 分区" }
                                th { "目录与索引类别" }
                                th { "一级学科 / 细分方向" }
                                th { "投稿情报" }
                                th { style: "text-align: right;", "操作" }
                            }
                        }
                        tbody {
                            if displayed_journals.is_empty() {
                                tr {
                                    td {
                                        colspan: "7",
                                        style: "padding: 36px 16px; text-align: center; color: var(--text-muted);",
                                        "未找到符合当前多维筛选条件的期刊，请点击「重置」放宽条件。"
                                    }
                                }
                            } else {
                                for j in displayed_journals {
                                    {
                                        let jid_fav = j.id.clone();
                                        let jid_drawer = j.id.clone();
                                        let jid_row = j.id.clone();
                                        let ext_url = j.external_target_url();
                                        let tier_cls = format!("tier-badge tier-{}", j.tier);
                                        let has_intel = j.lab_intelligence.has_any_content();

                                        rsx! {
                                            tr { key: "{j.id}",
                                                td { style: "padding-right: 0;",
                                                    button {
                                                        class: "ws-btn-ghost",
                                                        style: if j.is_favorite { "color: var(--brand); font-size: 15px;" } else { "color: var(--text-muted); font-size: 15px;" },
                                                        title: "收藏常用期刊",
                                                        onclick: move |_| {
                                                            if store.db.read().borrow().toggle_journal_favorite(&jid_fav).is_ok() {
                                                                store.bump();
                                                            }
                                                        },
                                                        if j.is_favorite { "★" } else { "☆" }
                                                    }
                                                }
                                                td {
                                                    style: "cursor: pointer;",
                                                    onclick: move |_| drawer_journal_id.set(Some(jid_row.clone())),
                                                    div { style: "display: flex; align-items: center; gap: 6px; flex-wrap: wrap;",
                                                        if j.language == "en" {
                                                            span { class: "pill pill-purple", "外文" }
                                                        }
                                                        span { style: "font-weight: 600; color: var(--text-primary);", "{j.name}" }
                                                        for fl in &j.flags {
                                                            span { class: "pill pill-muted", "{fl}" }
                                                        }
                                                    }
                                                    if !j.name_zh.is_empty() || !j.issn.is_empty() || !j.publisher.is_empty() {
                                                        div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 2px;",
                                                            if !j.name_zh.is_empty() {
                                                                "{j.name_zh} · "
                                                            }
                                                            if !j.issn.is_empty() {
                                                                "ISSN {j.issn} "
                                                            }
                                                            if !j.publisher.is_empty() {
                                                                "· {j.publisher}"
                                                            }
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-wrap: wrap; gap: 5px;",
                                                        if j.language != "en" || j.tier != "核心收录" || (j.jcr_quartile.is_empty() && j.cas_partition.is_empty()) {
                                                            span { class: "{tier_cls}", "{j.tier}" }
                                                        }
                                                        if !j.jcr_quartile.is_empty() {
                                                            span { class: "pill pill-warning", "JCR {j.jcr_quartile}" }
                                                        }
                                                        if !j.cas_partition.is_empty() {
                                                            span { class: "pill pill-internal", "中科院{j.cas_partition}" }
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-wrap: wrap; gap: 4px;",
                                                        for idx in &j.external_indexes {
                                                            {
                                                                let p_cls = match idx.as_str() {
                                                                    "校定目录" => "pill pill-brand",
                                                                    "CSSCI来源" => "pill pill-internal",
                                                                    "北大核心" => "pill pill-success",
                                                                    "SSCI" | "SCIE" => "pill pill-purple",
                                                                    "A&HCI" => "pill pill-warning",
                                                                    _ => "pill pill-muted",
                                                                };
                                                                rsx! {
                                                                    span { class: "{p_cls}", "{idx}" }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                td {
                                                    div { style: "font-weight: 500;", "{j.category_name}" }
                                                    if !j.sub_discipline.is_empty() {
                                                        div { style: "font-size: 11.5px; color: var(--text-muted);", "{j.sub_discipline}" }
                                                    }
                                                }
                                                td {
                                                    div { style: "display: flex; flex-direction: column; gap: 3px; font-size: 12px;",
                                                        if let Some(days) = j.lab_intelligence.avg_peer_review_days {
                                                            span { style: "color: var(--info);", "⏱ 外审约 {days} 天" }
                                                        }
                                                        if has_intel {
                                                            span { class: "pill pill-success", style: "width: fit-content;", "✓ 有情报" }
                                                        } else {
                                                            span { style: "color: var(--text-muted);", "待补充" }
                                                        }
                                                    }
                                                }
                                                td { style: "text-align: right; white-space: nowrap;",
                                                    button {
                                                        class: "ws-btn-secondary",
                                                        style: "padding: 4px 10px; font-size: 12px; margin-right: 6px;",
                                                        onclick: move |_| drawer_journal_id.set(Some(jid_drawer.clone())),
                                                        "情报"
                                                    }
                                                    if let Some(url) = ext_url {
                                                        button {
                                                            class: "ws-btn-ghost",
                                                            title: "{url}",
                                                            onclick: move |_| {
                                                                let _ = open::that_detached(&url);
                                                            },
                                                            if j.language == "en" { "官网 ↗" } else { "知网 ↗" }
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

                if matched_total > 150 {
                    div {
                        style: "padding: 10px 16px; text-align: center; font-size: 12px; color: var(--text-muted); background: var(--bg-subtle);",
                        "为保障桌面端极速滚动，当前展示前 150 条（共匹配 {matched_total} 条），可通过上方学科或关键词进一步聚焦。"
                    }
                }
            }

            // 右侧滑出：课题组选刊与投稿情报抽屉
            if let Some(j) = active_drawer_journal {
                JournalIntelDrawer {
                    key: "{j.id}",
                    journal: j,
                    on_close: move |_| drawer_journal_id.set(None),
                }
            }

            // 新增 / 合并刊物弹窗
            if *show_add_modal.read() {
                AddCustomJournalModal {
                    catalog: catalog.clone(),
                    on_close: move |_| show_add_modal.set(false),
                }
            }
        }
    }
}

#[component]
fn JournalIntelDrawer(journal: Journal, on_close: EventHandler<()>) -> Element {
    let mut store = use_context::<AppStore>();
    let jid = journal.id.clone();

    let mut website = use_signal(|| {
        if !journal.lab_intelligence.official_website.is_empty() {
            journal.lab_intelligence.official_website.clone()
        } else {
            journal.official_url.clone()
        }
    });
    let mut email = use_signal(|| journal.lab_intelligence.submission_email.clone());
    let mut anti_scam = use_signal(|| journal.lab_intelligence.anti_scam_note.clone());
    let mut init_days = use_signal(|| {
        journal
            .lab_intelligence
            .avg_initial_review_days
            .map(|d| d.to_string())
            .unwrap_or_default()
    });
    let mut peer_days = use_signal(|| {
        journal
            .lab_intelligence
            .avg_peer_review_days
            .map(|d| d.to_string())
            .unwrap_or_default()
    });
    let mut word_pref = use_signal(|| journal.lab_intelligence.word_count_preference.clone());
    let mut citation = use_signal(|| journal.lab_intelligence.citation_style.clone());
    let mut fee_note = use_signal(|| journal.lab_intelligence.page_fee_note.clone());
    let mut new_tip = use_signal(String::new);
    let existing_tips = journal.lab_intelligence.tips.clone();

    let tier_cls = format!("tier-badge tier-{}", journal.tier);

    rsx! {
        div {
            class: "drawer-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "drawer-panel",
                onclick: move |e| e.stop_propagation(),

                div { class: "drawer-header",
                    div {
                        div { style: "display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 8px;",
                            span { class: "{tier_cls}", "{journal.tier}" }
                            if !journal.jcr_quartile.is_empty() {
                                span { class: "pill pill-warning", "JCR {journal.jcr_quartile}" }
                            }
                            if !journal.cas_partition.is_empty() {
                                span { class: "pill pill-internal", "中科院{journal.cas_partition}" }
                            }
                            for idx in &journal.external_indexes {
                                span { class: "pill pill-muted", "{idx}" }
                            }
                        }
                        h3 { style: "margin: 0; font-size: 17px;",
                            if journal.language == "zh" { "《{journal.name}》" } else { "{journal.name}" }
                        }
                        if !journal.name_zh.is_empty() {
                            div { style: "font-size: 12.5px; color: var(--text-secondary); margin-top: 2px;",
                                "中文译名：{journal.name_zh}"
                            }
                        }
                        div { style: "font-size: 12px; color: var(--text-muted); margin-top: 4px;",
                            "{journal.category_name}"
                            if !journal.sub_discipline.is_empty() { " · {journal.sub_discipline}" }
                            if !journal.issn.is_empty() { " · ISSN {journal.issn}" }
                        }
                    }
                    button {
                        class: "icon-btn",
                        onclick: move |_| on_close.call(()),
                        "×"
                    }
                }

                div { class: "drawer-body",
                    div { class: "form-field",
                        label { class: "form-label", "官方投稿网址 / 采编系统" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "https://...",
                            value: "{website}",
                            oninput: move |e| website.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "官方投稿邮箱" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "editorial@...",
                            value: "{email}",
                            oninput: move |e| email.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "防假冒预警 / 投稿避坑须知" }
                        textarea {
                            class: "ws-textarea",
                            style: "width: 100%;",
                            rows: "2",
                            placeholder: "如：仅认准杂志社唯一官网，不收审稿费...",
                            value: "{anti_scam}",
                            oninput: move |e| anti_scam.set(e.value())
                        }
                    }
                    div { class: "form-grid-2",
                        div { class: "form-field",
                            label { class: "form-label", "实测初审天数" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                r#type: "number",
                                placeholder: "如 15",
                                value: "{init_days}",
                                oninput: move |e| init_days.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "实测外审周期（天）" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                r#type: "number",
                                placeholder: "如 60",
                                value: "{peer_days}",
                                oninput: move |e| peer_days.set(e.value())
                            }
                        }
                    }
                    div { class: "form-grid-2",
                        div { class: "form-field",
                            label { class: "form-label", "篇幅字数偏好" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                placeholder: "如 15,000–22,000 字",
                                value: "{word_pref}",
                                oninput: move |e| word_pref.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "引注体例规范" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                placeholder: "如 页下注 / APA 第7版",
                                value: "{citation}",
                                oninput: move |e| citation.set(e.value())
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "版面费 / OA APC / 稿酬说明" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 无版面费，优稿优酬",
                            value: "{fee_note}",
                            oninput: move |e| fee_note.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "追加一条投稿经验贴士（保存后自动附带署名与日期）" }
                        textarea {
                            class: "ws-textarea",
                            style: "width: 100%;",
                            rows: "2",
                            placeholder: "记录外审专家关注焦点、栏目偏好或修回体验...",
                            value: "{new_tip}",
                            oninput: move |e| new_tip.set(e.value())
                        }
                    }

                    if !existing_tips.is_empty() {
                        div { style: "margin-top: 16px; padding-top: 12px; border-top: 1px solid var(--border-light);",
                            div { style: "font-size: 12.5px; font-weight: 600; margin-bottom: 8px;",
                                "历史选刊经验贴士（{existing_tips.len()}）"
                            }
                            div { style: "display: flex; flex-direction: column; gap: 8px;",
                                for (idx, tip) in existing_tips.iter().enumerate() {
                                    div {
                                        key: "tip-{idx}",
                                        class: "ws-subtle",
                                        style: "padding: 9px 11px;",
                                        div { style: "display: flex; justify-content: space-between; font-size: 11.5px; color: var(--text-muted); margin-bottom: 3px;",
                                            strong { style: "color: var(--text-secondary);", "{tip.author_name}" }
                                            span { "{tip.date}" }
                                        }
                                        div { style: "font-size: 12.5px;", "{tip.content}" }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "drawer-footer",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| on_close.call(()),
                        "取消"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let intel = JournalLabIntelligence {
                                official_website: website.read().trim().to_string(),
                                submission_email: email.read().trim().to_string(),
                                anti_scam_note: anti_scam.read().trim().to_string(),
                                word_count_preference: word_pref.read().trim().to_string(),
                                citation_style: citation.read().trim().to_string(),
                                avg_initial_review_days: init_days.read().trim().parse::<i32>().ok(),
                                avg_peer_review_days: peer_days.read().trim().parse::<i32>().ok(),
                                page_fee_note: fee_note.read().trim().to_string(),
                                tips: existing_tips.clone(),
                                ..Default::default()
                            };
                            let tip_val = new_tip.read().clone();
                            let td = AppStore::today_ymd();
                            let res = store.db.read().borrow_mut().update_journal_intelligence(
                                &jid,
                                intel,
                                Some(&tip_val),
                                &td,
                                None,
                            );
                            match res {
                                Ok(_) => {
                                    store.bump();
                                    store.show_toast("期刊选刊情报已保存至本地 SQLite");
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存选刊情报"
                    }
                }
            }
        }
    }
}

#[component]
fn AddCustomJournalModal(
    catalog: JournalCatalogVersion,
    on_close: EventHandler<()>,
) -> Element {
    let mut store = use_context::<AppStore>();
    let mut name = use_signal(String::new);
    let mut name_zh = use_signal(String::new);
    let mut lang = use_signal(|| "en".to_string());
    let mut issn = use_signal(String::new);
    let mut publisher = use_signal(String::new);
    let mut jcr = use_signal(|| "Q1".to_string());
    let mut cas = use_signal(String::new);
    let mut idx_choice = use_signal(|| "SSCI".to_string());
    let mut cat_id = use_signal(|| "comp".to_string());
    let mut sub_disc = use_signal(String::new);
    let mut url = use_signal(String::new);

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "modal-card",
                style: "padding: 18px 20px;",
                onclick: move |e| e.stop_propagation(),
                h3 { style: "margin: 0 0 6px 0; font-size: 16px;", "新增或按 ISSN 合并自定义刊物" }
                p { style: "margin: 0 0 14px 0; font-size: 12px; color: var(--text-muted);",
                    "若 ISSN 或刊名与本地库中刊物匹配，将自动去重并合并索引元数据。"
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "期刊名称 *" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 Journal of Asian Studies",
                            value: "{name}",
                            oninput: move |e| name.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "语种" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{lang}",
                            onchange: move |e| {
                                let v = e.value();
                                idx_choice.set(if v == "en" { "SSCI".to_string() } else { "CSSCI来源".to_string() });
                                lang.set(v);
                            },
                            option { value: "en", "外文期刊 (en)" }
                            option { value: "zh", "中文期刊 (zh)" }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "ISSN（自动标准化为 XXXX-XXXX）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 0021-9118",
                            value: "{issn}",
                            oninput: move |e| issn.set(e.value())
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "中文译名 / 出版商" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "如 亚洲研究杂志",
                            value: "{name_zh}",
                            oninput: move |e| name_zh.set(e.value())
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "所属一级学科" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{cat_id}",
                            onchange: move |e| cat_id.set(e.value()),
                            for c in &catalog.categories {
                                option { key: "{c.id}", value: "{c.id}", "{c.name}" }
                            }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "核心索引" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{idx_choice}",
                            onchange: move |e| idx_choice.set(e.value()),
                            option { value: "SSCI", "SSCI" }
                            option { value: "A&HCI", "A&HCI" }
                            option { value: "Scopus", "Scopus" }
                            option { value: "CSSCI来源", "CSSCI来源" }
                            option { value: "CSSCI扩展", "CSSCI扩展" }
                            option { value: "北大核心", "北大核心" }
                        }
                    }
                }
                div { class: "form-grid-2",
                    div { class: "form-field",
                        label { class: "form-label", "JCR 分区（外文选填）" }
                        select {
                            class: "ws-select",
                            style: "width: 100%;",
                            value: "{jcr}",
                            onchange: move |e| jcr.set(e.value()),
                            option { value: "", "无" }
                            option { value: "Q1", "Q1" }
                            option { value: "Q2", "Q2" }
                            option { value: "Q3", "Q3" }
                            option { value: "Q4", "Q4" }
                        }
                    }
                    div { class: "form-field",
                        label { class: "form-label", "官方网址（选填）" }
                        input {
                            class: "ws-input",
                            style: "width: 100%;",
                            placeholder: "https://...",
                            value: "{url}",
                            oninput: move |e| url.set(e.value())
                        }
                    }
                }
                div { style: "display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px;",
                    button {
                        class: "ws-btn-secondary",
                        onclick: move |_| on_close.call(()),
                        "取消"
                    }
                    button {
                        class: "ws-btn-primary",
                        onclick: move |_| {
                            let sel_cat = catalog
                                .categories
                                .iter()
                                .find(|c| c.id == *cat_id.read())
                                .cloned()
                                .unwrap_or_else(|| catalog.categories[0].clone());
                            let sel_grp = catalog
                                .groups
                                .iter()
                                .find(|g| g.id == sel_cat.group)
                                .cloned()
                                .unwrap_or_else(|| catalog.groups[0].clone());

                            let input = CustomJournalInput {
                                name: name.read().clone(),
                                name_zh: name_zh.read().clone(),
                                language: lang.read().clone(),
                                issn: issn.read().clone(),
                                publisher: publisher.read().clone(),
                                tier: "核心收录".to_string(),
                                jcr_quartile: if *lang.read() == "en" { jcr.read().clone() } else { String::new() },
                                cas_partition: cas.read().clone(),
                                discipline_group_id: sel_grp.id,
                                discipline_group_name: sel_grp.name,
                                category_id: sel_cat.id,
                                category_name: sel_cat.name,
                                category_short: sel_cat.short,
                                sub_discipline: sub_disc.read().clone(),
                                official_url: url.read().clone(),
                                external_indexes: vec![idx_choice.read().clone()],
                            };
                            let res = store.db.read().borrow().upsert_custom_journal(&input);
                            match res {
                                Ok(saved) => {
                                    publisher.set(String::new());
                                    cas.set(String::new());
                                    sub_disc.set(String::new());
                                    store.bump();
                                    store.show_toast(format!("已入库/合并期刊：{}", saved.name));
                                    on_close.call(());
                                }
                                Err(e) => store.show_toast(e.to_string()),
                            }
                        },
                        "保存入库"
                    }
                }
            }
        }
    }
}

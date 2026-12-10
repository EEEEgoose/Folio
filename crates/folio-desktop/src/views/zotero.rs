use dioxus::prelude::*;
use folio_core::{NewZoteroLinkInput, ZoteroConfig};

use crate::state::AppStore;

/// 可复用的 Zotero 文献集合/条目关联面板（挂载于课题、写作、会议与课程详情抽屉内）
#[component]
pub fn ZoteroLinksPanel(entity_type: String, entity_id: String) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let (links, zcfg) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_zotero_links(Some(&entity_type), Some(&entity_id))
                .unwrap_or_default(),
            db.zotero_config().unwrap_or_default(),
        )
    };

    let mut show_add = use_signal(|| false);
    let mut link_kind = use_signal(|| "item".to_string());
    let mut lib_type = use_signal(|| {
        if zcfg.default_library_type == "group" {
            "group".to_string()
        } else {
            "user".to_string()
        }
    });
    let mut zotero_key = use_signal(String::new);
    let mut title = use_signal(String::new);
    let mut authors = use_signal(String::new);
    let mut year = use_signal(String::new);
    let mut pub_title = use_signal(String::new);
    let mut doi = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut fetching_api = use_signal(|| false);

    let et_save = entity_type.clone();
    let eid_save = entity_id.clone();

    rsx! {
        div { style: "margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--border-subtle);",
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                div { style: "display: flex; align-items: center; gap: 6px;",
                    span { style: "font-size: 13px; font-weight: 600;", "📖 Zotero 关联文献 ({links.len()})" }
                    span { class: "pill pill-muted", "zotero:// 原生唤起" }
                }
                button {
                    class: "ws-btn-ghost",
                    style: "font-size: 12px;",
                    onclick: move |_| {
                        let cur = *show_add.read();
                        show_add.set(!cur);
                    },
                    if *show_add.read() { "收起" } else { "+ 绑定 Zotero 条目/集合" }
                }
            }

            if *show_add.read() {
                div { class: "ws-subtle", style: "padding: 11px; margin-bottom: 10px;",
                    div { style: "display: grid; grid-template-columns: 110px 120px 1fr auto; gap: 6px; margin-bottom: 7px;",
                        select {
                            class: "ws-select",
                            value: "{link_kind}",
                            onchange: move |e| link_kind.set(e.value()),
                            option { value: "item", "文献条目" }
                            option { value: "collection", "文献集合" }
                        }
                        select {
                            class: "ws-select",
                            value: "{lib_type}",
                            onchange: move |e| lib_type.set(e.value()),
                            option { value: "user", "个人文献库" }
                            option { value: "group", "群组共享库" }
                        }
                        input {
                            class: "ws-input",
                            style: "font-family: ui-monospace, monospace;",
                            placeholder: "Zotero Key (如 8位码 ABCD1234) *",
                            value: "{zotero_key}",
                            oninput: move |e| zotero_key.set(e.value())
                        }
                        button {
                            class: "ws-btn-secondary",
                            style: "padding: 4px 9px; font-size: 11.5px;",
                            disabled: *fetching_api.read(),
                            onclick: move |_| {
                                let key = zotero_key.read().trim().to_string();
                                if key.is_empty() {
                                    store.show_toast("请先输入 8 位 Zotero Key");
                                    return;
                                }
                                let cfg = store.db.read().borrow().zotero_config().unwrap_or_default();
                                let ltype = lib_type.read().clone();
                                let kind = link_kind.read().clone();
                                let lib_id = if ltype == "group" {
                                    cfg.group_library_id.trim().to_string()
                                } else {
                                    cfg.user_library_id.trim().to_string()
                                };
                                if lib_id.is_empty() {
                                    store.show_toast("请先在「个人设置与 MCP」中填写 Zotero User/Group Library ID，或直接手动录入下方题名");
                                    return;
                                }
                                let api_key = cfg.api_key_readonly.trim().to_string();
                                fetching_api.set(true);
                                let mut st = store;
                                spawn(async move {
                                    let prefix = if ltype == "group" { "groups" } else { "users" };
                                    let seg = if kind == "collection" { "collections" } else { "items" };
                                    let url = format!("https://api.zotero.org/{prefix}/{lib_id}/{seg}/{key}");
                                    let client = reqwest::Client::new();
                                    let mut req = client.get(&url).header("Zotero-API-Version", "3");
                                    if !api_key.is_empty() {
                                        req = req.header("Zotero-API-Key", api_key);
                                    }
                                    match req.send().await {
                                        Ok(resp) if resp.status().is_success() => {
                                            if let Ok(val) = resp.json::<serde_json::Value>().await {
                                                let data = val.get("data").unwrap_or(&val);
                                                if let Some(t) = data.get("title").or_else(|| data.get("name")).and_then(|v| v.as_str()) {
                                                    title.set(t.to_string());
                                                }
                                                if let Some(d) = data.get("date").and_then(|v| v.as_str()) {
                                                    year.set(d.chars().take(4).collect());
                                                }
                                                if let Some(p) = data.get("publicationTitle").and_then(|v| v.as_str()) {
                                                    pub_title.set(p.to_string());
                                                }
                                                if let Some(doi_s) = data.get("DOI").and_then(|v| v.as_str()) {
                                                    doi.set(doi_s.to_string());
                                                }
                                                if let Some(creators) = data.get("creators").and_then(|v| v.as_array()) {
                                                    let aus: Vec<String> = creators
                                                        .iter()
                                                        .filter_map(|c| {
                                                            let ln = c.get("lastName").or_else(|| c.get("name")).and_then(|v| v.as_str()).unwrap_or("");
                                                            let fnm = c.get("firstName").and_then(|v| v.as_str()).unwrap_or("");
                                                            let s = format!("{ln}{fnm}").trim().to_string();
                                                            if s.is_empty() { None } else { Some(s) }
                                                        })
                                                        .collect();
                                                    authors.set(aus.join("、"));
                                                }
                                                st.show_toast("已从 Zotero Web API 自动拉取题录快照");
                                            }
                                        }
                                        Ok(resp) => st.show_toast(format!("Zotero API 返回 HTTP {}", resp.status())),
                                        Err(e) => st.show_toast(format!("Zotero API 请求失败: {e}")),
                                    }
                                    fetching_api.set(false);
                                });
                            },
                            if *fetching_api.read() { "抓取中..." } else { "API 拉取题录" }
                        }
                    }
                    input {
                        class: "ws-input",
                        style: "width: 100%; margin-bottom: 6px;",
                        placeholder: "文献题名或集合名称 *",
                        value: "{title}",
                        oninput: move |e| title.set(e.value())
                    }
                    div { style: "display: grid; grid-template-columns: 1fr 90px 1fr; gap: 6px; margin-bottom: 6px;",
                        input {
                            class: "ws-input",
                            placeholder: "作者（选填）",
                            value: "{authors}",
                            oninput: move |e| authors.set(e.value())
                        }
                        input {
                            class: "ws-input",
                            placeholder: "年份",
                            value: "{year}",
                            oninput: move |e| year.set(e.value())
                        }
                        input {
                            class: "ws-input",
                            placeholder: "刊名 / 出版社 / DOI",
                            value: "{pub_title}",
                            oninput: move |e| pub_title.set(e.value())
                        }
                    }
                    div { style: "display: flex; gap: 6px;",
                        input {
                            class: "ws-input",
                            style: "flex: 1;",
                            placeholder: "引证用途或阅读备注（选填）",
                            value: "{note}",
                            oninput: move |e| note.set(e.value())
                        }
                        button {
                            class: "ws-btn-primary",
                            style: "padding: 5px 12px; font-size: 12px;",
                            onclick: move |_| {
                                let res = store.db.read().borrow().add_zotero_link(&NewZoteroLinkInput {
                                    entity_type: et_save.clone(),
                                    entity_id: eid_save.clone(),
                                    link_kind: link_kind.read().clone(),
                                    library_type: lib_type.read().clone(),
                                    library_id: String::new(),
                                    zotero_key: zotero_key.read().clone(),
                                    title: title.read().clone(),
                                    authors: authors.read().clone(),
                                    year: year.read().clone(),
                                    publication_title: pub_title.read().clone(),
                                    doi: doi.read().clone(),
                                    note: note.read().clone(),
                                });
                                match res {
                                    Ok(_) => {
                                        zotero_key.set(String::new());
                                        title.set(String::new());
                                        authors.set(String::new());
                                        year.set(String::new());
                                        pub_title.set(String::new());
                                        note.set(String::new());
                                        show_add.set(false);
                                        store.bump();
                                        store.show_toast("已绑定 Zotero 文献快照");
                                        store.trigger_sync_now(true);
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            "绑定文献"
                        }
                    }
                }
            }

            if !links.is_empty() {
                div { style: "display: flex; flex-direction: column; gap: 6px;",
                    for lk in links {
                        {
                            let lid_del = lk.id.clone();
                            let uri = lk.desktop_open_uri();
                            let kind_zh = if lk.link_kind == "collection" { "集合" } else { "文献" };
                            rsx! {
                                div {
                                    key: "zlk-{lk.id}",
                                    class: "ws-subtle",
                                    style: "padding: 8px 10px; display: flex; justify-content: space-between; align-items: center; gap: 8px; font-size: 12px;",
                                    div { style: "min-width: 0;",
                                        div { style: "display: flex; align-items: center; gap: 6px; flex-wrap: wrap;",
                                            span { class: "pill pill-muted", "{kind_zh}" }
                                            strong { "{lk.title}" }
                                            span { style: "font-family: ui-monospace, monospace; font-size: 11px; color: var(--text-muted);",
                                                "[{lk.zotero_key}]"
                                            }
                                        }
                                        if !lk.authors.is_empty() || !lk.publication_title.is_empty() || !lk.note.is_empty() {
                                            div { style: "color: var(--text-muted); font-size: 11.5px; margin-top: 2px;",
                                                "{lk.authors}"
                                                if !lk.year.is_empty() { " ({lk.year})" }
                                                if !lk.publication_title.is_empty() { " · {lk.publication_title}" }
                                                if !lk.note.is_empty() { " — {lk.note}" }
                                            }
                                        }
                                    }
                                    div { style: "display: flex; gap: 5px; flex-shrink: 0;",
                                        button {
                                            class: "ws-btn-secondary",
                                            style: "padding: 3px 8px; font-size: 11.5px;",
                                            title: "{uri}",
                                            onclick: move |_| {
                                                let _ = open::that_detached(&uri);
                                            },
                                            "Zotero 唤起 ↗"
                                        }
                                        button {
                                            class: "ws-btn-ghost",
                                            style: "color: var(--danger); padding: 2px 6px;",
                                            onclick: move |_| {
                                                if store.db.read().borrow().delete_zotero_link(&lid_del).is_ok() {
                                                    store.bump();
                                                    store.show_toast("已解除 Zotero 文献绑定");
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
}

/// 个人设置页内的 Zotero 本地凭据配置卡（纯本机绝对私密不上云）
#[component]
pub fn ZoteroSettingsCard() -> Element {
    let mut store = use_context::<AppStore>();
    let init_cfg = store.db.read().borrow().zotero_config().unwrap_or_default();

    let mut user_lib_id = use_signal(|| init_cfg.user_library_id.clone());
    let mut group_lib_id = use_signal(|| init_cfg.group_library_id.clone());
    let mut group_lib_name = use_signal(|| init_cfg.group_library_name.clone());
    let mut api_key = use_signal(|| init_cfg.api_key_readonly.clone());
    let mut def_type = use_signal(|| init_cfg.default_library_type);

    rsx! {
        div { class: "ws-card", style: "padding: 18px;",
            div { class: "wb-card-title-row",
                h3 { style: "margin: 0; font-size: 15.5px;", "📖 Zotero 本地文献库联动（纯本机凭据不上云）" }
                span { class: "pill pill-muted", "已确认保留外围模块" }
            }
            p { style: "margin: 6px 0 12px 0; font-size: 12px; color: var(--text-muted);",
                "只读 API Key 严格保存于本机 SQLite（永不进入 sync_outbox）；支持按 8 位 Key 自动拉取题录快照并通过 zotero://select 协议一键唤起本地 Zotero。"
            }
            div { class: "form-grid-2",
                div { class: "form-field",
                    label { class: "form-label", "个人 User Library ID" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        placeholder: "如 4829103",
                        value: "{user_lib_id}",
                        oninput: move |e| user_lib_id.set(e.value())
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "课题组 Group Library ID" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        placeholder: "如 5182901",
                        value: "{group_lib_id}",
                        oninput: move |e| group_lib_id.set(e.value())
                    }
                }
            }
            div { class: "form-grid-2",
                div { class: "form-field",
                    label { class: "form-label", "群组文献库显示名称" }
                    input {
                        class: "ws-input",
                        style: "width: 100%;",
                        value: "{group_lib_name}",
                        oninput: move |e| group_lib_name.set(e.value())
                    }
                }
                div { class: "form-field",
                    label { class: "form-label", "默认绑定库类型" }
                    select {
                        class: "ws-select",
                        style: "width: 100%;",
                        value: "{def_type}",
                        onchange: move |e| def_type.set(e.value()),
                        option { value: "user", "个人文献库 (user)" }
                        option { value: "group", "课题组共享库 (group)" }
                    }
                }
            }
            div { class: "form-field",
                label { class: "form-label", "Zotero 只读 Web API Key（选填，留存本机）" }
                input {
                    class: "ws-input",
                    style: "width: 100%;",
                    r#type: "password",
                    placeholder: "仅用于按 Key 自动补全题录元数据",
                    value: "{api_key}",
                    oninput: move |e| api_key.set(e.value())
                }
            }
            div { style: "display: flex; justify-content: flex-end;",
                button {
                    class: "ws-btn-secondary",
                    onclick: move |_| {
                        let cfg = ZoteroConfig {
                            user_library_id: user_lib_id.read().clone(),
                            group_library_id: group_lib_id.read().clone(),
                            group_library_name: group_lib_name.read().clone(),
                            api_key_readonly: api_key.read().clone(),
                            default_library_type: def_type.read().clone(),
                            updated_at: String::new(),
                        };
                        let res = store.db.read().borrow().save_zotero_config(&cfg);
                        match res {
                            Ok(_) => {
                                store.bump();
                                store.show_toast("Zotero 本地配置已保存");
                            }
                            Err(e) => store.show_toast(e.to_string()),
                        }
                    },
                    "保存 Zotero 配置"
                }
            }
        }
    }
}

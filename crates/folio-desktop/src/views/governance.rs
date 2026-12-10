use dioxus::prelude::*;
use folio_core::{NavRoute, ThemeMode};
use folio_mcp::{all_folio_mcp_tools, send_desktop_notification};

use crate::state::AppStore;
use crate::views::zotero::ZoteroSettingsCard;

/// 回收站与本地离线同步队列（sync_outbox）公私边界审计视图
#[component]
pub fn TrashView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let (trash_items, outbox_items) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_trash_items().unwrap_or_default(),
            db.list_sync_outbox().unwrap_or_default(),
        )
    };

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "回收站与公私同步审计" }
                        span { class: "pill pill-muted", "软删除待恢复 {trash_items.len()} 项" }
                        span { class: "pill pill-purple", "本地 sync_outbox {outbox_items.len()} 帧" }
                    }
                    p { class: "page-subtitle",
                        "软删除的课题、稿件、会议、教学档案、待办与灵感均可一键无损恢复；下方实时展示本地同步队列（纯本机私密记录永不入队）"
                    }
                }
            }

            div { class: "wb-columns",
                div { class: "ws-card", style: "padding: 16px;",
                    h3 { style: "margin: 0 0 12px 0; font-size: 15px;", "🗑️ 软删除回收站" }
                    if trash_items.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 28px 16px; text-align: center; color: var(--text-muted);",
                            "回收站为空"
                        }
                    } else {
                        div { style: "display: flex; flex-direction: column; gap: 8px;",
                            for item in trash_items {
                                {
                                    let et_restore = item.entity_type.clone();
                                    let id_restore = item.id.clone();
                                    let et_purge = item.entity_type.clone();
                                    let id_purge = item.id.clone();
                                    rsx! {
                                        div {
                                            key: "{item.entity_type}-{item.id}",
                                            class: "ws-subtle",
                                            style: "padding: 10px 12px; display: flex; justify-content: space-between; align-items: center; gap: 10px;",
                                            div { style: "min-width: 0;",
                                                div { style: "display: flex; align-items: center; gap: 6px;",
                                                    span { class: "pill pill-muted", "{item.entity_label_zh}" }
                                                    strong { style: "font-size: 13.5px;", "{item.title}" }
                                                }
                                                div { style: "font-size: 11.5px; color: var(--text-muted); margin-top: 3px;",
                                                    "删除时间：{item.deleted_at}"
                                                }
                                            }
                                            div { style: "display: flex; gap: 6px; flex-shrink: 0;",
                                                button {
                                                    class: "ws-btn-secondary",
                                                    style: "padding: 4px 10px; font-size: 12px;",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().restore_trash_item(&et_restore, &id_restore).is_ok() {
                                                            store.bump();
                                                            store.show_toast("记录已恢复至原模块");
                                                            store.trigger_sync_now(true);
                                                        }
                                                    },
                                                    "恢复"
                                                }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--danger);",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().purge_trash_item(&et_purge, &id_purge).is_ok() {
                                                            store.bump();
                                                            store.show_toast("已从本地 SQLite 彻底清除");
                                                        }
                                                    },
                                                    "彻底清除"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "ws-card", style: "padding: 16px;",
                    h3 { style: "margin: 0 0 6px 0; font-size: 15px;", "📡 本地离线同步队列 (sync_outbox)" }
                    p { style: "margin: 0 0 12px 0; font-size: 12px; color: var(--text-muted);",
                        "仅课题组共享记录（lab_shared / faculty_only）或共享转私密的撤回墓碑（tombstone_revoke）会写入此表，接入课题组云协同后自动增量推送并确认清空。"
                    }
                    if outbox_items.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 24px 16px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                            "当前队列为 0 帧（所有私密记录均 100% 留存本机，零外发）"
                        }
                    } else {
                        div { style: "display: flex; flex-direction: column; gap: 7px;",
                            for m in outbox_items.iter().rev().take(20) {
                                div {
                                    key: "seq-{m.seq}",
                                    class: "ws-subtle",
                                    style: "padding: 9px 11px; font-size: 12px;",
                                    div { style: "display: flex; justify-content: space-between; align-items: center;",
                                        span {
                                            strong { "#{m.seq} " }
                                            span { class: "pill pill-purple", "{m.op.as_str()}" }
                                            " · {m.entity_type}"
                                        }
                                        span { style: "font-family: ui-monospace, monospace; font-size: 11px; color: var(--text-muted);",
                                            "HLC {m.hlc}"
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

/// 个人设置、原生 MCP Server 审批与令牌中心、Zotero 文献库配置及本地存储架构
#[component]
pub fn SettingsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();

    let (scholar, worker_url_init, mcp_actions, mcp_tokens, due_alerts) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let today = AppStore::today_ymd();
        (
            db.scholar_profile().expect("scholar profile"),
            db.sync_worker_url().unwrap_or_default(),
            db.list_mcp_pending_actions(false).unwrap_or_default(),
            db.list_mcp_tokens().unwrap_or_default(),
            db.scan_due_deadline_alerts(&today, false).unwrap_or_default(),
        )
    };

    let mut name = use_signal(|| scholar.name.clone());
    let mut role = use_signal(|| scholar.role.clone());
    let mut title = use_signal(|| scholar.title.clone());
    let mut edu = use_signal(|| scholar.education.clone());
    let mut aff = use_signal(|| scholar.affiliation.clone());
    let mut interests = use_signal(|| scholar.research_interests.clone());
    let mut worker_url = use_signal(|| worker_url_init);

    let mut new_tok_name = use_signal(|| "Claude Code 本地助手".to_string());
    let mut newly_minted_token = use_signal(|| Option::<String>::None);
    let mut show_mcp_guide = use_signal(|| false);

    let paths_snapshot = store.paths.read().clone();
    let root_path_str = paths_snapshot.root_dir.display().to_string();
    let db_path_str = paths_snapshot.db_path.display().to_string();
    let backups_path_str = paths_snapshot.backups_dir.display().to_string();
    let cloud_warning = paths_snapshot.cloud_sync_warning;
    let open_root_dir = paths_snapshot.root_dir.clone();
    let cur_theme = *store.theme.read();

    let exe_path = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "folio-desktop".to_string());
    let mcp_tools_count = all_folio_mcp_tools().len();
    let pending_count = mcp_actions.iter().filter(|a| a.status == "pending").count();

    let claude_stdio_snippet = format!(
        r#"{{
  "mcpServers": {{
    "folio": {{
      "command": "{}",
      "args": ["--mcp-stdio"]
    }}
  }}
}}"#,
        exe_path
    );

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "个人设置、原生 MCP 治理与外围集成" }
                        span { class: "pill pill-brand", "原生 rmcp {mcp_tools_count} 项工具已挂载" }
                        if pending_count > 0 {
                            span { class: "pill pill-official", "⚠️ 待审批高危 MCP 操作 {pending_count} 项" }
                        }
                    }
                    p { class: "page-subtitle",
                        "免注册单机即用 · 原生 Rust MCP Server (stdio + 127.0.0.1:3080/api/mcp) · Zotero 桌面联动与系统级到期提醒"
                    }
                }
            }

            if let Some(warn_msg) = cloud_warning {
                div {
                    class: "ws-card",
                    style: "padding: 12px 16px; margin-bottom: 16px; border-color: var(--danger); background: var(--danger-soft); color: var(--danger);",
                    "⚠️ {warn_msg}"
                }
            }

            // 顶部核心卡片：原生 Rust MCP Server 控制中心、高危操作二次审批与 Bearer 令牌管理
            div { class: "ws-card", style: "padding: 18px; margin-bottom: 16px;",
                div { style: "display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap; margin-bottom: 12px;",
                    div {
                        div { style: "display: flex; align-items: center; gap: 8px; flex-wrap: wrap;",
                            h3 { style: "margin: 0; font-size: 15.5px;", "🤖 原生 Rust MCP Server 控制与高危操作审批中心" }
                            span { class: "pill pill-success", "stdio + HTTP Loopback 双传输就绪" }
                            span { class: "pill pill-purple", "{mcp_tools_count} Tools 对齐" }
                        }
                        p { style: "margin: 4px 0 0 0; font-size: 12px; color: var(--text-muted);",
                            "直连本机 SQLite WAL（无需 Docker / Node.js）；涉及删除、结项或公私可见性切换的高危写入会自动挂起，等待您在此一键批准。"
                        }
                    }
                    button {
                        class: "ws-btn-secondary",
                        style: "font-size: 12px;",
                        onclick: move |_| {
                            let cur = *show_mcp_guide.read();
                            show_mcp_guide.set(!cur);
                        },
                        if *show_mcp_guide.read() { "收起接入配置" } else { "📋 查看 Claude Code / Cursor 接入配置" }
                    }
                }

                if *show_mcp_guide.read() {
                    div { class: "wb-columns", style: "margin-bottom: 14px;",
                        div { class: "ws-subtle", style: "padding: 11px 13px; font-size: 12px;",
                            strong { "方式 A：零端口本地 stdio 直连（推荐 Claude Code Desktop / CLI）" }
                            pre {
                                style: "margin: 6px 0 0 0; padding: 8px; background: var(--bg-surface); border-radius: 6px; font-family: ui-monospace, monospace; font-size: 11px; overflow-x: auto;",
                                "{claude_stdio_snippet}"
                            }
                        }
                        div { class: "ws-subtle", style: "padding: 11px 13px; font-size: 12px;",
                            strong { "方式 B：桌面端内嵌 Streamable HTTP Loopback 端点" }
                            div { style: "margin-top: 6px; font-family: ui-monospace, monospace; font-size: 11.5px; color: var(--brand);",
                                "POST http://127.0.0.1:3080/api/mcp"
                            }
                            p { style: "margin: 6px 0 0 0; color: var(--text-muted); line-height: 1.5;",
                                "桌面窗口运行期自动监听本机 127.0.0.1 回环地址。生成下方 wsk_ 访问令牌后，所有 HTTP 请求均强制校验 Authorization: Bearer <TOKEN>。"
                            }
                        }
                    }
                }

                // 1. 高危操作待审批单列表
                div { style: "margin-bottom: 14px;",
                    div { style: "font-size: 13px; font-weight: 600; margin-bottom: 8px;",
                        "🛡️ MCP 高危操作审批队列（待处理 {pending_count} 项）"
                    }
                    if mcp_actions.is_empty() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 14px; text-align: center; color: var(--text-muted); font-size: 12.5px;",
                            "当前无待审批的高危 MCP 操作（常规检索、新建灵感/待办/纪要直通执行并记录审计日志）"
                        }
                    } else {
                        div { style: "display: flex; flex-direction: column; gap: 8px;",
                            for act in mcp_actions.iter().take(12) {
                                {
                                    let aid_ok = act.id.clone();
                                    let aid_no = act.id.clone();
                                    let is_pending = act.status == "pending";
                                    let st_pill = match act.status.as_str() {
                                        "approved" => ("pill pill-success", "✓ 已批准执行"),
                                        "rejected" => ("pill pill-muted", "✕ 已拒绝"),
                                        _ => ("pill pill-official", "⚠️ 待学者审批"),
                                    };
                                    rsx! {
                                        div {
                                            key: "mpnd-{act.id}",
                                            class: "ws-subtle",
                                            style: if is_pending {
                                                "padding: 11px 13px; border: 1px solid var(--danger); background: var(--danger-soft);"
                                            } else {
                                                "padding: 9px 12px; opacity: 0.85;"
                                            },
                                            div { style: "display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;",
                                                div { style: "min-width: 0; flex: 1;",
                                                    div { style: "display: flex; align-items: center; gap: 6px; flex-wrap: wrap; margin-bottom: 4px;",
                                                        span { class: "{st_pill.0}", "{st_pill.1}" }
                                                        span {
                                                            class: "folio-version-pill",
                                                            "确认码 {act.confirmation_code}"
                                                        }
                                                        strong { style: "font-size: 13px;", "{act.tool_name}" }
                                                        span { style: "font-size: 11.5px; color: var(--text-muted);",
                                                            "来源：{act.token_name}"
                                                        }
                                                    }
                                                    div { style: "font-size: 12.5px; color: var(--text-primary);",
                                                        "{act.preview_summary}"
                                                    }
                                                    if !act.execution_result.is_empty() {
                                                        div { style: "font-size: 11.5px; color: var(--text-secondary); margin-top: 3px;",
                                                            "执行结果：{act.execution_result}"
                                                        }
                                                    }
                                                }
                                                if is_pending {
                                                    div { style: "display: flex; gap: 6px; flex-shrink: 0;",
                                                        button {
                                                            class: "ws-btn-primary",
                                                            style: "padding: 5px 12px; font-size: 12px;",
                                                            onclick: move |_| {
                                                                let res = store.db.read().borrow_mut().approve_mcp_pending_action(&aid_ok);
                                                                match res {
                                                                    Ok(done) => {
                                                                        store.bump();
                                                                        store.show_toast(done.execution_result);
                                                                        store.trigger_sync_now(true);
                                                                    }
                                                                    Err(e) => store.show_toast(e.to_string()),
                                                                }
                                                            },
                                                            "✓ 批准并执行"
                                                        }
                                                        button {
                                                            class: "ws-btn-secondary",
                                                            style: "padding: 5px 10px; font-size: 12px;",
                                                            onclick: move |_| {
                                                                if store.db.read().borrow().reject_mcp_pending_action(&aid_no).is_ok() {
                                                                    store.bump();
                                                                    store.show_toast("已拒绝该高危 MCP 操作");
                                                                }
                                                            },
                                                            "✕ 拒绝"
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

                // 2. MCP 访问令牌 (mcp_tokens) 管理
                div { style: "padding-top: 12px; border-top: 1px solid var(--border-subtle);",
                    div { style: "display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 8px;",
                        span { style: "font-size: 13px; font-weight: 600;",
                            "🔑 HTTP Loopback 访问令牌管理 (mcp_tokens · 已签发 {mcp_tokens.len()} 枚)"
                        }
                        div { style: "display: flex; gap: 6px;",
                            input {
                                class: "ws-input",
                                style: "width: 200px;",
                                placeholder: "客户端名称（如 Claude Code）",
                                value: "{new_tok_name}",
                                oninput: move |e| new_tok_name.set(e.value())
                            }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 4px 11px; font-size: 12px;",
                                onclick: move |_| {
                                    let scopes = vec!["read".to_string(), "write".to_string()];
                                    let res = store.db.read().borrow().create_mcp_token(&new_tok_name.read(), &scopes, Some(180));
                                    match res {
                                        Ok((_, raw)) => {
                                            newly_minted_token.set(Some(raw));
                                            store.bump();
                                            store.show_toast("已签发新 MCP 访问令牌（明文仅展示一次，请妥善复制）");
                                        }
                                        Err(e) => store.show_toast(e.to_string()),
                                    }
                                },
                                "+ 签发 wsk_ 令牌"
                            }
                        }
                    }

                    if let Some(raw_tok) = newly_minted_token.read().clone() {
                        div {
                            class: "ws-subtle",
                            style: "padding: 10px 12px; margin-bottom: 8px; border: 1px solid var(--brand); font-size: 12px;",
                            div { style: "font-weight: 600; color: var(--brand); margin-bottom: 3px;",
                                "新签发令牌明文（数据库仅存 SHA-256 哈希，关闭后不再显示）："
                            }
                            code { style: "font-family: ui-monospace, monospace; word-break: break-all; user-select: all;",
                                "{raw_tok}"
                            }
                        }
                    }

                    if !mcp_tokens.is_empty() {
                        div { style: "display: flex; flex-wrap: wrap; gap: 8px;",
                            for tok in mcp_tokens {
                                {
                                    let tid_rev = tok.id.clone();
                                    let is_revoked = tok.revoked_at.is_some();
                                    rsx! {
                                        div {
                                            key: "mtok-{tok.id}",
                                            class: "ws-subtle",
                                            style: "padding: 6px 10px; font-size: 12px; display: inline-flex; align-items: center; gap: 7px;",
                                            strong { "{tok.name}" }
                                            code { style: "font-family: ui-monospace, monospace; color: var(--text-muted);",
                                                "{tok.token_prefix}…"
                                            }
                                            if is_revoked {
                                                span { class: "pill pill-muted", "已吊销" }
                                            } else {
                                                span { class: "pill pill-success", "有效" }
                                                button {
                                                    class: "ws-btn-ghost",
                                                    style: "color: var(--danger); padding: 1px 5px; font-size: 11.5px;",
                                                    onclick: move |_| {
                                                        if store.db.read().borrow().revoke_mcp_token(&tid_rev).is_ok() {
                                                            store.bump();
                                                            store.show_toast("已吊销该 MCP 访问令牌");
                                                        }
                                                    },
                                                    "吊销"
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

            div { class: "wb-columns",
                // 左栏：本地学者档案 + 本地到期提醒扫描中心
                div { style: "display: flex; flex-direction: column; gap: 16px;",
                    div { class: "ws-card", style: "padding: 18px;",
                        h3 { style: "margin: 0 0 14px 0; font-size: 15.5px;", "👤 本地学者档案（持久化于本机 SQLite）" }
                        div { class: "form-grid-2",
                            div { class: "form-field",
                                label { class: "form-label", "姓名 *" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    value: "{name}",
                                    oninput: move |e| name.set(e.value())
                                }
                            }
                            div { class: "form-field",
                                label { class: "form-label", "学者身份" }
                                select {
                                    class: "ws-select",
                                    style: "width: 100%;",
                                    value: "{role}",
                                    onchange: move |e| role.set(e.value()),
                                    option { value: "faculty", "高校教师 / 导师" }
                                    option { value: "student", "硕博研究生" }
                                }
                            }
                        }
                        div { class: "form-grid-2",
                            div { class: "form-field",
                                label { class: "form-label", "职称 / 岗位" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    value: "{title}",
                                    oninput: move |e| title.set(e.value())
                                }
                            }
                            div { class: "form-field",
                                label { class: "form-label", "学位" }
                                input {
                                    class: "ws-input",
                                    style: "width: 100%;",
                                    value: "{edu}",
                                    oninput: move |e| edu.set(e.value())
                                }
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "所属院校 / 机构" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                value: "{aff}",
                                oninput: move |e| aff.set(e.value())
                            }
                        }
                        div { class: "form-field",
                            label { class: "form-label", "研究方向" }
                            input {
                                class: "ws-input",
                                style: "width: 100%;",
                                value: "{interests}",
                                oninput: move |e| interests.set(e.value())
                            }
                        }
                        div { style: "display: flex; justify-content: space-between; align-items: center; margin-top: 14px;",
                            button {
                                class: "ws-btn-secondary",
                                onclick: move |_| store.toggle_theme(),
                                if cur_theme == ThemeMode::Dark {
                                    "☀️ 切换为暖纸浅色主题"
                                } else {
                                    "🌙 切换为护眼深色主题"
                                }
                            }
                            button {
                                class: "ws-btn-primary",
                                onclick: move |_| {
                                    let res = store.db.read().borrow().update_scholar_profile(
                                        &name.read(),
                                        &role.read(),
                                        &title.read(),
                                        &edu.read(),
                                        &aff.read(),
                                        &interests.read(),
                                    );
                                    match res {
                                        Ok(_) => {
                                            store.bump();
                                            store.show_toast("学者档案已更新并写入本地 SQLite");
                                        }
                                        Err(e) => store.show_toast(e.to_string()),
                                    }
                                },
                                "保存学者档案"
                            }
                        }
                    }

                    // 本地定时到期提醒雷达卡
                    div { class: "ws-card", style: "padding: 18px;",
                        div { class: "wb-card-title-row",
                            h3 { style: "margin: 0; font-size: 15.5px;", "🔔 系统通知与本地到期提醒雷达 ({due_alerts.len()})" }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: move |_| {
                                    send_desktop_notification(
                                        "Folio 科研工作台 · 提醒自检",
                                        "macOS / Windows 原生系统桌面通知与后台截止提醒调度器运行正常。",
                                    );
                                    store.show_toast("已发送系统级原生通知测试消息");
                                },
                                "测试系统通知"
                            }
                        }
                        p { style: "margin: 6px 0 10px 0; font-size: 12px; color: var(--text-muted);",
                            "后台自动扫描近 3 日待办、近 7 日退修/官方红线及近期会议提醒，按日去重推送系统原生通知。"
                        }
                        if due_alerts.is_empty() {
                            div {
                                class: "ws-subtle",
                                style: "padding: 12px; text-align: center; font-size: 12px; color: var(--text-muted);",
                                "近期无逾期或临期截止红线"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 6px;",
                                for al in due_alerts.iter().take(6) {
                                    div {
                                        key: "al-{al.key}",
                                        class: "ws-subtle",
                                        style: "padding: 7px 10px; font-size: 12px; display: flex; justify-content: space-between; align-items: center;",
                                        span {
                                            span {
                                                class: if al.is_official { "pill pill-official" } else { "pill pill-internal" },
                                                "{al.module_zh}"
                                            }
                                            " {al.title}"
                                        }
                                        span { style: "font-family: ui-monospace, monospace; color: var(--text-muted);",
                                            if al.days_left < 0 {
                                                "逾期 {-al.days_left} 天 ({al.due_date})"
                                            } else if al.days_left == 0 {
                                                "今日截止 ({al.due_date})"
                                            } else {
                                                "剩 {al.days_left} 天 ({al.due_date})"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // 右栏：Zotero 文献库配置 + Cloudflare 协同网关 + 本地存储路径
                div { style: "display: flex; flex-direction: column; gap: 16px;",
                    ZoteroSettingsCard {}

                    div { class: "ws-card", style: "padding: 18px;",
                        div { class: "wb-card-title-row",
                            h3 { style: "margin: 0; font-size: 15.5px;", "☁️ 课题组云协同 (Cloudflare D1 + R2)" }
                            button {
                                class: "ws-btn-primary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: move |_| store.navigate(NavRoute::Groups),
                                "前往课题组协作中心 →"
                            }
                        }
                        p { style: "margin: 6px 0 10px 0; font-size: 12px; color: var(--text-muted);",
                            "游标增量日志 (OpLog) + HLC 字段级自动合并与 R2 共享附件按需缓存已全线就绪；MCP 写入共享实体后亦会自动触发云协同推送。"
                        }
                        div { class: "form-field",
                            label { class: "form-label", "自部署 Cloudflare Worker 协同网关 URL" }
                            div { style: "display: flex; gap: 8px;",
                                input {
                                    class: "ws-input",
                                    style: "flex: 1;",
                                    placeholder: "https://folio-worker.your-lab.workers.dev",
                                    value: "{worker_url}",
                                    oninput: move |e| worker_url.set(e.value())
                                }
                                button {
                                    class: "ws-btn-secondary",
                                    onclick: move |_| {
                                        if store.db.read().borrow().set_sync_worker_url(&worker_url.read()).is_ok() {
                                            store.show_toast("已保存协同网关地址配置");
                                        }
                                    },
                                    "保存"
                                }
                            }
                        }
                    }

                    div { class: "ws-card", style: "padding: 18px;",
                        div { class: "wb-card-title-row",
                            h3 { style: "margin: 0; font-size: 15.5px;", "💾 本地存储路径规范" }
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 4px 10px; font-size: 12px;",
                                onclick: {
                                    let dir = open_root_dir.clone();
                                    move |_| {
                                        let _ = open::that_detached(&dir);
                                    }
                                },
                                "在访达中打开 ↗"
                            }
                        }
                        div { style: "display: flex; flex-direction: column; gap: 8px; font-size: 12px;",
                            div { class: "ws-subtle", style: "padding: 8px 10px;",
                                div { style: "color: var(--text-muted);", "主数据库 (SQLite WAL + Bundled)" }
                                div { style: "font-family: ui-monospace, monospace; word-break: break-all; margin-top: 2px;", "{db_path_str}" }
                            }
                            div { class: "ws-subtle", style: "padding: 8px 10px;",
                                div { style: "color: var(--text-muted);", "应用数据根目录" }
                                div { style: "font-family: ui-monospace, monospace; word-break: break-all; margin-top: 2px;", "{root_path_str}" }
                            }
                            div { class: "ws-subtle", style: "padding: 8px 10px;",
                                div { style: "color: var(--text-muted);", "冷备快照包目录（可按需导出至 Seafile）" }
                                div { style: "font-family: ui-monospace, monospace; word-break: break-all; margin-top: 2px;", "{backups_path_str}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

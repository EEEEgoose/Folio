use std::path::PathBuf;

use dioxus::prelude::*;
use folio_core::{GroupRole, NavRoute, SyncBadgeKind, Visibility};

use crate::state::AppStore;

fn format_bytes(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.2} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{} B", bytes.max(0))
    }
}

/// 课题组协作中心（里程碑 3：Cloudflare Worker D1 + R2 增量协同、邀请码鉴权、R2 附件缓存与冲突审计）
#[component]
pub fn GroupsView() -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let syncing = *store.is_syncing.read();
    let paths_rc = store.paths.read().clone();

    let (
        groups,
        sync_summary,
        default_worker_url,
        shared_projects,
        shared_writings,
        audit_logs,
        actor_id,
    ) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        let groups = db.list_research_groups().unwrap_or_default();
        let summary = db.sync_status_summary(syncing).unwrap_or_default();
        let url = db.sync_worker_url().unwrap_or_default();
        let projs: Vec<_> = db
            .list_projects()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.visibility.is_cloud_synced())
            .collect();
        let wrts: Vec<_> = db
            .list_writings()
            .unwrap_or_default()
            .into_iter()
            .filter(|w| w.visibility.is_cloud_synced())
            .collect();
        let audits = db.list_audit_logs(25).unwrap_or_default();
        let actor = db.cloud_actor_id().to_string();
        (groups, summary, url, projs, wrts, audits, actor)
    };

    let mut worker_url = use_signal(|| {
        if default_worker_url.trim().is_empty() {
            "http://127.0.0.1:8787".to_string()
        } else {
            default_worker_url
        }
    });
    let mut create_name = use_signal(String::new);
    let mut create_code = use_signal(String::new);
    let mut create_desc = use_signal(String::new);
    let mut create_zotero = use_signal(String::new);
    let mut join_code = use_signal(String::new);
    let mut selected_gid = use_signal(|| groups.first().map(|g| g.id.clone()).unwrap_or_default());

    let active_group = groups
        .iter()
        .find(|g| g.id == *selected_gid.read())
        .or_else(|| groups.first())
        .cloned();

    let (members, invitations, group_attachments) = if let Some(ref g) = active_group {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.list_group_members(&g.id).unwrap_or_default(),
            db.list_group_invitations(&g.id).unwrap_or_default(),
            db.list_group_attachments(&paths_rc, &g.id).unwrap_or_default(),
        )
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    let badge_cls = match sync_summary.badge {
        SyncBadgeKind::Synced => "pill pill-success",
        SyncBadgeKind::Pending | SyncBadgeKind::Syncing => "pill pill-purple",
        SyncBadgeKind::OfflineRetry => "pill pill-warning",
        SyncBadgeKind::Standalone => "pill pill-muted",
    };

    rsx! {
        div {
            div { class: "page-header",
                div {
                    div { class: "page-title-row",
                        h1 { class: "page-title", "课题组云协同 (Cloudflare D1 + R2)" }
                        span { class: "{badge_cls}", "{sync_summary.badge.label_zh()}" }
                        span { class: "pill pill-muted", "待推队列 {sync_summary.pending_outbox_count} 帧" }
                    }
                    p { class: "page-subtitle",
                        "游标增量日志（Cursor-based OpLog）+ 混合逻辑时钟（HLC）字段级自动合并 · 个人 private 记录零外发 · 25MB 内共享附件直存 R2"
                    }
                }
                div { style: "display: flex; gap: 8px; align-items: center;",
                    button {
                        class: "ws-btn-primary",
                        disabled: syncing,
                        onclick: move |_| store.trigger_sync_now(false),
                        if syncing { "↻ 正在同步..." } else { "⇄ 立即双向同步" }
                    }
                }
            }

            // 网关配置 + 创建课题组 / 邀请码加入 双栏卡片
            div { class: "ws-card", style: "padding: 16px; margin-bottom: 16px;",
                div { style: "display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 12px;",
                    div { style: "flex: 1; min-width: 280px;",
                        label { class: "form-label", "Cloudflare Worker 协同网关地址（本地联调默认 http://127.0.0.1:8787）" }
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
                                    let url = worker_url.read().clone();
                                    let _ = store.db.read().borrow().set_sync_worker_url(&url);
                                    let client = store.sync_client.read().clone();
                                    let mut st = store;
                                    spawn(async move {
                                        match client.check_health(&url).await {
                                            Ok(v) => {
                                                let rt = v.get("runtime").and_then(|s| s.as_str()).unwrap_or("worker");
                                                st.show_toast(format!("网关连通正常 ({rt})"));
                                            }
                                            Err(e) => st.show_toast(format!("网关探活失败：{e}")),
                                        }
                                    });
                                },
                                "保存并测试连通性"
                            }
                        }
                    }
                    div { class: "ws-subtle", style: "padding: 8px 12px; font-size: 11.5px;",
                        div { style: "color: var(--text-muted);", "本机协同节点标识" }
                        div { style: "font-family: ui-monospace, monospace; font-weight: 600; margin-top: 2px;", "{actor_id}" }
                    }
                }

                div { class: "wb-columns",
                    // 左：导师创建新课题组
                    div { class: "ws-subtle", style: "padding: 14px;",
                        h4 { style: "margin: 0 0 8px 0; font-size: 14px;", "🏛️ 创建课题组（导师 / 课题组负责人）" }
                        div { style: "display: grid; grid-template-columns: 1fr 120px; gap: 8px; margin-bottom: 8px;",
                            input {
                                class: "ws-input",
                                placeholder: "课题组名称（如：江南区域社会史课题组）*",
                                value: "{create_name}",
                                oninput: move |e| create_name.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                placeholder: "代号 JNHIST",
                                value: "{create_code}",
                                oninput: move |e| create_code.set(e.value())
                            }
                        }
                        div { style: "display: grid; grid-template-columns: 1fr 160px; gap: 8px; margin-bottom: 10px;",
                            input {
                                class: "ws-input",
                                placeholder: "研究领域与协作说明（选填）",
                                value: "{create_desc}",
                                oninput: move |e| create_desc.set(e.value())
                            }
                            input {
                                class: "ws-input",
                                placeholder: "Zotero 群组库 ID",
                                value: "{create_zotero}",
                                oninput: move |e| create_zotero.set(e.value())
                            }
                        }
                        button {
                            class: "ws-btn-primary",
                            style: "font-size: 12.5px;",
                            disabled: syncing,
                            onclick: move |_| {
                                let url = worker_url.read().clone();
                                let nm = create_name.read().clone();
                                let cd = create_code.read().clone();
                                let ds = create_desc.read().clone();
                                let zt = create_zotero.read().clone();
                                let client = store.sync_client.read().clone();
                                let db_rc = store.db.read().clone();
                                let paths_c = store.paths.read().clone();
                                let mut st = store;
                                spawn(async move {
                                    st.is_syncing.set(true);
                                    let res = client
                                        .create_group_and_persist(&db_rc, &url, &nm, &cd, &ds, &zt)
                                        .await;
                                    match res {
                                        Ok((grp, _invs)) => {
                                            let _ = client.sync_group_once(&db_rc, &paths_c, &grp.id).await;
                                            st.is_syncing.set(false);
                                            selected_gid.set(grp.id);
                                            create_name.set(String::new());
                                            create_code.set(String::new());
                                            create_desc.set(String::new());
                                            st.bump();
                                            st.show_toast(format!("已创建课题组「{}」并签发教师/研究生双邀请码", grp.name));
                                        }
                                        Err(e) => {
                                            st.is_syncing.set(false);
                                            st.show_toast(e.to_string());
                                        }
                                    }
                                });
                            },
                            "+ 创建云端课题组并获取邀请码"
                        }
                    }

                    // 右：输入邀请码加入课题组
                    div { class: "ws-subtle", style: "padding: 14px; display: flex; flex-direction: column; justify-content: space-between;",
                        div {
                            h4 { style: "margin: 0 0 8px 0; font-size: 14px;", "🔑 输入邀请码加入课题组（研究生 / 合作教师）" }
                            p { style: "margin: 0 0 10px 0; font-size: 12px; color: var(--text-muted);",
                                "粘贴导师发来的邀请码（以 -STU 结尾为研究生权限，自动过滤 faculty_only 教师机密记录；以 -FAC 结尾为组内教师权限）。"
                            }
                            input {
                                class: "ws-input",
                                style: "width: 100%; font-family: ui-monospace, monospace;",
                                placeholder: "FOLIO-XXXXXX-STU 或 FOLIO-XXXXXX-FAC",
                                value: "{join_code}",
                                oninput: move |e| join_code.set(e.value())
                            }
                        }
                        div { style: "margin-top: 10px;",
                            button {
                                class: "ws-btn-primary",
                                style: "font-size: 12.5px;",
                                disabled: syncing,
                                onclick: move |_| {
                                    let url = worker_url.read().clone();
                                    let code = join_code.read().clone();
                                    let client = store.sync_client.read().clone();
                                    let db_rc = store.db.read().clone();
                                    let paths_c = store.paths.read().clone();
                                    let mut st = store;
                                    spawn(async move {
                                        st.is_syncing.set(true);
                                        let res = client
                                            .join_group_and_persist(&db_rc, &paths_c, &url, &code)
                                            .await;
                                        st.is_syncing.set(false);
                                        match res {
                                            Ok((grp, cycle)) => {
                                                selected_gid.set(grp.id);
                                                join_code.set(String::new());
                                                st.bump();
                                                st.show_toast(format!(
                                                    "已加入「{}」（角色：{}，首轮同步拉取 {} 帧）",
                                                    grp.name,
                                                    grp.my_role.short_badge_zh(),
                                                    cycle.pulled_entries_count
                                                ));
                                            }
                                            Err(e) => st.show_toast(e.to_string()),
                                        }
                                    });
                                },
                                "验证邀请码并接入双向同步"
                            }
                        }
                    }
                }
            }

            // 已连接课题组工作台
            if let Some(grp) = active_group {
                if groups.len() > 1 {
                    div { style: "display: flex; gap: 6px; margin-bottom: 12px; flex-wrap: wrap;",
                        for g in &groups {
                            {
                                let gid = g.id.clone();
                                let active = gid == grp.id;
                                rsx! {
                                    button {
                                        key: "gtab-{gid}",
                                        class: if active { "filter-chip active" } else { "filter-chip" },
                                        onclick: move |_| selected_gid.set(gid.clone()),
                                        "{g.name} ({g.my_role.short_badge_zh()})"
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "wb-columns", style: "margin-bottom: 16px;",
                    // 左栏：课题组状态、成员名册与邀请码签发
                    div { class: "ws-card", style: "padding: 16px;",
                        div { style: "display: flex; justify-content: space-between; align-items: flex-start; gap: 10px; margin-bottom: 12px;",
                            div {
                                div { style: "display: flex; align-items: center; gap: 8px;",
                                    h3 { style: "margin: 0; font-size: 16px;", "{grp.name}" }
                                    span { class: "pill pill-internal", "{grp.my_role.label_zh()}" }
                                    if !grp.code.is_empty() {
                                        span { class: "pill pill-muted", "{grp.code}" }
                                    }
                                }
                                div { style: "font-size: 12px; color: var(--text-muted); margin-top: 4px;",
                                    "D1 增量游标 seq=#{grp.last_seq} · 网关 {grp.worker_url}"
                                }
                                if !grp.last_error.is_empty() {
                                    div { style: "font-size: 12px; color: var(--danger); margin-top: 4px;",
                                        "⚠️ 最近网络异常（已转入离线积压，联网后自动补推）：{grp.last_error}"
                                    }
                                }
                            }
                            {
                                let gid_ref = grp.id.clone();
                                rsx! {
                                    button {
                                        class: "ws-btn-secondary",
                                        style: "padding: 4px 10px; font-size: 12px;",
                                        onclick: move |_| {
                                            let client = store.sync_client.read().clone();
                                            let db_rc = store.db.read().clone();
                                            let gid = gid_ref.clone();
                                            let mut st = store;
                                            spawn(async move {
                                                match client.refresh_group_overview(&db_rc, &gid).await {
                                                    Ok(_) => {
                                                        st.bump();
                                                        st.show_toast("已刷新课题组成员与邀请码状态");
                                                    }
                                                    Err(e) => st.show_toast(e.to_string()),
                                                }
                                            });
                                        },
                                        "刷新成员名册"
                                    }
                                }
                            }
                        }

                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 6px;",
                            "👥 课题组成员 ({members.len()})"
                        }
                        div { style: "display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px;",
                            for m in &members {
                                div {
                                    key: "mbr-{m.id}",
                                    class: "ws-subtle",
                                    style: "padding: 8px 11px; display: flex; justify-content: space-between; align-items: center; font-size: 12.5px;",
                                    div {
                                        strong { "{m.user_name}" }
                                        if !m.affiliation.is_empty() {
                                            span { style: "color: var(--text-muted); margin-left: 6px;", "· {m.affiliation}" }
                                        }
                                    }
                                    span {
                                        class: if m.group_role.can_access_faculty_only() { "pill pill-purple" } else { "pill pill-muted" },
                                        "{m.group_role.short_badge_zh()}"
                                    }
                                }
                            }
                        }

                        if grp.my_role.can_manage_invitations() {
                            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                                span { style: "font-size: 13px; font-weight: 600;", "🎟️ 课题组邀请码 ({invitations.len()})" }
                                div { style: "display: flex; gap: 6px;",
                                    {
                                        let gid_stu = grp.id.clone();
                                        let gid_fac = grp.id.clone();
                                        rsx! {
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 3px 9px; font-size: 11.5px;",
                                                onclick: move |_| {
                                                    let client = store.sync_client.read().clone();
                                                    let db_rc = store.db.read().clone();
                                                    let gid = gid_stu.clone();
                                                    let mut st = store;
                                                    spawn(async move {
                                                        match client.create_group_invitation(&db_rc, &gid, GroupRole::Student, 30).await {
                                                            Ok(inv) => {
                                                                st.bump();
                                                                st.show_toast(format!("已签发研究生邀请码：{}", inv.code));
                                                            }
                                                            Err(e) => st.show_toast(e.to_string()),
                                                        }
                                                    });
                                                },
                                                "+ 签发研究生码"
                                            }
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 3px 9px; font-size: 11.5px;",
                                                onclick: move |_| {
                                                    let client = store.sync_client.read().clone();
                                                    let db_rc = store.db.read().clone();
                                                    let gid = gid_fac.clone();
                                                    let mut st = store;
                                                    spawn(async move {
                                                        match client.create_group_invitation(&db_rc, &gid, GroupRole::Faculty, 10).await {
                                                            Ok(inv) => {
                                                                st.bump();
                                                                st.show_toast(format!("已签发组内教师邀请码：{}", inv.code));
                                                            }
                                                            Err(e) => st.show_toast(e.to_string()),
                                                        }
                                                    });
                                                },
                                                "+ 签发教师码"
                                            }
                                        }
                                    }
                                }
                            }
                            div { style: "display: flex; flex-direction: column; gap: 6px;",
                                for inv in &invitations {
                                    div {
                                        key: "inv-{inv.code}",
                                        class: "ws-subtle",
                                        style: "padding: 8px 11px; display: flex; justify-content: space-between; align-items: center; font-size: 12px;",
                                        span { style: "font-family: ui-monospace, monospace; font-weight: 700; color: var(--brand);",
                                            "{inv.code}"
                                        }
                                        span { style: "color: var(--text-muted);",
                                            "{inv.target_role.short_badge_zh()} · 已用 {inv.used_count}/{inv.max_uses}"
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 右栏：R2 共享附件中心 + 已共享课题/稿件一览
                    div { class: "ws-card", style: "padding: 16px;",
                        h3 { style: "margin: 0 0 10px 0; font-size: 15px;",
                            "📦 Cloudflare R2 共享附件与协同资源"
                        }
                        div { style: "display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 12px;",
                            span { class: "pill pill-internal", "共享课题 {shared_projects.len()} 项" }
                            span { class: "pill pill-purple", "共享稿件 {shared_writings.len()} 篇" }
                            span { class: "pill pill-success", "R2 共享附件 {group_attachments.len()} 份" }
                        }

                        if group_attachments.is_empty() {
                            div {
                                class: "ws-subtle",
                                style: "padding: 14px; font-size: 12px; color: var(--text-muted); margin-bottom: 12px;",
                                "尚无课题组共享附件。在任意共享「课题项目」或「写作稿件」详情抽屉中挂载附件（≤25MB），同步时自动按 groups/group_id/sha256 直存 R2。"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 7px; margin-bottom: 14px;",
                                for att in &group_attachments {
                                    {
                                        let aid_dl = att.id.clone();
                                        let open_path = att.storage_path.clone();
                                        let is_cached = att.is_cached_locally;
                                        rsx! {
                                            div {
                                                key: "gatt-{att.id}",
                                                class: "ws-subtle",
                                                style: "padding: 9px 11px; display: flex; justify-content: space-between; align-items: center; gap: 8px;",
                                                div { style: "min-width: 0;",
                                                    div { style: "display: flex; align-items: center; gap: 6px;",
                                                        strong { style: "font-size: 12.5px;", "{att.file_name}" }
                                                        span { class: "pill pill-muted", "{format_bytes(att.file_size)}" }
                                                        span { class: "pill pill-purple", "{att.visibility.short_badge_zh()}" }
                                                    }
                                                    div { style: "font-size: 11px; color: var(--text-muted); margin-top: 2px; font-family: ui-monospace, monospace;",
                                                        "SHA256 {&att.sha256[..att.sha256.len().min(16)]}… · 上传者 {att.uploaded_by_name}"
                                                    }
                                                }
                                                div { style: "display: flex; gap: 6px; flex-shrink: 0;",
                                                    if is_cached {
                                                        span { class: "pill pill-success", "已缓存本机" }
                                                        button {
                                                            class: "ws-btn-secondary",
                                                            style: "padding: 3px 9px; font-size: 11.5px;",
                                                            onclick: move |_| {
                                                                let _ = open::that_detached(&open_path);
                                                            },
                                                            "打开 ↗"
                                                        }
                                                    } else {
                                                        button {
                                                            class: "ws-btn-primary",
                                                            style: "padding: 4px 10px; font-size: 11.5px;",
                                                            onclick: move |_| {
                                                                let client = store.sync_client.read().clone();
                                                                let db_rc = store.db.read().clone();
                                                                let paths_c = store.paths.read().clone();
                                                                let aid = aid_dl.clone();
                                                                let mut st = store;
                                                                spawn(async move {
                                                                    match client.download_and_cache_attachment(&db_rc, &paths_c, &aid).await {
                                                                        Ok(rec) => {
                                                                            st.bump();
                                                                            st.show_toast(format!("已从 R2 校验 SHA-256 并缓存至本机：{}", rec.file_name));
                                                                        }
                                                                        Err(e) => st.show_toast(e.to_string()),
                                                                    }
                                                                });
                                                            },
                                                            "☁️ 从 R2 下载缓存"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        div { style: "font-size: 13px; font-weight: 600; margin-bottom: 6px;",
                            "📚 当前课题组共享课题与稿件"
                        }
                        if shared_projects.is_empty() && shared_writings.is_empty() {
                            div { style: "font-size: 12px; color: var(--text-muted);",
                                "在「项目管理」或「写作管理」中将记录可见性设为「课题组共享」或「仅组内教师可见」即可纳入双向协同。"
                            }
                        } else {
                            div { style: "display: flex; flex-direction: column; gap: 6px;",
                                for p in shared_projects.iter().take(6) {
                                    {
                                        let pid = p.id.clone();
                                        rsx! {
                                            div {
                                                key: "sp-{p.id}",
                                                class: "ws-subtle",
                                                style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; font-size: 12.5px; cursor: pointer;",
                                                onclick: move |_| {
                                                    store.entity_jump_id.set(Some(pid.clone()));
                                                    store.navigate(NavRoute::Projects);
                                                },
                                                span { "[课题] {p.title}" }
                                                span { class: "pill pill-purple", "{p.visibility.short_badge_zh()}" }
                                            }
                                        }
                                    }
                                }
                                for w in shared_writings.iter().take(6) {
                                    {
                                        let wid = w.id.clone();
                                        rsx! {
                                            div {
                                                key: "sw-{w.id}",
                                                class: "ws-subtle",
                                                style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; font-size: 12.5px; cursor: pointer;",
                                                onclick: move |_| {
                                                    store.entity_jump_id.set(Some(wid.clone()));
                                                    store.navigate(NavRoute::Writings);
                                                },
                                                span { "[稿件] {w.title}" }
                                                span { class: "pill pill-purple", "{w.visibility.short_badge_zh()}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // HLC 冲突消解与共享转私密撤回墓碑审计日志
            div { class: "ws-card", style: "padding: 16px;",
                h3 { style: "margin: 0 0 8px 0; font-size: 14.5px;",
                    "🛡️ HLC 冲突消解与公私撤回墓碑审计日志 ({audit_logs.len()})"
                }
                if audit_logs.is_empty() {
                    div { style: "font-size: 12px; color: var(--text-muted);",
                        "当前无并发字段冲突覆盖或撤回墓碑记录。"
                    }
                } else {
                    div { style: "display: flex; flex-direction: column; gap: 6px;",
                        for log in audit_logs.iter().take(10) {
                            div {
                                key: "aud-{log.id}",
                                class: "ws-subtle",
                                style: "padding: 8px 11px; font-size: 12px;",
                                div { style: "display: flex; justify-content: space-between; align-items: center;",
                                    span {
                                        span { class: "pill pill-warning", "{log.action}" }
                                        " {log.summary}"
                                    }
                                    span { style: "color: var(--text-muted); font-size: 11px;", "{log.created_at}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 挂载于课题项目与写作稿件详情抽屉内的本地/R2 共享附件面板
#[component]
pub fn EntityAttachmentsPanel(
    entity_type: String,
    entity_id: String,
    visibility: Visibility,
) -> Element {
    let mut store = use_context::<AppStore>();
    let _rev = *store.revision.read();
    let paths_rc = store.paths.read().clone();

    let mut file_path_input = use_signal(String::new);
    let mut quick_note_name = use_signal(String::new);
    let mut quick_note_body = use_signal(String::new);
    let mut show_quick_doc = use_signal(|| false);

    let attachments = store
        .db
        .read()
        .borrow()
        .list_entity_attachments(&paths_rc, &entity_type, &entity_id)
        .unwrap_or_default();

    let et_path = entity_type.clone();
    let eid_path = entity_id.clone();
    let et_note = entity_type.clone();
    let eid_note = entity_id.clone();

    rsx! {
        div { style: "margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--border-subtle);",
            div { style: "display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px;",
                div { style: "display: flex; align-items: center; gap: 6px;",
                    span { style: "font-size: 13px; font-weight: 600;", "📎 关联附件 ({attachments.len()})" }
                    if visibility.is_cloud_synced() {
                        span { class: "pill pill-purple", "R2 按需缓存同步" }
                    } else {
                        span { class: "pill pill-muted", "仅存本机不上云" }
                    }
                }
                button {
                    class: "ws-btn-ghost",
                    style: "font-size: 12px;",
                    onclick: move |_| {
                        let cur = *show_quick_doc.read();
                        show_quick_doc.set(!cur);
                    },
                    if *show_quick_doc.read() { "收起快速文本附件" } else { "+ 新建文本/备忘附件" }
                }
            }

            div { style: "display: flex; gap: 6px; margin-bottom: 8px;",
                input {
                    class: "ws-input",
                    style: "flex: 1;",
                    placeholder: "输入本机文件路径挂载附件（如 /Users/.../申报书定稿.pdf，≤25MB）",
                    value: "{file_path_input}",
                    oninput: move |e| file_path_input.set(e.value())
                }
                button {
                    class: "ws-btn-secondary",
                    style: "padding: 5px 11px; font-size: 12px;",
                    onclick: move |_| {
                        let raw = file_path_input.read().trim().to_string();
                        if raw.is_empty() {
                            store.show_toast("请输入本机文件路径");
                            return;
                        }
                        let p = PathBuf::from(&raw);
                        let paths_c = store.paths.read().clone();
                        let res = store.db.read().borrow().attach_local_file_path(
                            &paths_c,
                            &et_path,
                            &eid_path,
                            &p,
                            "document",
                        );
                        match res {
                            Ok(rec) => {
                                file_path_input.set(String::new());
                                store.bump();
                                if rec.visibility.is_cloud_synced() {
                                    store.show_toast(format!("已挂载共享附件「{}」并入队待同步至 R2", rec.file_name));
                                    store.trigger_sync_now(true);
                                } else {
                                    store.show_toast(format!("已保存纯本机私密附件「{}」", rec.file_name));
                                }
                            }
                            Err(e) => store.show_toast(e.to_string()),
                        }
                    },
                    "+ 挂载本地文件"
                }
            }

            if *show_quick_doc.read() {
                div { class: "ws-subtle", style: "padding: 10px; margin-bottom: 10px;",
                    input {
                        class: "ws-input",
                        style: "width: 100%; margin-bottom: 6px;",
                        placeholder: "附件文件名（如：外审修改说明提纲.md）",
                        value: "{quick_note_name}",
                        oninput: move |e| quick_note_name.set(e.value())
                    }
                    textarea {
                        class: "ws-textarea",
                        style: "width: 100%; margin-bottom: 6px;",
                        rows: "2",
                        placeholder: "输入附件文本内容...",
                        value: "{quick_note_body}",
                        oninput: move |e| quick_note_body.set(e.value())
                    }
                    div { style: "display: flex; justify-content: flex-end;",
                        button {
                            class: "ws-btn-primary",
                            style: "padding: 4px 11px; font-size: 12px;",
                            onclick: move |_| {
                                let nm = quick_note_name.read().trim().to_string();
                                let body = quick_note_body.read().clone();
                                let fname = if nm.is_empty() { "研究备忘附件.md".to_string() } else { nm };
                                let paths_c = store.paths.read().clone();
                                let res = store.db.read().borrow().attach_file_bytes(
                                    &paths_c,
                                    &et_note,
                                    &eid_note,
                                    &fname,
                                    "text/markdown; charset=utf-8",
                                    "memo",
                                    body.as_bytes(),
                                    None,
                                    None,
                                );
                                match res {
                                    Ok(rec) => {
                                        quick_note_name.set(String::new());
                                        quick_note_body.set(String::new());
                                        show_quick_doc.set(false);
                                        store.bump();
                                        store.show_toast(format!("已生成附件「{}」", rec.file_name));
                                        if rec.visibility.is_cloud_synced() {
                                            store.trigger_sync_now(true);
                                        }
                                    }
                                    Err(e) => store.show_toast(e.to_string()),
                                }
                            },
                            "保存附件"
                        }
                    }
                }
            }

            if !attachments.is_empty() {
                div { style: "display: flex; flex-direction: column; gap: 6px;",
                    for att in attachments {
                        {
                            let aid_dl = att.id.clone();
                            let aid_del = att.id.clone();
                            let open_p = att.storage_path.clone();
                            let is_cached = att.is_cached_locally;
                            rsx! {
                                div {
                                    key: "eatt-{att.id}",
                                    class: "ws-subtle",
                                    style: "padding: 7px 10px; display: flex; justify-content: space-between; align-items: center; gap: 8px; font-size: 12px;",
                                    div { style: "min-width: 0;",
                                        strong { "{att.file_name}" }
                                        span { style: "color: var(--text-muted); margin-left: 6px;",
                                            "({format_bytes(att.file_size)})"
                                        }
                                    }
                                    div { style: "display: flex; gap: 5px; align-items: center; flex-shrink: 0;",
                                        if is_cached {
                                            button {
                                                class: "ws-btn-secondary",
                                                style: "padding: 2px 8px; font-size: 11.5px;",
                                                onclick: move |_| {
                                                    let _ = open::that_detached(&open_p);
                                                },
                                                "打开"
                                            }
                                        } else {
                                            button {
                                                class: "ws-btn-primary",
                                                style: "padding: 3px 8px; font-size: 11.5px;",
                                                onclick: move |_| {
                                                    let client = store.sync_client.read().clone();
                                                    let db_rc = store.db.read().clone();
                                                    let paths_c = store.paths.read().clone();
                                                    let aid = aid_dl.clone();
                                                    let mut st = store;
                                                    spawn(async move {
                                                        match client.download_and_cache_attachment(&db_rc, &paths_c, &aid).await {
                                                            Ok(rec) => {
                                                                st.bump();
                                                                st.show_toast(format!("已从 R2 缓存：{}", rec.file_name));
                                                            }
                                                            Err(e) => st.show_toast(e.to_string()),
                                                        }
                                                    });
                                                },
                                                "☁️ R2 缓存"
                                            }
                                        }
                                        button {
                                            class: "ws-btn-ghost",
                                            style: "color: var(--danger); padding: 2px 6px;",
                                            onclick: move |_| {
                                                let paths_c = store.paths.read().clone();
                                                if store.db.read().borrow().soft_delete_attachment(&paths_c, &aid_del).is_ok() {
                                                    store.bump();
                                                    store.show_toast("已移除附件");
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

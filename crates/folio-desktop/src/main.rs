mod icons;
mod state;
mod styles;
mod views;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use dioxus::desktop::trayicon::menu::{Menu, MenuItem, PredefinedMenuItem};
use dioxus::desktop::trayicon::{init_tray_icon, Icon};
use dioxus::desktop::{use_tray_menu_event_handler, Config, LogicalSize, WindowBuilder};
use dioxus::prelude::*;
use folio_core::{filter_journals, JournalFilter, NavRoute, SyncBadgeKind, ThemeMode};
use folio_db::FolioDb;
use folio_mcp::{
    all_folio_mcp_tools, run_stdio_mcp_server, send_desktop_notification,
    start_http_loopback_mcp_server,
};
use folio_sync_client::FolioSyncClient;

use crate::icons::{BrandMark, NavIcon};
use crate::state::AppStore;
use crate::views::achievements::AchievementsView;
use crate::views::cmdk::CmdKModal;
use crate::views::feeds::FeedsView;
use crate::views::governance::{SettingsView, TrashView};
use crate::views::groups::GroupsView;
use crate::views::ideas::IdeasView;
use crate::views::journals::JournalsView;
use crate::views::ledger::LedgerView;
use crate::views::meetings::MeetingsView;
use crate::views::projects::ProjectsView;
use crate::views::teaching::TeachingView;
use crate::views::workbench::WorkbenchView;
use crate::views::writings::WritingsView;

static CLI_DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
static CLI_MCP_PORT: OnceLock<u16> = OnceLock::new();

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data_dir: Option<PathBuf> = None;
    let mut import_bundle_path: Option<PathBuf> = None;
    let mut set_profile_arg: Option<(String, String)> = None;
    let mut create_group_arg: Option<(String, String)> = None;
    let mut join_group_arg: Option<(String, String)> = None;
    let mut sync_now = false;
    let mut self_check = false;
    let mut mcp_stdio = false;
    let mut mcp_port: u16 = 3080;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                if let Some(p) = args.next() {
                    data_dir = Some(PathBuf::from(p));
                }
            }
            "--import-ledger" => {
                if let Some(p) = args.next() {
                    import_bundle_path = Some(PathBuf::from(p));
                }
            }
            "--set-profile" => {
                if let Some(spec) = args.next() {
                    let (name, role) = spec
                        .split_once(':')
                        .map(|(n, r)| (n.to_string(), r.to_string()))
                        .unwrap_or((spec, "faculty".to_string()));
                    set_profile_arg = Some((name, role));
                }
            }
            "--create-group" => {
                if let (Some(url), Some(gname)) = (args.next(), args.next()) {
                    create_group_arg = Some((url, gname));
                }
            }
            "--join-group" => {
                if let (Some(url), Some(code)) = (args.next(), args.next()) {
                    join_group_arg = Some((url, code));
                }
            }
            "--sync-now" => {
                sync_now = true;
            }
            "--self-check" => {
                self_check = true;
            }
            "--mcp-stdio" => {
                mcp_stdio = true;
            }
            "--mcp-port" => {
                if let Some(p) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                    mcp_port = p;
                }
            }
            "--help" | "-h" => {
                println!(
                    "Folio Desktop (Pure Rust + Dioxus + SQLite + Cloudflare D1/R2 Sync + rmcp MCP Server)\n\
                     用法: folio-desktop [--data-dir <PATH>] [--import-ledger <JSON_PATH>]\n\
                                         [--set-profile <NAME:faculty|student>]\n\
                                         [--create-group <WORKER_URL> <GROUP_NAME>]\n\
                                         [--join-group <WORKER_URL> <INVITE_CODE>]\n\
                                         [--sync-now] [--self-check]\n\
                                         [--mcp-stdio] [--mcp-port <PORT>]"
                );
                return;
            }
            _ => {}
        }
    }

    // 独立无界面 MCP stdio 模式（供 Claude Code / Cursor 直接唤起，stdout 严格仅输出 JSON-RPC 帧）
    if mcp_stdio {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime for mcp-stdio");
        if let Err(err) = rt.block_on(run_stdio_mcp_server(data_dir)) {
            eprintln!("folio-mcp stdio error: {err}");
            std::process::exit(1);
        }
        return;
    }

    if set_profile_arg.is_some()
        || import_bundle_path.is_some()
        || create_group_arg.is_some()
        || join_group_arg.is_some()
        || sync_now
    {
        let (mut db, paths) = FolioDb::open_with_paths(data_dir.clone()).expect("open FolioDb");
        if let Some((name, role)) = set_profile_arg {
            let cur = db.scholar_profile().expect("scholar profile");
            db.update_scholar_profile(
                &name,
                &role,
                &cur.title,
                &cur.education,
                &cur.affiliation,
                &cur.research_interests,
            )
            .expect("update scholar profile");
        }
        if let Some(bundle_file) = import_bundle_path {
            let rep = db
                .import_ledger_bundle_file(&bundle_file, true)
                .expect("import ledger bundle");
            if self_check && create_group_arg.is_none() && join_group_arg.is_none() && !sync_now {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                return;
            }
        }
        if create_group_arg.is_some() || join_group_arg.is_some() || sync_now {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build tokio runtime");
            let db_cell = RefCell::new(db);
            let client = FolioSyncClient::default();
            rt.block_on(async {
                if let Some((url, gname)) = create_group_arg {
                    client
                        .create_group_and_persist(&db_cell, &url, &gname, "", "", "")
                        .await
                        .expect("create cloud group");
                }
                if let Some((url, code)) = join_group_arg {
                    client
                        .join_group_and_persist(&db_cell, &paths, &url, &code)
                        .await
                        .expect("join cloud group");
                }
                if sync_now {
                    for res in client.sync_all_connected_groups(&db_cell, &paths).await {
                        res.expect("sync connected group");
                    }
                }
            });
        }
    }

    if self_check {
        run_headless_self_check(data_dir);
        return;
    }

    let _ = CLI_DATA_DIR.set(data_dir);
    let _ = CLI_MCP_PORT.set(mcp_port);

    let window = WindowBuilder::new()
        .with_title("Folio · 人文社科科研工作台")
        .with_inner_size(LogicalSize::new(1380.0, 880.0))
        .with_min_inner_size(LogicalSize::new(980.0, 640.0));

    let head = format!(
        r#"<meta charset="utf-8"><style>{}</style>"#,
        styles::APP_CSS
    );

    LaunchBuilder::desktop()
        .with_cfg(Config::new().with_window(window).with_custom_head(head))
        .launch(app);
}

fn run_headless_self_check(override_dir: Option<PathBuf>) {
    let (db, paths) = FolioDb::open_with_paths(override_dir).expect("open FolioDb");
    let journals = db.list_journals().expect("list journals");
    let rep = filter_journals(
        &journals,
        &JournalFilter {
            selected_indexes: vec!["校定目录".to_string()],
            ..Default::default()
        },
    );
    let groups = db.list_research_groups().unwrap_or_default();
    let invitations = groups
        .first()
        .and_then(|g| db.list_group_invitations(&g.id).ok())
        .unwrap_or_default();
    let summary = serde_json::json!({
        "status": "ok",
        "db_path": paths.db_path.display().to_string(),
        "cloud_actor_id": db.cloud_actor_id(),
        "rep_2025_journals": rep.len(),
        "total_journals": journals.len(),
        "mcp_tools_count": all_folio_mcp_tools().len(),
        "theme": db.theme_mode().expect("theme").as_str(),
        "projects": db.list_projects().expect("projects").len(),
        "writings": db.list_writings().expect("writings").len(),
        "achievements": db.list_achievements().expect("achievements").len(),
        "meetings": db.list_meetings().unwrap_or_default().len(),
        "courses": db.list_courses(None).unwrap_or_default().len(),
        "students": db.list_students().unwrap_or_default().len(),
        "feed_sources": db.list_feed_sources().unwrap_or_default().len(),
        "zotero_links": db.list_zotero_links(None, None).unwrap_or_default().len(),
        "todos": db.list_todos(true).expect("todos").len(),
        "ideas": db.list_ideas().expect("ideas").len(),
        "groups": groups.len(),
        "invitations": invitations,
        "pending_mcp_actions": db.count_pending_mcp_actions().unwrap_or(0),
        "outbox_pending": db.count_sync_outbox().unwrap_or(0),
    });
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
}

/// 生成 32x32 学术紫底暖白 F 字样的原生菜单栏/托盘图标（零外部图片依赖）
fn build_brand_tray_icon() -> Option<Icon> {
    let w = 32usize;
    let h = 32usize;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let in_box = (3..29).contains(&x) && (3..29).contains(&y);
            if !in_box {
                continue;
            }
            // 圆角裁剪
            let dx = if x < 7 { 7 - x } else { x.saturating_sub(24) };
            let dy = if y < 7 { 7 - y } else { y.saturating_sub(24) };
            if dx * dx + dy * dy > 16 {
                continue;
            }
            let is_f = ((10..14).contains(&x) && (8..24).contains(&y))
                || ((10..22).contains(&x) && (8..12).contains(&y))
                || ((10..20).contains(&x) && (15..18).contains(&y));
            let idx = (y * w + x) * 4;
            if is_f {
                rgba[idx] = 250;
                rgba[idx + 1] = 248;
                rgba[idx + 2] = 245;
                rgba[idx + 3] = 255;
            } else {
                rgba[idx] = 91;
                rgba[idx + 1] = 75;
                rgba[idx + 2] = 138;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, w as u32, h as u32).ok()
}

fn app() -> Element {
    let override_dir = CLI_DATA_DIR.get().cloned().flatten();
    let mcp_port = CLI_MCP_PORT.get().copied().unwrap_or(3080);

    let (initial_db, initial_paths, initial_sync_client, initial_theme) = use_hook({
        let dir = override_dir.clone();
        move || {
            let (db, paths) =
                FolioDb::open_with_paths(dir).expect("初始化本地 Folio SQLite 数据库失败");
            let theme = db.theme_mode().unwrap_or(ThemeMode::Light);
            let client = FolioSyncClient::default();
            (
                Rc::new(RefCell::new(db)),
                Rc::new(paths),
                Rc::new(client),
                theme,
            )
        }
    });

    // 初始化 macOS 菜单栏 / Windows 系统托盘快捷菜单
    use_hook(|| {
        if std::env::var("FOLIO_NO_TRAY").as_deref() == Ok("1") {
            return;
        }
        let menu = Menu::new();
        let item_dash = MenuItem::with_id("tray_dashboard", "打开今日工作台", true, None);
        let item_mtg = MenuItem::with_id("tray_meetings", "会议与组会纪要", true, None);
        let item_sync = MenuItem::with_id("tray_sync", "立即同步云端课题组", true, None);
        let item_mcp = MenuItem::with_id("tray_mcp", "MCP 高危操作审批中心", true, None);
        let sep = PredefinedMenuItem::separator();
        let quit = PredefinedMenuItem::quit(Some("退出 Folio 工作台"));
        let _ = menu.append_items(&[&item_dash, &item_mtg, &item_sync, &item_mcp, &sep, &quit]);
        let _ = init_tray_icon(menu, build_brand_tray_icon());
    });

    let db_sig = use_signal(|| initial_db);
    let paths_sig = use_signal(|| initial_paths);
    let sync_client_sig = use_signal(|| initial_sync_client);
    let syncing_sig = use_signal(|| false);
    let theme_sig = use_signal(|| initial_theme);
    let route_sig = use_signal(|| NavRoute::Dashboard);
    let cmdk_sig = use_signal(|| false);
    let journal_jump_sig = use_signal(|| Option::<String>::None);
    let ideas_jump_sig = use_signal(|| Option::<String>::None);
    let entity_jump_sig = use_signal(|| Option::<String>::None);
    let rev_sig = use_signal(|| 0u64);
    let toast_sig = use_signal(|| Option::<String>::None);
    let mut mcp_port_live = use_signal(|| Option::<u16>::None);

    let mut store = use_context_provider(|| AppStore {
        db: db_sig,
        paths: paths_sig,
        sync_client: sync_client_sig,
        is_syncing: syncing_sig,
        theme: theme_sig,
        route: route_sig,
        cmdk_open: cmdk_sig,
        journal_jump_query: journal_jump_sig,
        ideas_jump_tab: ideas_jump_sig,
        entity_jump_id: entity_jump_sig,
        revision: rev_sig,
        toast: toast_sig,
    });

    // 绑定系统托盘菜单点击事件
    use_tray_menu_event_handler(move |event| {
        let mut st = store;
        match event.id.0.as_str() {
            "tray_dashboard" => {
                st.navigate(NavRoute::Dashboard);
                let win = dioxus::desktop::window();
                win.set_visible(true);
                win.set_focus();
            }
            "tray_meetings" => {
                st.navigate(NavRoute::Meetings);
                let win = dioxus::desktop::window();
                win.set_visible(true);
                win.set_focus();
            }
            "tray_sync" => {
                st.trigger_sync_now(false);
            }
            "tray_mcp" => {
                st.navigate(NavRoute::Settings);
                let win = dioxus::desktop::window();
                win.set_visible(true);
                win.set_focus();
            }
            _ => {}
        }
    });

    // 启动桌面端运行期内嵌 HTTP Loopback MCP Server (127.0.0.1:3080/api/mcp)
    use_future({
        let dir = override_dir.clone();
        move || {
            let dir_inner = dir.clone();
            async move {
                if mcp_port == 0 {
                    return;
                }
                let bind = format!("127.0.0.1:{mcp_port}");
                if let Ok(handle) = start_http_loopback_mcp_server(dir_inner, &bind).await {
                    mcp_port_live.set(Some(handle.addr.port()));
                    // 保持 Loopback 句柄在应用生命周期内常驻
                    let _keep = handle;
                    std::future::pending::<()>().await;
                }
            }
        }
    });

    // 跨进程 SQLite WAL 变更监听器：每 2 秒轮询 PRAGMA data_version，实时感知外部 `--mcp-stdio` 或 HTTP Loopback 写入
    use_future(move || async move {
        let mut st = store;
        let (mut last_ver, mut last_pending) = {
            let db_rc = st.db.read();
            let db = db_rc.borrow();
            (
                db.sqlite_data_version(),
                db.count_pending_mcp_actions().unwrap_or(0),
            )
        };
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let (cur_ver, cur_pending, outbox_len) = {
                let db_rc = st.db.read();
                let db = db_rc.borrow();
                (
                    db.sqlite_data_version(),
                    db.count_pending_mcp_actions().unwrap_or(0),
                    db.count_sync_outbox().unwrap_or(0),
                )
            };
            if cur_ver != last_ver {
                last_ver = cur_ver;
                st.bump();
                if cur_pending > last_pending {
                    st.show_toast(format!(
                        "⚠️ 拦截到新的高危 MCP 操作（当前待审批 {cur_pending} 项），请点击顶栏审批"
                    ));
                }
                last_pending = cur_pending;
                if outbox_len > 0 {
                    st.trigger_sync_now(true);
                }
            }
        }
    });

    // 本地定时到期提醒调度器：扫描近期待办、退修红线与会议提醒并推送系统原生通知
    use_future(move || async move {
        let st = store;
        tokio::time::sleep(Duration::from_secs(4)).await;
        loop {
            let alerts = {
                let today = AppStore::today_ymd();
                let db_rc = st.db.read();
                let db = db_rc.borrow();
                db.scan_due_deadline_alerts(&today, true)
                    .unwrap_or_default()
            };
            for al in alerts.into_iter().take(3) {
                let prefix = if al.days_left < 0 {
                    format!("已逾期 {} 天", -al.days_left)
                } else if al.days_left == 0 {
                    "今日截止".to_string()
                } else {
                    format!("距截止剩 {} 天", al.days_left)
                };
                send_desktop_notification(
                    &format!("Folio {}提醒 · {}", al.module_zh, prefix),
                    &format!("{}（截止日期：{}）", al.title, al.due_date),
                );
            }
            tokio::time::sleep(Duration::from_secs(900)).await;
        }
    });

    // 启动时同步已持久化的深浅色主题，并注册全局 ⌘K / Ctrl+K / Escape 快捷键监听
    use_future(move || async move {
        let init_theme = *store.theme.read();
        if init_theme == ThemeMode::Dark {
            let _ =
                document::eval(r#"document.documentElement.setAttribute("data-theme", "dark");"#);
        } else {
            let _ = document::eval(r#"document.documentElement.removeAttribute("data-theme");"#);
        }

        let mut eval = document::eval(
            r#"
            if (!window.__folioGlobalKeysBound) {
                window.__folioGlobalKeysBound = true;
                window.addEventListener("keydown", (e) => {
                    if ((e.metaKey || e.ctrlKey) && e.key && e.key.toLowerCase() === "k") {
                        e.preventDefault();
                        dioxus.send("toggle_cmdk");
                    } else if (e.key === "Escape") {
                        dioxus.send("escape");
                    }
                });
            }
            await new Promise(() => {});
            "#,
        );

        while let Ok(msg) = eval.recv::<String>().await {
            match msg.as_str() {
                "toggle_cmdk" => {
                    let cur = *store.cmdk_open.read();
                    store.cmdk_open.set(!cur);
                }
                "escape" if *store.cmdk_open.read() => {
                    store.cmdk_open.set(false);
                }
                _ => {}
            }
        }
    });

    // 后台低配额游标增量定时同步器（启动 1.5 秒首轮拉取，之后每 30 秒静默增量同步，断网自动退避）
    use_future(move || async move {
        let mut st = store;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        st.trigger_sync_now(true);
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            st.trigger_sync_now(true);
        }
    });

    let _rev = *store.revision.read();
    let syncing = *store.is_syncing.read();
    let cur_route = *store.route.read();
    let cur_theme = *store.theme.read();
    let (scholar, sync_summary, pending_mcp_count) = {
        let db_rc = store.db.read();
        let db = db_rc.borrow();
        (
            db.scholar_profile().expect("read scholar profile"),
            db.sync_status_summary(syncing).unwrap_or_default(),
            db.count_pending_mcp_actions().unwrap_or(0),
        )
    };
    let toast_msg = store.toast.read().clone();
    let live_mcp_port = *mcp_port_live.read();

    let (dot_color, top_pill_cls) = match sync_summary.badge {
        SyncBadgeKind::Standalone => ("var(--success)", "pill pill-muted"),
        SyncBadgeKind::Synced => ("var(--success)", "pill pill-success"),
        SyncBadgeKind::Pending | SyncBadgeKind::Syncing => ("var(--brand)", "pill pill-purple"),
        SyncBadgeKind::OfflineRetry => ("var(--danger)", "pill pill-warning"),
    };

    rsx! {
        div {
            class: "folio-root",
            "data-theme": if cur_theme == ThemeMode::Dark { "dark" } else { "light" },

            // 左侧 WorkspaceShell 导航栏（完整呈现全部 13 个核心与外围模块）
            aside { class: "folio-sidebar",
                div { class: "folio-brand-header",
                    div { class: "folio-brand-left",
                        BrandMark { size: 36 }
                        div {
                            div { class: "folio-brand-title-row",
                                span { class: "folio-brand-title", "Folio" }
                                span { class: "folio-version-pill", "v0.1.0-rs" }
                            }
                            div { class: "folio-brand-sub", "人文社科工作台" }
                        }
                    }
                    button {
                        class: "icon-btn",
                        title: "切换深浅色主题（自动持久化）",
                        onclick: move |_| store.toggle_theme(),
                        if cur_theme == ThemeMode::Dark { "☀️" } else { "🌙" }
                    }
                }

                // Cmd+K 全局检索入口
                div { class: "folio-cmdk-wrap",
                    button {
                        class: "folio-cmdk-trigger",
                        onclick: move |_| store.cmdk_open.set(true),
                        span { "⌕ 全局检索项目/期刊/待办" }
                        span { class: "kbd-tag", "⌘K" }
                    }
                }

                // 双分组 13 项导航列表
                nav { class: "folio-nav-scroll",
                    div { class: "folio-nav-section-label", "核心模块" }
                    for item in NavRoute::PRIMARY_GROUP {
                        {
                            let r = *item;
                            let is_active = cur_route == r;
                            rsx! {
                                button {
                                    key: "nav-{r.label_zh()}",
                                    class: if is_active { "folio-nav-btn active" } else { "folio-nav-btn" },
                                    onclick: move |_| store.navigate(r),
                                    span { class: "folio-nav-btn-left",
                                        NavIcon { route: r }
                                        span { "{r.label_zh()}" }
                                    }
                                    if let Some(m) = r.milestone_badge() {
                                        span { class: "nav-stage-tag", "{m}" }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "folio-nav-section-label", style: "margin-top: 12px;", "学术底座与治理" }
                    for item in NavRoute::GOVERNANCE_GROUP {
                        {
                            let r = *item;
                            let is_active = cur_route == r;
                            rsx! {
                                button {
                                    key: "nav-{r.label_zh()}",
                                    class: if is_active { "folio-nav-btn active" } else { "folio-nav-btn" },
                                    onclick: move |_| store.navigate(r),
                                    span { class: "folio-nav-btn-left",
                                        NavIcon { route: r }
                                        span { "{r.label_zh()}" }
                                    }
                                    if r == NavRoute::Settings && pending_mcp_count > 0 {
                                        span { class: "pill pill-official", "{pending_mcp_count}" }
                                    } else if let Some(m) = r.milestone_badge() {
                                        span { class: "nav-stage-tag", "{m}" }
                                    }
                                }
                            }
                        }
                    }
                }

                // 底部本地学者身份栏
                div {
                    class: "folio-scholar-footer",
                    style: "cursor: pointer;",
                    onclick: move |_| store.navigate(NavRoute::Settings),
                    div { style: "min-width: 0;",
                        div { class: "scholar-name-row",
                            span { style: "overflow: hidden; text-overflow: ellipsis; white-space: nowrap;", "{scholar.name}" }
                            span { class: "pill pill-internal", "{scholar.role_label_zh()}" }
                        }
                        div { class: "scholar-meta",
                            "{scholar.affiliation}"
                            if !scholar.title.is_empty() { " · {scholar.title}" }
                        }
                    }
                    span { style: "font-size: 11px; color: {dot_color};", "● {sync_summary.badge.label_zh()}" }
                }
            }

            // 主内容区（含顶栏课题组云协同状态指示灯条 + MCP 高危操作审批红色微标）
            main { class: "folio-main",
                div {
                    style: "display: flex; justify-content: space-between; align-items: center; padding: 8px 28px; border-bottom: 1px solid var(--border-subtle); background: var(--bg-surface); font-size: 12px; gap: 10px;",
                    div { style: "display: flex; align-items: center; gap: 10px; flex-wrap: wrap;",
                        span { style: "color: {dot_color}; font-weight: 600;", "●" }
                        span { class: "{top_pill_cls}", "{sync_summary.badge.label_zh()}" }
                        if sync_summary.group_count > 0 {
                            span { style: "color: var(--text-muted);",
                                "已连接 {sync_summary.group_count} 个课题组 · 本地待推队列 {sync_summary.pending_outbox_count} 帧"
                            }
                        } else {
                            span { style: "color: var(--text-muted);",
                                "单机离线优先模式 · 私密记录 100% 留存本机"
                            }
                        }
                        if let Some(p) = live_mcp_port {
                            span {
                                class: "pill pill-muted",
                                style: "font-family: ui-monospace, monospace;",
                                title: "本地 Streamable HTTP MCP Loopback 端点运行中",
                                "MCP 127.0.0.1:{p}"
                            }
                        }
                    }
                    div { style: "display: flex; align-items: center; gap: 8px; flex-shrink: 0;",
                        if pending_mcp_count > 0 {
                            button {
                                class: "pill pill-official",
                                style: "cursor: pointer; border: 1px solid var(--danger); padding: 4px 10px; font-weight: 600;",
                                onclick: move |_| store.navigate(NavRoute::Settings),
                                "⚠️ MCP 待审批 {pending_mcp_count} 项"
                            }
                        }
                        if sync_summary.group_count > 0 {
                            button {
                                class: "ws-btn-secondary",
                                style: "padding: 3px 10px; font-size: 11.5px;",
                                disabled: syncing,
                                onclick: move |_| store.trigger_sync_now(false),
                                if syncing { "↻ 同步中..." } else { "⇄ 立即同步" }
                            }
                        }
                        button {
                            class: "ws-btn-ghost",
                            style: "padding: 3px 9px; font-size: 11.5px;",
                            onclick: move |_| store.navigate(NavRoute::Groups),
                            "☁️ 课题组协同管理"
                        }
                    }
                }

                div { class: "folio-container",
                    match cur_route {
                        NavRoute::Dashboard => rsx! { WorkbenchView {} },
                        NavRoute::Ledger => rsx! { LedgerView {} },
                        NavRoute::Writings => rsx! { WritingsView {} },
                        NavRoute::Projects => rsx! { ProjectsView {} },
                        NavRoute::Achievements => rsx! { AchievementsView {} },
                        NavRoute::Meetings => rsx! { MeetingsView {} },
                        NavRoute::Teaching => rsx! { TeachingView {} },
                        NavRoute::Feeds => rsx! { FeedsView {} },
                        NavRoute::Journals => rsx! { JournalsView {} },
                        NavRoute::Ideas => rsx! { IdeasView {} },
                        NavRoute::Groups => rsx! { GroupsView {} },
                        NavRoute::Trash => rsx! { TrashView {} },
                        NavRoute::Settings => rsx! { SettingsView {} },
                    }
                }
            }

            // 全局 Cmd+K 搜索浮层
            CmdKModal {}

            // 底部轻量反馈条
            if let Some(msg) = toast_msg {
                div { class: "toast-banner",
                    span { "{msg}" }
                    button {
                        class: "ws-btn-ghost",
                        onclick: move |_| store.toast.set(None),
                        "×"
                    }
                }
            }
        }
    }
}

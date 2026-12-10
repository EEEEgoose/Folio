use std::cell::RefCell;
use std::rc::Rc;

use chrono::Local;
use dioxus::prelude::*;
use folio_core::{NavRoute, ThemeMode};
use folio_db::{FolioDb, FolioPaths};
use folio_sync_client::FolioSyncClient;

#[derive(Clone, Copy)]
pub struct AppStore {
    pub db: Signal<Rc<RefCell<FolioDb>>>,
    pub paths: Signal<Rc<FolioPaths>>,
    pub sync_client: Signal<Rc<FolioSyncClient>>,
    pub is_syncing: Signal<bool>,
    pub theme: Signal<ThemeMode>,
    pub route: Signal<NavRoute>,
    pub cmdk_open: Signal<bool>,
    pub journal_jump_query: Signal<Option<String>>,
    pub ideas_jump_tab: Signal<Option<String>>,
    pub entity_jump_id: Signal<Option<String>>,
    pub revision: Signal<u64>,
    pub toast: Signal<Option<String>>,
}

impl AppStore {
    pub fn today_ymd() -> String {
        Local::now().format("%Y-%m-%d").to_string()
    }

    pub fn bump(&mut self) {
        let next = (*self.revision.read()).wrapping_add(1);
        self.revision.set(next);
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast.set(Some(msg.into()));
    }

    pub fn toggle_theme(&mut self) {
        let next = (*self.theme.read()).toggle();
        let res = self.db.read().borrow().set_theme_mode(next);
        if let Err(e) = res {
            self.show_toast(format!("保存主题失败: {e}"));
            return;
        }
        self.theme.set(next);
        let js = match next {
            ThemeMode::Dark => r#"document.documentElement.setAttribute("data-theme", "dark");"#,
            ThemeMode::Light => r#"document.documentElement.removeAttribute("data-theme");"#,
        };
        let _ = document::eval(js);
    }

    pub fn navigate(&mut self, target: NavRoute) {
        self.route.set(target);
        self.cmdk_open.set(false);
    }

    /// 触发全部已连接课题组的非阻塞双向增量同步（R2 附件上传 + Outbox Push + 游标 Pull）
    pub fn trigger_sync_now(&mut self, silent: bool) {
        if *self.is_syncing.read() {
            return;
        }
        let has_connected = {
            let db_rc = self.db.read();
            let db = db_rc.borrow();
            db.list_research_groups()
                .map(|gs| gs.iter().any(|g| g.has_device_token && ( !silent || g.auto_sync_enabled )))
                .unwrap_or(false)
        };
        if !has_connected {
            if !silent {
                self.show_toast("当前尚未连接云端课题组，可前往「课题组协作」创建或通过邀请码加入");
            }
            return;
        }

        self.is_syncing.set(true);
        let client = self.sync_client.read().clone();
        let db_rc = self.db.read().clone();
        let paths_rc = self.paths.read().clone();
        let mut store = *self;

        spawn(async move {
            let results = client.sync_all_connected_groups(&db_rc, &paths_rc).await;
            store.is_syncing.set(false);

            let mut pushed = 0usize;
            let mut pulled = 0usize;
            let mut r2_up = 0usize;
            let mut revoked = 0usize;
            let mut first_err: Option<String> = None;

            for res in results {
                match res {
                    Ok(rep) => {
                        pushed += rep.pushed_count;
                        pulled += rep.pulled_entries_count;
                        r2_up += rep.r2_uploaded_count;
                        revoked += rep.revoked_count;
                    }
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e.to_string());
                        }
                    }
                }
            }

            store.bump();
            if let Some(err) = first_err {
                if !silent {
                    store.show_toast(format!("离线积压待重连：{err}"));
                }
            } else if !silent || pushed > 0 || pulled > 0 || r2_up > 0 || revoked > 0 {
                store.show_toast(format!(
                    "云协同完成：推送 {pushed} 帧 · 拉取 {pulled} 帧 · R2 附件 {r2_up} 项"
                ));
            }
        });
    }
}

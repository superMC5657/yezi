//! 同一窗口内所有 Star 入口共用请求状态。Core 负责 GitHub 读写与会话校验；
//! 这里只保存当前会话的 UI 回执。关闭某个弹窗不会撤销已经发出的操作。
use super::*;
use yezi_core::services::RepositoryStar;

#[derive(Default, Clone, Copy)]
pub(crate) struct StarStatus {
    pub starred: Option<bool>,
    pub stars: Option<u64>,
    pub pending: bool,
    pub unavailable: bool,
}

#[derive(Default)]
pub(super) struct Stars {
    next: u64,
    statuses: HashMap<String, StarStatus>,
    requests: HashMap<String, u64>,
}

impl Stars {
    pub(super) fn reset(&mut self) {
        self.statuses.clear();
        self.requests.clear();
    }

    fn begin(&mut self, key: &str) -> Option<u64> {
        if self.requests.contains_key(key) {
            return None;
        }
        self.next = self.next.wrapping_add(1);
        self.requests.insert(key.to_owned(), self.next);
        self.statuses.entry(key.to_owned()).or_default().pending = true;
        Some(self.next)
    }

    fn finish(&mut self, key: &str, ticket: u64, receipt: Option<&RepositoryStar>) -> bool {
        if self.requests.get(key) != Some(&ticket) {
            return false;
        }
        self.requests.remove(key);
        let status = self.statuses.entry(key.to_owned()).or_default();
        status.pending = false;
        status.unavailable = receipt.is_none() && status.starred.is_none();
        if let Some(snapshot) = receipt {
            status.starred = Some(snapshot.starred);
            status.stars = snapshot.stars.or(status.stars);
        }
        true
    }
}

impl AppStore {
    pub(crate) fn repository_star(&self, id: &str) -> StarStatus {
        self.repository_stars
            .statuses
            .get(&canonical_lookup_id(id))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn request_repository_star(
        &mut self,
        id: &str,
        desired: Option<bool>,
        cx: &mut Context<Self>,
        on_complete: impl FnOnce(&mut App) + 'static,
    ) -> bool {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return false;
        };
        let Some(login) = self.library.active_login().map(str::to_owned) else {
            return false;
        };
        let key = canonical_lookup_id(id);
        let Some(ticket) = self.repository_stars.begin(&key) else {
            return false;
        };
        let core = Arc::clone(&global.core);
        let target = id.to_owned();
        cx.notify();
        crate::app_runtime::spawn_core(
            cx,
            async move { core.oauth().repository_star(&target, desired).await },
            move |store, res, cx| {
                if store.library.active_login() != Some(login.as_str())
                    || !store
                        .repository_stars
                        .finish(&key, ticket, res.as_ref().ok())
                {
                    return;
                }
                on_complete(cx);
                match res {
                    Ok(state) => {
                        cx.emit(AppEvent::RepositoryStar {
                            app_id: key,
                            starred: state.starred,
                            stars: state.stars,
                        });
                        if let Some(msg) = state.warning {
                            store.emit_toast(msg, NoticeTone::Warning, cx);
                        }
                    }
                    Err(err) if desired.is_some() => {
                        let msg = crate::i18n::t_args(
                            crate::i18n::Locale::current(cx),
                            "detail.star.failed",
                            &[("error", &err.to_string())],
                        );
                        store.emit_toast(msg, NoticeTone::Error, cx);
                    }
                    Err(_) => {}
                }
                cx.notify();
            },
        )
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopened_detail_joins_a_plaza_write_and_failed_reads_do_not_invent_state() {
        let mut stars = Stars::default();
        let key = "maker/tool";
        let write = stars.begin(key).unwrap();
        assert!(stars.begin(key).is_none());
        let snapshot = RepositoryStar {
            starred: true,
            stars: Some(41),
            in_list: false,
            warning: None,
        };
        assert!(stars.finish(key, write, Some(&snapshot)));
        let read = stars.begin(key).unwrap();
        assert!(stars.finish(key, read, None));
        assert_eq!(stars.statuses[key].starred, Some(true));
        assert_eq!(stars.statuses[key].stars, Some(41));
        let old = stars.begin(key).unwrap();
        stars.reset();
        let new = stars.begin(key).unwrap();
        assert!(!stars.finish(key, old, Some(&snapshot)));
        assert!(stars.statuses[key].pending);
        assert!(stars.finish(key, new, None));
        assert!(stars.statuses[key].unavailable);
        assert_eq!(stars.statuses[key].starred, None);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn detail_header_tracks_the_same_pending_receipt_after_escape_and_reopen(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::modals::ModalHost;
        use gpui::{px, size, VisualTestContext};
        use gpui_component::Root;
        use yezi_core::oauth::OAuthUser;
        let (store, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
                    cx.new(|cx| Root::new(host, window, cx))
                })
                .unwrap();
            (store, handle)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1200.), px(850.)));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        };
        let key = canonical_lookup_id("acme/demo");
        let open = |vcx: &mut VisualTestContext| {
            store.update(vcx, |s, cx| {
                s.open_modal(
                    OpenModal::AppDetail {
                        app_id: "Acme/Demo".into(),
                        force_refresh: false,
                    },
                    cx,
                );
            });
            draw(vcx);
        };
        let ticket = store.update(&mut vcx, |s, cx| {
            s.library.oauth_user = Some(OAuthUser {
                login: "tester".into(),
                avatar_url: String::new(),
                has_list_scope: false,
                has_org_scope: true,
                is_expired: false,
            });
            cx.notify();
            s.repository_stars.begin(&key).unwrap()
        });
        open(&mut vcx);
        assert!(vcx.debug_bounds("detail-star-true-false-0").is_some());
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        assert!(vcx.debug_bounds("detail-star-true-false-0").is_none());
        open(&mut vcx);
        assert!(vcx.debug_bounds("detail-star-true-false-0").is_some());
        store.update(&mut vcx, |s, cx| {
            let receipt = RepositoryStar {
                starred: true,
                stars: Some(41),
                in_list: false,
                warning: None,
            };
            assert!(s.repository_stars.finish(&key, ticket, Some(&receipt)));
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("detail-star-false-true-41").is_some());
    }
}

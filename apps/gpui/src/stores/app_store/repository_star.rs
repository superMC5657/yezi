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

struct Pending {
    ticket: u64,
    write: bool,
}

#[derive(Default)]
pub(super) struct Stars {
    next: u64,
    statuses: HashMap<String, StarStatus>,
    requests: HashMap<String, Pending>,
}

impl Stars {
    pub(super) fn reset(&mut self) {
        self.statuses.clear();
        self.requests.clear();
    }

    fn begin(&mut self, key: &str, write: bool) -> Option<u64> {
        if self.requests.contains_key(key) {
            return None;
        }
        self.next = self.next.wrapping_add(1);
        self.requests.insert(
            key.to_owned(),
            Pending {
                ticket: self.next,
                write,
            },
        );
        self.statuses.entry(key.to_owned()).or_default().pending = true;
        Some(self.next)
    }

    fn finish(&mut self, key: &str, ticket: u64, receipt: Option<&RepositoryStar>) -> bool {
        if self.requests.get(key).map(|r| r.ticket) != Some(ticket) {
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

    pub(crate) fn repository_star_watermark(&self) -> u64 {
        self.repository_stars.next
    }

    /// Core has checked the session and the feed has checked its generation and entry
    /// revision. Only an explicit viewer bit can restore a previously unknown action.
    pub(crate) fn accept_repository_star_pulse(
        &mut self,
        pulse: &yezi_core::launchpad::LaunchpadPulseItem,
        watermark: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = canonical_lookup_id(&pulse.id);
        if self.library.active_login().is_none() {
            return pulse.viewer_has_starred.is_none();
        }
        if let Some(request) = self.repository_stars.requests.get(&key) {
            if request.write || request.ticket > watermark || pulse.viewer_has_starred.is_none() {
                return false;
            }
            // The newer pulse resolves this read. Its eventual success or failure
            // can no longer settle this or any subsequent ticket.
            self.repository_stars.requests.remove(&key);
        }
        if pulse.viewer_has_starred.is_some() || pulse.stars.is_some() {
            let status = self.repository_stars.statuses.entry(key).or_default();
            if let Some(starred) = pulse.viewer_has_starred {
                status.pending = false;
                status.starred = Some(starred);
                status.unavailable = false;
            }
            status.stars = pulse.stars.or(status.stars);
            cx.notify();
        }
        true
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
        let Some(ticket) = self.repository_stars.begin(&key, desired.is_some()) else {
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
        let write = stars.begin(key, true).unwrap();
        assert!(stars.begin(key, false).is_none());
        let snapshot = RepositoryStar {
            starred: true,
            stars: Some(41),
            in_list: false,
            warning: None,
        };
        assert!(stars.finish(key, write, Some(&snapshot)));
        let read = stars.begin(key, false).unwrap();
        assert!(stars.finish(key, read, None));
        assert_eq!(stars.statuses[key].starred, Some(true));
        assert_eq!(stars.statuses[key].stars, Some(41));
        let old = stars.begin(key, false).unwrap();
        stars.reset();
        let new = stars.begin(key, false).unwrap();
        assert!(!stars.finish(key, old, Some(&snapshot)));
        assert!(stars.statuses[key].pending);
        assert!(stars.finish(key, new, None));
        assert!(stars.statuses[key].unavailable);
        assert_eq!(stars.statuses[key].starred, None);
    }

    #[gpui::test]
    fn plaza_refresh_recovers_unknown_star_and_supersedes_earlier_detail_state(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::views::launchpad::{tests::make_entry, LaunchpadView};
        use yezi_core::launchpad::{LaunchpadFeedResponse, LaunchpadPulseItem};
        use yezi_core::oauth::OAuthUser;

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        let view = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
        let id = "acme/demo";
        let key = canonical_lookup_id(id);
        let feed = LaunchpadFeedResponse {
            spotlight: vec![make_entry(id, true, &[])],
            items: vec![],
            discussions_repo: String::new(),
            submit_issue_url: String::new(),
            submit_web_url: String::new(),
            generated_at: None,
            cached_at: None,
            is_stale: false,
        };
        view.update(cx, |v, cx| v.set_test_feed(feed.clone(), cx));
        store.update(cx, |s, _| {
            s.library.oauth_user = Some(OAuthUser {
                login: "tester".into(),
                avatar_url: String::new(),
                has_list_scope: false,
                has_org_scope: true,
                is_expired: false,
            });
            let ticket = s.repository_stars.begin(&key, false).unwrap();
            assert!(s.repository_stars.finish(&key, ticket, None));
        });
        assert!(view.read_with(cx, |v, cx| v.star_busy(id, cx)));
        let pulse = |starred, count| LaunchpadPulseItem {
            id: "ACME/Demo".into(),
            discussion_repo: "yezi/discussions".into(),
            discussion_number: 5,
            discussion_node_id: None,
            discussion_upvotes: None,
            discussion_comments_count: None,
            comments_unavailable: false,
            viewer_has_upvoted: None,
            stars: Some(count),
            forks: None,
            latest_version: None,
            viewer_has_starred: starred,
        };
        let apply = |cx: &mut gpui::TestAppContext, gen, p| {
            view.update(cx, |v, cx| {
                let watermark = store.read(cx).repository_star_watermark();
                v.apply_discussion_pulse(gen, &[p], &HashMap::new(), watermark, cx)
            });
        };
        apply(cx, 1, pulse(None, 9));
        assert!(view.read_with(cx, |v, cx| v.star_busy(id, cx)));
        apply(cx, 1, pulse(Some(false), 10));
        assert!(!view.read_with(cx, |v, cx| v.star_busy(id, cx)));
        view.update(cx, |v, cx| v.set_test_feed(feed, cx));
        let stale = RepositoryStar {
            starred: false,
            stars: Some(10),
            in_list: false,
            warning: None,
        };
        for late in [Some(&stale), None] {
            let ticket = store.update(cx, |s, _| s.repository_stars.begin(&key, false).unwrap());
            apply(cx, 2, pulse(Some(true), 11));
            assert!(!view.read_with(cx, |v, cx| v.star_busy(id, cx)));
            store.update(cx, |s, _| {
                assert!(!s.repository_stars.finish(&key, ticket, late));
                let status = s.repository_star(id);
                assert_eq!((status.starred, status.stars), (Some(true), Some(11)));
                assert!(!status.pending && !status.unavailable);
            });
        }
        apply(cx, 1, pulse(Some(false), 6));
        store.update(cx, |s, _| {
            let ticket = s.repository_stars.begin(&key, false).unwrap();
            assert!(s.repository_stars.finish(&key, ticket, None));
            let status = s.repository_star(id);
            assert_eq!((status.starred, status.stars), (Some(true), Some(11)));
            assert!(!status.unavailable);
        });
        let ticket = store.update(cx, |s, _| s.repository_stars.begin(&key, true).unwrap());
        apply(cx, 2, pulse(Some(false), 5));
        view.read_with(cx, |v, cx| {
            let entry = v.discussion_entry(id).unwrap();
            assert!(entry.viewer_has_starred);
            assert_eq!(entry.summary.core.stars, 11);
            assert!(v.star_busy(id, cx));
        });
        store.update(cx, |s, _| {
            assert!(s.repository_stars.finish(&key, ticket, None));
        });
        let watermark = store.read_with(cx, |s, _| s.repository_star_watermark());
        let newer = store.update(cx, |s, _| s.repository_stars.begin(&key, false).unwrap());
        let late_pulse = |cx: &mut gpui::TestAppContext| {
            view.update(cx, |v, cx| {
                v.apply_discussion_pulse(
                    2,
                    &[pulse(Some(true), 20)],
                    &HashMap::new(),
                    watermark,
                    cx,
                );
            });
        };
        late_pulse(cx);
        store.update(cx, |s, cx| {
            assert!(s.repository_stars.finish(&key, newer, Some(&stale)));
            cx.emit(AppEvent::RepositoryStar {
                app_id: key.clone(),
                starred: false,
                stars: Some(10),
            });
        });
        cx.run_until_parked();
        late_pulse(cx);
        view.read_with(cx, |v, cx| {
            let entry = v.discussion_entry(id).unwrap();
            assert!(!entry.viewer_has_starred);
            assert_eq!(entry.summary.core.stars, 10);
            assert_eq!(store.read(cx).repository_star(id).starred, Some(false));
        });
        store.update(cx, |s, cx| {
            s.library.oauth_user.as_mut().unwrap().login = "other".into();
            s.trigger_app_event(AppEvent::OAuthChanged, cx);
        });
        cx.run_until_parked();
        apply(cx, 2, pulse(Some(true), 14));
        assert_eq!(
            store.read_with(cx, |s, _| s.repository_star(id).starred),
            None
        );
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
            s.repository_stars.begin(&key, true).unwrap()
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

//! 设置第 4 节：网络与账号（`NetworkAccountSection`）：
//! 1. `#settings-account` 锚点容器内嵌 `OAuthAccountCard`；
//! 2. 下载加速镜像输入 + `test_proxy` 测速分级（`<400ms` 绿 / `>=400ms` 橙 / 失败红）；
//! 3. 收录清单源设置（额外源列表 + 风险确认）与立即同步。

mod catalog_sources;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppSettings, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use crate::views::settings::oauth_account_card::{format_all_quota_lines, OAuthAccountCard};
use crate::views::settings::{
    settings_col_row, settings_fill_button, settings_input_box, settings_row, settings_row_label,
    settings_section,
};
use catalog_sources::{CatalogAction, CatalogEditor};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{h_flex, v_flex};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::mirror::mirror_setting;

pub fn matches_network_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {}",
        t(locale, "settings.network_data"),
        t(locale, "oauth.title"),
        t(locale, "settings.proxy_title"),
        t(locale, "settings.catalog_sync_title"),
        t(locale, "settings.quota_title"),
        "github oauth proxy mirror catalog source sync additional sources gh-proxy direct",
        "网络 数据 账号 登录 代理 镜像 加速 测速 收录清单 额外源 清单源 同步",
    )
    .to_lowercase();
    hay.contains(&q)
}

/// 镜像测速延迟分级（`< 400ms` 绿、`>= 400ms` 橙、不可达 红）。
pub fn grade_mirror_latency(
    success: bool,
    latency_ms: u32,
    locale: Locale,
) -> (NoticeTone, String) {
    if !success {
        return (
            NoticeTone::Error,
            t(locale, "settings.test_latency_timeout").to_string(),
        );
    }
    if latency_ms < 400 {
        let mut s = format!("{latency_ms} ms ");
        s.push('(');
        s.push_str(t(locale, "settings.test_latency_ok"));
        s.push(')');
        (NoticeTone::Success, s)
    } else {
        let mut s = format!("{latency_ms} ms ");
        s.push('(');
        s.push_str(t(locale, "settings.test_latency_slow"));
        s.push(')');
        (NoticeTone::Warning, s)
    }
}

fn mirror_input_value(active_mirror: &str) -> String {
    match active_mirror.trim() {
        "direct" => String::new(),
        value => value.to_string(),
    }
}

pub struct NetworkAccountSection {
    app_store: Entity<AppStore>,
    oauth_card: Entity<OAuthAccountCard>,
    account_focus: FocusHandle,
    proxy_input: Entity<InputState>,
    catalog: CatalogEditor,
    quota_tick: Option<gpui::Task<()>>,
    testing_mirror: bool,
    latency_result: Entity<FeedbackState>,
    mirror_notice: Entity<FeedbackState>,
    catalog_notice: Entity<FeedbackState>,
    catalog_advanced_open: bool,
    highlighted_account: bool,
    /// `#settings-account` 账号卡片最近一次 prepaint 的窗口坐标顶部，供深链锚点滚动解析。
    account_anchor_top: Rc<Cell<Option<gpui::Pixels>>>,
    _subs: Vec<Subscription>,
}

impl Focusable for NetworkAccountSection {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.account_focus.clone()
    }
}

impl NetworkAccountSection {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let oauth_card = cx.new(|cx| OAuthAccountCard::new(app_store.clone(), cx));
        let (initial_mirror, initial_sources, catalog_sources_invalid) = {
            let s = &app_store.read(cx).library.settings;
            (
                mirror_input_value(&s.active_mirror),
                s.catalog_source_urls.clone(),
                s.catalog_sources_invalid,
            )
        };

        let proxy_input = cx.new(|cx| {
            let mut st =
                InputState::new(window, cx).placeholder(t(locale, "settings.proxy_placeholder"));
            st.set_value(initial_mirror, window, cx);
            st
        });
        let mut catalog = CatalogEditor::new(initial_sources, catalog_sources_invalid, window, cx);
        catalog.syncing = app_store.read(cx).library.catalog_syncing;

        let latency_result = cx.new(|_| FeedbackState::new());
        let mirror_notice = cx.new(|_| FeedbackState::new());
        let catalog_notice = cx.new(|_| FeedbackState::new());
        let subs = vec![
            cx.observe(&latency_result, |_, _, cx| cx.notify()),
            cx.subscribe(&proxy_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.latency_result.update(cx, |n, cx| n.clear(cx));
                    this.mirror_notice.update(cx, |n, cx| n.clear(cx));
                }
            }),
            cx.observe(&mirror_notice, |_, _, cx| cx.notify()),
            cx.observe(&catalog_notice, |_, _, cx| cx.notify()),
            cx.observe_in(&app_store, window, |this, _, window, cx| {
                this.update_catalog_editor(window, cx);
            }),
            cx.subscribe_in(
                &app_store,
                window,
                |this, store, ev: &AppEvent, window, cx| {
                    if matches!(ev, AppEvent::ImportedSettingsReady) {
                        let settings = store.read(cx).library.settings.clone();
                        this.reset_mirror_from_settings(&settings, window, cx);
                    }
                },
            ),
        ];

        Self {
            app_store,
            oauth_card,
            account_focus: cx.focus_handle(),
            proxy_input,
            catalog,
            quota_tick: None,
            testing_mirror: false,
            latency_result,
            mirror_notice,
            catalog_notice,
            catalog_advanced_open: false,
            highlighted_account: false,
            account_anchor_top: Rc::new(Cell::new(None)),
            _subs: subs,
        }
    }

    pub fn account_anchor_top(&self) -> Rc<Cell<Option<gpui::Pixels>>> {
        Rc::clone(&self.account_anchor_top)
    }

    fn reset_mirror_from_settings(
        &mut self,
        settings: &AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = Some(
            self.app_store
                .read(cx)
                .library
                .settings
                .active_mirror
                .clone(),
        );
        let mirror = mirror_input_value(active.as_deref().unwrap_or(&settings.active_mirror));
        self.mirror_notice.update(cx, |n, cx| n.clear(cx));
        self.latency_result.update(cx, |n, cx| n.clear(cx));
        self.proxy_input
            .update(cx, |i, cx| i.set_value(mirror, window, cx));
        cx.notify();
    }

    pub fn set_account_highlighted(
        &mut self,
        highlighted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.highlighted_account = highlighted;
        if highlighted {
            window.focus(&self.account_focus, cx);
        }
        cx.notify();
    }

    fn apply_mirror(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let setting = mirror_setting(&self.proxy_input.read(cx).value());
        let Some(global) = YeziGlobal::try_global(cx).cloned() else {
            return;
        };
        let network = global.core.network();
        let requested = setting.clone();
        self.mirror_notice.update(cx, |n, cx| n.clear(cx));
        let pending = global.writes.enqueue(
            &global.tokio,
            Arc::clone(&global.core),
            "setting:active_mirror".to_owned(),
            move || network.switch_mirror(&requested),
        );
        let store = self.app_store.downgrade();
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(result) = pending.await else { return };
            if matches!(&result, Ok(true)) {
                let _ = store.update(cx, |s, cx| s.note_persisted_mirror(setting.clone(), cx));
            }
            let _ = cx.update_window(handle, |_, window, cx| {
                let _ = this.update(cx, |section, cx| {
                    let locale = Locale::current(cx);
                    let (msg, tone) = match result {
                        Ok(true) => {
                            section.proxy_input.update(cx, |i, cx| {
                                i.set_value(mirror_input_value(&setting), window, cx)
                            });
                            (
                                t(locale, "settings.proxy_saved").to_string(),
                                NoticeTone::Success,
                            )
                        }
                        other => {
                            let err = other.err().map(|e| e.to_string()).unwrap_or_else(|| {
                                t(locale, "settings.mirror_replay_rejected").to_string()
                            });
                            (
                                t_args(locale, "settings.proxy_save_failed", &[("error", &err)]),
                                NoticeTone::Error,
                            )
                        }
                    };
                    section
                        .mirror_notice
                        .update(cx, |n, cx| n.show(msg, tone, cx));
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn handle_test_speed(&mut self, cx: &mut Context<Self>) {
        if self.testing_mirror {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let raw = self.proxy_input.read(cx).value().trim().to_string();
        let target = mirror_setting(&raw);
        self.testing_mirror = true;
        self.latency_result.update(cx, |n, cx| n.clear(cx));
        self.mirror_notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.network().test_proxy(Some(&target)).await },
            move |this, res, cx| {
                this.testing_mirror = false;
                if this.proxy_input.read(cx).value().trim() != raw {
                    cx.notify();
                    return;
                }
                let locale = Locale::current(cx);
                match res {
                    Ok(report) => {
                        let (tone, msg) =
                            grade_mirror_latency(report.success, report.latency_ms, locale);
                        this.latency_result
                            .update(cx, |n, cx| n.show(msg, tone, cx));
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.mirror_notice.update(cx, |n, cx| {
                            n.show(
                                t_args(locale, "settings.test_failed", &[("error", msg.as_str())]),
                                NoticeTone::Error,
                                cx,
                            )
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }
}

impl Render for NetworkAccountSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let store = self.app_store.read(cx);
        store.track(crate::stores::Resource::Quotas, window);
        let quotas = format_all_quota_lines(&store.library.host_quotas, locale);
        // 只在倒计时文案会变化时安排下一次绘制。视图销毁时任务同步取消。
        let now = crate::utils::time::now_epoch_secs();
        let next_tick = store
            .library
            .host_quotas
            .values()
            .filter_map(|q| q.rate_limit_reset)
            .map(|reset| reset.saturating_sub(now))
            .filter(|seconds| *seconds >= 120)
            .map(|seconds| (seconds % 60 + 1) as u64)
            .min();
        self.quota_tick = next_tick.map(|seconds| {
            cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(seconds))
                    .await;
                let _ = view.update(cx, |_, cx| cx.notify());
            })
        });
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let latency_pill = self.latency_result.read(cx).feedback().map(|entry| {
            let color = match entry.tone {
                NoticeTone::Success => palette.status_success,
                NoticeTone::Warning => palette.status_warning,
                NoticeTone::Error => palette.status_danger,
                NoticeTone::Info => palette.text_secondary,
            };
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(color))
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .text_color(color)
                        .child(entry.text.clone()),
                )
        });

        let card_body = v_flex()
            .w_full()
            // Row 1: Anchor container #settings-account (flush row)
            .child(
                div()
                    .on_children_prepainted({
                        let anchor = Rc::clone(&self.account_anchor_top);
                        move |bounds, _, _| anchor.set(bounds.first().map(|b| b.origin.y))
                    })
                    .id("settings-account")
                    .track_focus(&self.account_focus)
                    .w_full()
                    .when(self.highlighted_account, |this| {
                        this.border_1().border_color(palette.border_nav_active)
                    })
                    .child(self.oauth_card.clone()),
            )
            .when(!quotas.is_empty(), |panel| {
                panel.child(
                    settings_col_row(false, 4.0, theme)
                        .child(settings_row_label(t(locale, "settings.quota_title"), theme))
                        .children(quotas.into_iter().map(|(label, value)| {
                            div()
                                .debug_selector(|| format!("quota-{label}"))
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .child(format!("{label}: {value}"))
                        })),
                )
            })
            // Download mirror / proxy
            .child(
                settings_row(false, theme)
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(settings_row_label(t(locale, "settings.proxy_title"), theme))
                            .when_some(latency_pill, |this, pill| this.child(pill))
                            .when_some(
                                self.mirror_notice.read(cx).feedback().cloned(),
                                |this, entry| this.child(InlineNotice::new(entry.tone, entry.text)),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w(px(220.0))
                            .max_w(px(460.0))
                            .items_center()
                            .gap(px(6.0))
                            .child(settings_input_box(&self.proxy_input, theme))
                            .child(settings_fill_button(
                                "mirror-test-btn",
                                Some(if self.testing_mirror {
                                    YeziIcon::RotateCcw
                                } else {
                                    YeziIcon::Zap
                                }),
                                if self.testing_mirror {
                                    t(locale, "settings.testing_speed")
                                } else {
                                    t(locale, "settings.test_speed")
                                },
                                self.testing_mirror,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.handle_test_speed(cx);
                                }),
                            ))
                            .child(settings_fill_button(
                                "mirror-save-btn",
                                None,
                                t(locale, "settings.save_proxy"),
                                false,
                                theme,
                                cx.listener(|this, _, window, cx| this.apply_mirror(window, cx)),
                            )),
                    ),
            )
            // Catalog source URL + Sync now
            .child(
                settings_col_row(true, 8.0, theme)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(settings_row_label(
                                t(locale, "settings.catalog_sync_title"),
                                theme,
                            ))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(settings_fill_button(
                                        "settings-catalog-advanced-toggle",
                                        Some(if self.catalog_advanced_open {
                                            YeziIcon::ChevronUp
                                        } else {
                                            YeziIcon::ChevronDown
                                        }),
                                        if self.catalog_advanced_open {
                                            t(locale, "common.collapse")
                                        } else {
                                            t(locale, "common.expand")
                                        },
                                        false,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.catalog_advanced_open =
                                                !this.catalog_advanced_open;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(settings_fill_button(
                                        "settings-sync-catalog-btn",
                                        Some(if self.catalog.syncing {
                                            YeziIcon::RotateCcw
                                        } else {
                                            YeziIcon::RefreshCw
                                        }),
                                        if self.catalog.syncing {
                                            t(locale, "settings.catalog_syncing")
                                        } else {
                                            t(locale, "settings.catalog_sync_now")
                                        },
                                        self.catalog.syncing,
                                        theme,
                                        cx.listener(|this, _, window, cx| {
                                            this.handle_catalog_action(
                                                CatalogAction::Sync,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )),
                            ),
                    )
                    .when(self.catalog_advanced_open, |this| {
                        let this = this.debug_selector(|| "settings-catalog-expanded".into());
                        this.child(self.render_catalog_editor(locale, theme, cx))
                    })
                    .when_some(
                        self.catalog_notice.read(cx).feedback().cloned(),
                        |this, entry| this.child(InlineNotice::new(entry.tone, entry.text)),
                    ),
            );

        settings_section(
            "settings-section-network",
            t(locale, "settings.network_data"),
            false,
            theme,
            card_body,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_is_opt_in_and_bare_host_uses_https() {
        assert_eq!(
            mirror_input_value(&AppSettings::default().active_mirror),
            ""
        );
        assert_eq!(mirror_setting("  "), "direct");
        assert_eq!(
            mirror_setting("mirror.example.org"),
            "https://mirror.example.org"
        );
        assert_eq!(
            mirror_input_value("https://saved.example.org"),
            "https://saved.example.org"
        );
        assert_eq!(
            mirror_setting("http://insecure.example.org"),
            "http://insecure.example.org"
        );
    }

    #[gpui::test]
    fn network_section_renders_and_removes_live_quota_resources(cx: &mut gpui::TestAppContext) {
        use yezi_core::models::{HostQuotaEvent, QuotaResource::*};
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                YeziGlobal::init(cx, core, tokio);
                let store = AppStore::init(cx);
                let section = cx.new(|cx| NetworkAccountSection::new(store.clone(), window, cx));
                (store, gpui_component::Root::new(section, window, cx))
            });
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        let publish = |resource, remaining, cx: &mut gpui::App| {
            store.update(cx, |store, cx| {
                store.handle_core_event(
                    &yezi_core::events::CoreEvent::QuotaUpdated(HostQuotaEvent {
                        host: "github.com".into(),
                        resource,
                        rate_limit_remaining: remaining,
                        rate_limit_limit: remaining.map(|_| 100),
                        rate_limit_reset: None,
                        revision: 0,
                    }),
                    cx,
                );
            });
        };
        vcx.update(|_, cx| {
            publish(Core, Some(50), cx);
            publish(Search, Some(0), cx);
            publish(Graphql, Some(12), cx);
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        for label in [
            "quota-github.com · REST Core",
            "quota-github.com · REST Search",
            "quota-github.com · GraphQL",
        ] {
            assert!(vcx.debug_bounds(label).is_some(), "{label}");
        }
        vcx.update(|_, cx| publish(Search, None, cx));
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(vcx.debug_bounds("quota-github.com · REST Search").is_none());
        assert!(vcx.debug_bounds("quota-github.com · REST Core").is_some());
        assert!(vcx.debug_bounds("quota-github.com · GraphQL").is_some());
    }

    #[gpui::test]
    fn mirror_save_feedback_matches_sqlite_and_failed_write_preserves_route(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::VisualTestContext;
        use gpui_component::Root;
        use yezi_core::runtime::BootstrapOptions;

        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let previous = "https://startup.example.org";
        core.network().switch_mirror(previous).unwrap();
        let (section, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                crate::theme::init(cx);
                YeziGlobal::init(cx, Arc::clone(&core), tokio);
                let store = AppStore::init(cx);

                let row = cx.new(|cx| NetworkAccountSection::new(store, window, cx));

                (row.clone(), Root::new(row, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|_, cx| {
            assert_eq!(
                section.read(cx).proxy_input.read(cx).value().as_ref(),
                previous
            );
        });
        let url = "https://mirror.example.org";
        for (input, tone, saved) in [
            ("mirror.example.org", NoticeTone::Success, url),
            ("http://bad.example.org", NoticeTone::Error, url),
            ("", NoticeTone::Success, "direct"),
        ] {
            vcx.update(|window, cx| {
                section.update(cx, |s, cx| {
                    s.proxy_input
                        .update(cx, |i, cx| i.set_value(input, window, cx));
                    s.apply_mirror(window, cx);
                });
            });
            crate::test_support::wait_until(cx, |cx| {
                section.read(cx).mirror_notice.read(cx).feedback().is_some()
            });
            vcx.update(|_, cx| {
                let s = section.read(cx);
                assert_eq!(s.mirror_notice.read(cx).feedback().unwrap().tone, tone);
                assert_eq!(s.app_store.read(cx).library.settings.active_mirror, saved);
            });
            assert_eq!(
                core.state
                    .db()
                    .unwrap()
                    .get_setting("active_mirror")
                    .unwrap()
                    .as_deref(),
                Some(saved)
            );
        }
    }

    #[test]
    fn mirror_latency_grades_below_400_at_400_and_failure() {
        let fast = grade_mirror_latency(true, 180, Locale::ZhCn);
        assert_eq!(fast.0, NoticeTone::Success);

        let slow = grade_mirror_latency(true, 400, Locale::ZhCn);
        assert_eq!(slow.0, NoticeTone::Warning);

        let fail = grade_mirror_latency(false, 9999, Locale::ZhCn);
        assert_eq!(fail.0, NoticeTone::Error);
    }
}

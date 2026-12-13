//! 设置第 4 节：网络与账号（`NetworkAccountSection`）：
//! 1. `#settings-account` 锚点容器内嵌 `OAuthAccountCard`；
//! 2. 下载加速镜像 presets（直连 / 默认加速）+ 自定义镜像 + `test_proxy` 测速分级（`<400ms` 绿 / `>=400ms` 橙 / 失败红）；
//! 3. 详情缓存保鲜期（0 / 10 / 60 / 360 / 1440 分钟）；
//! 4. 收录清单源设置（自定义源风险警告 + 确认切换）与立即同步。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppSettings, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::settings::oauth_account_card::OAuthAccountCard;
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::mirror::default_mirror_url;

pub const DETAIL_CACHE_TTL_OPTIONS: &[(i64, &str)] = &[
    (0, "settings.detail_cache_ttl_realtime"),
    (10, "settings.detail_cache_ttl_10m"),
    (60, "settings.detail_cache_ttl_1h"),
    (360, "settings.detail_cache_ttl_6h"),
    (1440, "settings.detail_cache_ttl_24h"),
];

pub fn matches_network_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        t(locale, "settings.network_data"),
        t(locale, "oauth.title"),
        t(locale, "settings.proxy_title"),
        t(locale, "settings.detail_cache_ttl"),
        t(locale, "settings.catalog_sync_title"),
        t(locale, "settings.quota_title"),
        "github oauth proxy mirror cache ttl catalog source sync",
        "gh-proxy direct",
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
        (
            NoticeTone::Success,
            format!(
                "{} ({latency_ms} ms)",
                t(locale, "settings.test_latency_ok")
            ),
        )
    } else {
        (
            NoticeTone::Warning,
            format!(
                "{} ({latency_ms} ms)",
                t(locale, "settings.test_latency_slow")
            ),
        )
    }
}

/// 设置中的镜像值映射为输入框显示值（`direct` 为空，`ghproxy`/空为默认加速地址）。
pub fn mirror_input_value(active_mirror: &str) -> String {
    if active_mirror == "direct" {
        String::new()
    } else if active_mirror == "ghproxy" || active_mirror.trim().is_empty() {
        default_mirror_url().to_string()
    } else {
        active_mirror.to_string()
    }
}

/// 官方收录清单源（`config.toml` `[catalog].default_source_url`）。
pub fn official_catalog_url() -> String {
    yezi_core::config::get_project_config()
        .catalog
        .default_source_url
        .trim()
        .to_string()
}

pub struct NetworkAccountSection {
    app_store: Entity<AppStore>,
    oauth_card: Entity<OAuthAccountCard>,
    account_focus: FocusHandle,
    proxy_input: Entity<InputState>,
    catalog_url_input: Entity<InputState>,
    testing_mirror: bool,
    mirror_notice: Entity<FeedbackState>,
    pending_custom_catalog_confirm: bool,
    syncing_catalog: bool,
    catalog_notice: Entity<FeedbackState>,
    catalog_advanced_open: bool,
    ttl_error: Option<String>,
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
        let (initial_mirror, initial_catalog_url) = {
            let s = &app_store.read(cx).library.settings;
            (
                mirror_input_value(&s.active_mirror),
                s.catalog_source_url.clone(),
            )
        };

        let proxy_input = cx.new(|cx| {
            let mut st =
                InputState::new(window, cx).placeholder(t(locale, "settings.proxy_placeholder"));
            st.set_value(initial_mirror, window, cx);
            st
        });
        let catalog_url_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("https://...");
            st.set_value(initial_catalog_url, window, cx);
            st
        });

        let mirror_notice = cx.new(|_| FeedbackState::new());
        let catalog_notice = cx.new(|_| FeedbackState::new());
        let subs = vec![
            cx.observe(&mirror_notice, |_, _, cx| cx.notify()),
            cx.observe(&catalog_notice, |_, _, cx| cx.notify()),
            // 导入备份会覆盖镜像与清单源设置，输入框需随之回显。
            cx.subscribe_in(
                &app_store,
                window,
                |this, store, ev: &AppEvent, window, cx| {
                    if matches!(ev, AppEvent::DataImported) {
                        let settings = store.read(cx).library.settings.clone();
                        this.reset_inputs_from_settings(&settings, window, cx);
                    }
                },
            ),
        ];

        Self {
            app_store,
            oauth_card,
            account_focus: cx.focus_handle(),
            proxy_input,
            catalog_url_input,
            testing_mirror: false,
            mirror_notice,
            pending_custom_catalog_confirm: false,
            syncing_catalog: false,
            catalog_notice,
            catalog_advanced_open: false,
            ttl_error: None,
            highlighted_account: false,
            account_anchor_top: Rc::new(Cell::new(None)),
            _subs: subs,
        }
    }

    pub fn account_anchor_top(&self) -> Rc<Cell<Option<gpui::Pixels>>> {
        Rc::clone(&self.account_anchor_top)
    }

    fn reset_inputs_from_settings(
        &mut self,
        settings: &AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mirror = mirror_input_value(&settings.active_mirror);
        let catalog = settings.catalog_source_url.clone();
        self.proxy_input
            .update(cx, |i, cx| i.set_value(mirror, window, cx));
        self.catalog_url_input
            .update(cx, |i, cx| i.set_value(catalog, window, cx));
        self.pending_custom_catalog_confirm = false;
        cx.notify();
    }

    /// 撤销未确认的清单源修改：输入框回显已保存值并退出二次确认。
    fn cancel_catalog_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self
            .app_store
            .read(cx)
            .library
            .settings
            .catalog_source_url
            .clone();
        self.catalog_url_input
            .update(cx, |i, cx| i.set_value(saved, window, cx));
        self.pending_custom_catalog_confirm = false;
        cx.notify();
    }

    /// 保存清单源并立即同步；保存失败时就地报错且不发起同步。
    fn save_catalog_source(&mut self, url: String, cx: &mut Context<Self>) {
        self.pending_custom_catalog_confirm = false;
        let res = self.app_store.update(cx, |s, cx| {
            s.save_setting("catalog_source_url", &url, None, cx)
        });
        match res {
            Ok(()) => self.handle_sync_catalog(cx),
            Err(err) => {
                let msg = t_args(
                    Locale::current(cx),
                    "settings.persist_failed",
                    &[("error", err.as_str())],
                );
                self.catalog_notice
                    .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
                cx.notify();
            }
        }
    }

    fn reset_catalog_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let official = official_catalog_url();
        self.catalog_url_input
            .update(cx, |i, cx| i.set_value(official.clone(), window, cx));
        self.save_catalog_source(official, cx);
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

    fn apply_mirror(
        &mut self,
        mirror_value: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let trimmed = mirror_value.trim().to_string();
        if let Some(win) = window {
            self.proxy_input
                .update(cx, |i, cx| i.set_value(trimmed.clone(), win, cx));
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let setting_id = if trimmed.is_empty() {
            "direct".to_string()
        } else {
            trimmed
        };
        match global.core.network().switch_mirror(&setting_id) {
            Ok(_) => {
                let res = self.app_store.update(cx, |s, cx| {
                    s.save_setting("active_mirror", &setting_id, None, cx)
                });
                match res {
                    Ok(()) => self.mirror_notice.update(cx, |n, cx| n.clear(cx)),
                    Err(err) => {
                        let msg = t_args(
                            Locale::current(cx),
                            "settings.proxy_save_failed",
                            &[("error", err.as_str())],
                        );
                        self.mirror_notice
                            .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
                    }
                }
            }
            Err(err) => {
                let msg = err.to_string();
                self.mirror_notice.update(cx, |n, cx| {
                    n.show(
                        t_args(
                            Locale::current(cx),
                            "settings.proxy_save_failed",
                            &[("error", msg.as_str())],
                        ),
                        NoticeTone::Error,
                        cx,
                    )
                });
            }
        }
        cx.notify();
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
        let target = if raw.is_empty() { None } else { Some(raw) };
        self.testing_mirror = true;
        self.mirror_notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.network().test_proxy(target.as_deref()).await },
            |this, res, cx| {
                this.testing_mirror = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(report) => {
                        let (tone, msg) =
                            grade_mirror_latency(report.success, report.latency_ms, locale);
                        this.mirror_notice.update(cx, |n, cx| n.show(msg, tone, cx));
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

    fn handle_sync_catalog(&mut self, cx: &mut Context<Self>) {
        if self.syncing_catalog {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.syncing_catalog = true;
        self.catalog_notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.catalog().sync_catalog(true).await },
            |this, res, cx| {
                this.syncing_catalog = false;
                match res {
                    Ok(sync_res) => {
                        this.catalog_notice.update(cx, |n, cx| {
                            n.show(sync_res.message, NoticeTone::Success, cx)
                        });
                        // 广播同步完成：全站目录重载，草稿/本地收录据新清单重标。
                        this.app_store.update(cx, |s, cx| {
                            s.trigger_app_event(AppEvent::CatalogSynced, cx);
                            s.trigger_app_event(AppEvent::custom_apps_changed(None), cx);
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.catalog_notice.update(cx, |n, cx| {
                            n.show(
                                t_args(
                                    Locale::current(cx),
                                    "settings.catalog_sync_failed",
                                    &[("error", msg.as_str())],
                                ),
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let settings = self.app_store.read(cx).library.settings.clone();
        let entered_url = self.catalog_url_input.read(cx).value().trim().to_string();
        let is_custom_catalog = !entered_url.is_empty() && entered_url != official_catalog_url();

        v_flex()
            .id("settings-section-network")
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(12.0))
            .child(
                div()
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(t(locale, "settings.network_data").to_string()),
            )
            // Anchor container #settings-account
            .child(
                div()
                    .on_children_prepainted({
                        let anchor = Rc::clone(&self.account_anchor_top);
                        move |bounds, _, _| anchor.set(bounds.first().map(|b| b.origin.y))
                    })
                    .id("settings-account")
                    .track_focus(&self.account_focus)
                    .w_full()
                    .rounded(theme.radii.md)
                    .when(self.highlighted_account, |this| {
                        this.border_1().border_color(palette.border_nav_active)
                    })
                    .child(self.oauth_card.clone()),
            )
            // Download mirror / proxy
            .child(
                v_flex()
                    .w_full()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.proxy_title").to_string()),
                            )
                            .child(
                                h_flex()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("mirror-preset-direct")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "settings.mirror_preset_direct"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_mirror("", Some(window), cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("mirror-preset-default")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "settings.mirror_preset_ghproxy"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let url = default_mirror_url().to_string();
                                                this.apply_mirror(&url, Some(window), cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.proxy_input).small()))
                            .child(
                                Button::new("mirror-test-btn")
                                    .secondary()
                                    .small()
                                    .disabled(self.testing_mirror)
                                    .label(if self.testing_mirror {
                                        t(locale, "settings.testing_speed")
                                    } else {
                                        t(locale, "settings.test_speed")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_test_speed(cx);
                                    })),
                            )
                            .child(
                                Button::new("mirror-save-btn")
                                    .primary()
                                    .small()
                                    .label(t(locale, "settings.save_proxy"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let v = this.proxy_input.read(cx).value().to_string();
                                        this.apply_mirror(&v, None, cx);
                                    })),
                            ),
                    )
                    .when_some(
                        self.mirror_notice.read(cx).feedback().cloned(),
                        |this, entry| this.child(InlineNotice::new(entry.tone, entry.text)),
                    ),
            )
            // Detail cache TTL
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(10.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "settings.detail_cache_ttl").to_string()),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .children(DETAIL_CACHE_TTL_OPTIONS.iter().map(|(mins, label_key)| {
                                let active = settings.detail_cache_ttl_minutes == *mins;
                                let val_str = mins.to_string();
                                let btn = Button::new(SharedString::from(format!("ttl-{mins}")))
                                    .xsmall()
                                    .compact()
                                    .label(t(locale, label_key))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ttl_error = this
                                            .app_store
                                            .update(cx, |s, cx| {
                                                s.save_setting(
                                                    "detail_cache_ttl_minutes",
                                                    &val_str,
                                                    None,
                                                    cx,
                                                )
                                            })
                                            .err();
                                        cx.notify();
                                    }));
                                if active {
                                    btn.primary()
                                } else {
                                    btn.secondary()
                                }
                            })),
                    ),
            )
            .when_some(self.ttl_error.clone(), |this, err| {
                this.child(InlineNotice::new(
                    NoticeTone::Error,
                    t_args(
                        locale,
                        "settings.persist_failed",
                        &[("error", err.as_str())],
                    ),
                ))
            })
            // Catalog source URL + Sync now (source editing lives in the advanced fold)
            .child(
                v_flex()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.catalog_sync_title").to_string()),
                            )
                            .child(
                                Button::new("settings-sync-catalog-btn")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(self.syncing_catalog)
                                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                                    .label(if self.syncing_catalog {
                                        t(locale, "settings.catalog_syncing")
                                    } else {
                                        t(locale, "settings.catalog_sync_now")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_sync_catalog(cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("settings-catalog-advanced-toggle")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(if self.catalog_advanced_open {
                                YeziIcon::ChevronUp
                            } else {
                                YeziIcon::ChevronDown
                            }))
                            .label(t(locale, "settings.catalog_advanced"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.catalog_advanced_open = !this.catalog_advanced_open;
                                cx.notify();
                            })),
                    )
                    .when(self.catalog_advanced_open, |this| {
                        this.child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(220.0))
                                        .child(Input::new(&self.catalog_url_input).small()),
                                )
                                .child(
                                    Button::new("settings-save-catalog-source")
                                        .secondary()
                                        .small()
                                        .disabled(self.syncing_catalog)
                                        .label(if self.pending_custom_catalog_confirm {
                                            t(locale, "settings.catalog_confirm_switch")
                                        } else {
                                            t(locale, "settings.catalog_save_btn")
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let url = this
                                                .catalog_url_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            let custom =
                                                !url.is_empty() && url != official_catalog_url();
                                            if custom && !this.pending_custom_catalog_confirm {
                                                this.pending_custom_catalog_confirm = true;
                                                cx.notify();
                                                return;
                                            }
                                            this.save_catalog_source(url, cx);
                                        })),
                                )
                                .when(self.pending_custom_catalog_confirm, |this| {
                                    this.child(
                                        Button::new("settings-cancel-catalog-source")
                                            .ghost()
                                            .small()
                                            .label(t(locale, "common.cancel"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.cancel_catalog_edit(window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("settings-reset-catalog-source")
                                        .ghost()
                                        .small()
                                        .disabled(self.syncing_catalog || !is_custom_catalog)
                                        .icon(Icon::new(YeziIcon::RotateCcw).size(px(12.0)))
                                        .label(t(locale, "settings.catalog_reset_default"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reset_catalog_default(window, cx);
                                        })),
                                ),
                        )
                        .when(
                            is_custom_catalog || self.pending_custom_catalog_confirm,
                            |this| {
                                this.child(InlineNotice::new(
                                    NoticeTone::Warning,
                                    t(locale, "settings.catalog_warn_custom"),
                                ))
                            },
                        )
                    })
                    .when_some(
                        self.catalog_notice.read(cx).feedback().cloned(),
                        |this, entry| this.child(InlineNotice::new(entry.tone, entry.text)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

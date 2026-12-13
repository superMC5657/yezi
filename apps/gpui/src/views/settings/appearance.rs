//! 设置第 1 节：外观（`AppearanceSection`）：
//! 主题模式（light/dark/system）、语言（zh-CN/en-US）、界面缩放（100/110/125/150%）、
//! 字号（small/standard/large）；成功切换保持静默，失败仅行内展示（`docs/guides/notifications.md`）。

use crate::components::InlineNotice;
use crate::i18n::{t, Locale};
use crate::stores::AppStore;
use crate::theme::{
    FontScale, NoticeTone, ThemePreference, UiScale, YeziTheme, FONT_WEIGHT_SEMIBOLD,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Sizable as _};

pub fn matches_appearance_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {} {} {}",
        t(locale, "settings.appearance"),
        t(locale, "settings.theme_mode"),
        t(locale, "settings.theme_light"),
        t(locale, "settings.theme_dark"),
        t(locale, "settings.theme_system"),
        t(locale, "settings.language_title"),
        t(locale, "settings.ui_scale"),
        t(locale, "settings.font_size"),
        "theme language scale font",
        "100 110 125 150",
    )
    .to_lowercase();
    hay.contains(&q)
}

pub struct AppearanceSection {
    app_store: Entity<AppStore>,
    error: Option<String>,
}

impl AppearanceSection {
    pub fn new(app_store: Entity<AppStore>, _cx: &mut Context<Self>) -> Self {
        Self {
            app_store,
            error: None,
        }
    }

    fn apply_setting(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        self.error = self
            .app_store
            .update(cx, |s, cx| s.save_setting(key, value, None, cx))
            .err();
        cx.notify();
    }

    fn render_setting_row(
        label: String,
        control: impl IntoElement,
        theme: &YeziTheme,
    ) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(12.0))
            .py(px(8.0))
            .child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(theme.palette.text_primary)
                    .child(label),
            )
            .child(control)
    }
}

impl Render for AppearanceSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let settings = self.app_store.read(cx).library.settings.clone();

        let theme_btn = |id: &str, label_key: &str, pref: ThemePreference, raw: &'static str| {
            let active = settings.theme == pref;
            let btn = Button::new(SharedString::from(id.to_string()))
                .xsmall()
                .compact()
                .label(t(locale, label_key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_setting("theme", raw, cx);
                }));
            if active {
                btn.primary()
            } else {
                btn.secondary()
            }
        };

        let lang_btn = |id: &str, label: &'static str, target: Locale, raw: &'static str| {
            let active = settings.language == target;
            let btn = Button::new(SharedString::from(id.to_string()))
                .xsmall()
                .compact()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_setting("language", raw, cx);
                }));
            if active {
                btn.primary()
            } else {
                btn.secondary()
            }
        };

        let scale_btn = |id: &str, label: &'static str, target: UiScale, raw: &'static str| {
            let active = settings.ui_scale == target;
            let btn = Button::new(SharedString::from(id.to_string()))
                .xsmall()
                .compact()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_setting("ui_scale", raw, cx);
                }));
            if active {
                btn.primary()
            } else {
                btn.secondary()
            }
        };

        let font_btn = |id: &str, label_key: &str, target: FontScale, raw: &'static str| {
            let active = settings.font_scale == target;
            let btn = Button::new(SharedString::from(id.to_string()))
                .xsmall()
                .compact()
                .label(t(locale, label_key))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_setting("font_size", raw, cx);
                }));
            if active {
                btn.primary()
            } else {
                btn.secondary()
            }
        };

        v_flex()
            .id("settings-section-appearance")
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(4.0))
            .child(
                div()
                    .pb(px(6.0))
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(t(locale, "settings.appearance").to_string()),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(InlineNotice::new(NoticeTone::Error, err))
            })
            .child(Self::render_setting_row(
                t(locale, "settings.theme_mode").to_string(),
                h_flex()
                    .gap(px(6.0))
                    .child(theme_btn(
                        "theme-light",
                        "settings.theme_light",
                        ThemePreference::Light,
                        "light",
                    ))
                    .child(theme_btn(
                        "theme-dark",
                        "settings.theme_dark",
                        ThemePreference::Dark,
                        "dark",
                    ))
                    .child(theme_btn(
                        "theme-system",
                        "settings.theme_system",
                        ThemePreference::System,
                        "system",
                    )),
                theme,
            ))
            .child(Self::render_setting_row(
                t(locale, "settings.language_title").to_string(),
                h_flex()
                    .gap(px(6.0))
                    .child(lang_btn("lang-zh", "简体中文", Locale::ZhCn, "zh-CN"))
                    .child(lang_btn("lang-en", "English", Locale::EnUs, "en-US")),
                theme,
            ))
            .child(Self::render_setting_row(
                t(locale, "settings.ui_scale").to_string(),
                h_flex()
                    .gap(px(6.0))
                    .child(scale_btn("scale-100", "100%", UiScale::Scale100, "100"))
                    .child(scale_btn("scale-110", "110%", UiScale::Scale110, "110"))
                    .child(scale_btn("scale-125", "125%", UiScale::Scale125, "125"))
                    .child(scale_btn("scale-150", "150%", UiScale::Scale150, "150")),
                theme,
            ))
            .child(Self::render_setting_row(
                t(locale, "settings.font_size").to_string(),
                h_flex()
                    .gap(px(6.0))
                    .child(font_btn(
                        "font-small",
                        "settings.font_size_compact",
                        FontScale::Small,
                        "small",
                    ))
                    .child(font_btn(
                        "font-standard",
                        "settings.font_size_standard",
                        FontScale::Standard,
                        "standard",
                    ))
                    .child(font_btn(
                        "font-large",
                        "settings.font_size_comfortable",
                        FontScale::Large,
                        "large",
                    )),
                theme,
            ))
    }
}

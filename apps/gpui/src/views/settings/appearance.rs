//! 设置第 1 节：外观（`AppearanceSection`）：
//! 主题模式（light/dark/system）、语言（zh-CN/en-US）、界面缩放（100/110/125/150%）、
//! 字号（12/14/16）；成功切换保持静默，失败仅行内展示（`docs/guides/notifications.md`）。

use crate::assets::YeziIcon;
use crate::components::{InlineNotice, SegmentedControl, SegmentedOption, SegmentedVariant};
use crate::i18n::{t, Locale};
use crate::stores::AppStore;
use crate::theme::{FontScale, NoticeTone, ThemePreference, UiScale, YeziTheme};
use crate::views::settings::{settings_row, settings_row_label, settings_section};
use gpui::{
    div, prelude::FluentBuilder as _, px, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Window,
};
use gpui_component::v_flex;

pub fn matches_appearance_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {} {} {} {}",
        t(locale, "settings.appearance"),
        t(locale, "settings.theme_mode"),
        t(locale, "settings.theme_light"),
        t(locale, "settings.theme_dark"),
        t(locale, "settings.theme_system"),
        t(locale, "settings.language_title"),
        t(locale, "settings.ui_scale"),
        t(locale, "settings.font_size"),
        "theme language scale font",
        "外观 主题 深色 浅色 语言 缩放 字号 字体",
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
}

impl Render for AppearanceSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let settings = self.app_store.read(cx).library.settings.clone();

        let active_theme = match settings.theme {
            ThemePreference::Light => "light",
            ThemePreference::Dark => "dark",
            ThemePreference::System => "system",
        };
        let active_lang = match settings.language {
            Locale::ZhCn => "zh-CN",
            Locale::EnUs => "en-US",
        };
        let active_scale = match settings.ui_scale {
            UiScale::Scale100 => "100",
            UiScale::Scale110 => "110",
            UiScale::Scale125 => "125",
            UiScale::Scale150 => "150",
        };
        let active_font = match settings.font_scale {
            FontScale::Small => "12",
            FontScale::Standard => "14",
            FontScale::Large => "16",
        };

        let card_body = v_flex()
            .w_full()
            .when_some(self.error.clone(), |this, err| {
                this.child(
                    div()
                        .px(px(16.0))
                        .pt(px(8.0))
                        .child(InlineNotice::new(NoticeTone::Error, err)),
                )
            })
            .child(
                settings_row(false, theme)
                    .child(settings_row_label(t(locale, "settings.theme_mode"), theme))
                    .child(
                        SegmentedControl::new(
                            "settings-theme-seg",
                            active_theme,
                            vec![
                                SegmentedOption::new("light", t(locale, "settings.theme_light"))
                                    .icon(YeziIcon::Sun),
                                SegmentedOption::new("dark", t(locale, "settings.theme_dark"))
                                    .icon(YeziIcon::Moon),
                                SegmentedOption::new("system", t(locale, "settings.theme_system"))
                                    .icon(YeziIcon::Laptop),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.apply_setting("theme", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            .child(
                settings_row(false, theme)
                    .child(settings_row_label(
                        t(locale, "settings.language_title"),
                        theme,
                    ))
                    .child(
                        SegmentedControl::new(
                            "settings-lang-seg",
                            active_lang,
                            vec![
                                SegmentedOption::new("zh-CN", "简体中文").icon(YeziIcon::Languages),
                                SegmentedOption::new("en-US", "English").icon(YeziIcon::Globe),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.apply_setting("language", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            .child(
                settings_row(false, theme)
                    .child(settings_row_label(t(locale, "settings.ui_scale"), theme))
                    .child(
                        SegmentedControl::new(
                            "settings-scale-seg",
                            active_scale,
                            vec![
                                SegmentedOption::new("100", "100%"),
                                SegmentedOption::new("110", "110%"),
                                SegmentedOption::new("125", "125%"),
                                SegmentedOption::new("150", "150%"),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.apply_setting("ui_scale", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            .child(
                settings_row(true, theme)
                    .child(settings_row_label(t(locale, "settings.font_size"), theme))
                    .child(
                        SegmentedControl::new(
                            "settings-font-seg",
                            active_font,
                            vec![
                                SegmentedOption::new("12", t(locale, "settings.font_size_compact")),
                                SegmentedOption::new(
                                    "14",
                                    t(locale, "settings.font_size_standard"),
                                ),
                                SegmentedOption::new(
                                    "16",
                                    t(locale, "settings.font_size_comfortable"),
                                ),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.apply_setting("font_size", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            );

        settings_section(
            "settings-section-appearance",
            t(locale, "settings.appearance"),
            false,
            theme,
            card_body,
        )
    }
}

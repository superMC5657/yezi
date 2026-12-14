//! 广场投稿预检向导弹窗（`LaunchpadSubmitModal`）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    localized_category_label, FlyoutMenu, FlyoutMenuItem,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::launchpad_submit::{
    build_launchpad_issue_url, build_preview_launchpad_entry, resolve_issue_repo_url,
    validate_custom_icon_url, validate_maker_note, validate_maker_note_en, LaunchpadCategoryKey,
    LaunchpadSubmitForm, LaunchpadTier, MAKER_NOTE_MAX_LENGTH,
};
use crate::views::launchpad::launchpad_card::{
    render_launchpad_card, LaunchpadCardHandlers, LaunchpadCardProps,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Entity,
    FocusHandle, Focusable, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::launchpad::{LaunchpadPreflightResult, PreflightCheckStatus};

pub struct LaunchpadSubmitModal {
    app_store: Entity<AppStore>,
    repo_input: Entity<InputState>,
    app_name_input: Entity<InputState>,
    note_input: Entity<TextareaState>,
    note_en_input: Entity<InputState>,
    custom_icon_input: Entity<InputState>,
    repo_text: String,
    app_name_text: String,
    note_text: String,
    note_en_text: String,
    custom_icon_text: String,
    category: LaunchpadCategoryKey,
    launch_tier: LaunchpadTier,
    checking: bool,
    preflight_seq: u64,
    preflight: Option<LaunchpadPreflightResult>,
    checked_key: String,
    preflight_error: Option<String>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for LaunchpadSubmitModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl LaunchpadSubmitModal {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let repo_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "launchpad.wizard.repo_placeholder"))
        });
        let app_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "launchpad.wizard.app_name_placeholder"))
        });
        let note_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(2)
                .placeholder(t(locale, "launchpad.wizard.maker_note_placeholder"))
        });
        let note_en_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "launchpad.wizard.maker_note_en_placeholder"))
        });
        let custom_icon_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "launchpad.wizard.custom_icon_placeholder"))
        });

        let sub_repo = cx.subscribe_in(&repo_input, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.repo_text = st.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub_name = cx.subscribe_in(
            &app_name_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.app_name_text = st.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_note = cx.subscribe_in(&note_input, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.note_text = st.read(cx).value().to_string();
                cx.notify();
            }
        });
        let sub_note_en = cx.subscribe_in(
            &note_en_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.note_en_text = st.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_icon = cx.subscribe_in(
            &custom_icon_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.custom_icon_text = st.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );

        Self {
            app_store,
            repo_input,
            app_name_input,
            note_input,
            note_en_input,
            custom_icon_input,
            repo_text: String::new(),
            app_name_text: String::new(),
            note_text: String::new(),
            note_en_text: String::new(),
            custom_icon_text: String::new(),
            category: LaunchpadCategoryKey::Dev,
            launch_tier: LaunchpadTier::Free,
            checking: false,
            preflight_seq: 0,
            preflight: None,
            checked_key: String::new(),
            preflight_error: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![sub_repo, sub_name, sub_note, sub_note_en, sub_icon],
        }
    }

    fn current_preflight_key(&self) -> String {
        format!(
            "{}|{}",
            self.repo_text.trim().to_lowercase(),
            self.custom_icon_text.trim()
        )
    }

    pub fn run_preflight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        let raw_repo = self.repo_text.trim().to_string();
        if raw_repo.is_empty() {
            self.preflight_error =
                Some(t(locale, "launchpad.wizard.err_repo_required").to_string());
            cx.notify();
            return;
        }
        let icon_res = validate_custom_icon_url(&self.custom_icon_text);
        let custom_icon = match icon_res {
            Ok(clean) => clean,
            Err(_) => {
                self.preflight_error =
                    Some(t(locale, "launchpad.wizard.err_custom_icon_https").to_string());
                cx.notify();
                return;
            }
        };

        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.preflight_seq += 1;
        let seq = self.preflight_seq;
        let check_key = self.current_preflight_key();
        self.checking = true;
        self.preflight_error = None;
        cx.notify();

        let wh = window.window_handle();
        let icon_arg = (!custom_icon.is_empty()).then_some(custom_icon);
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .preflight_launchpad_submission(&raw_repo, icon_arg.as_deref())
                    .await
            },
            move |this, res, cx| {
                if this.preflight_seq != seq {
                    return;
                }
                this.checking = false;
                match res {
                    Ok(pf) => {
                        let suggested_name = pf.repo_name.clone();
                        this.preflight = Some(pf);
                        this.checked_key = check_key;
                        if this.app_name_text.trim().is_empty() && !suggested_name.is_empty() {
                            this.app_name_text = suggested_name.clone();
                            let input = this.app_name_input.clone();
                            let _ = wh.update(cx, |_, window, cx| {
                                input.update(cx, |s, cx| s.set_value(suggested_name, window, cx));
                            });
                        }
                    }
                    Err(err) => {
                        this.preflight_error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn can_submit(&self) -> bool {
        let Some(pf) = self.preflight.as_ref() else {
            return false;
        };
        if !pf.ok || self.checked_key != self.current_preflight_key() || self.checking {
            return false;
        }
        !self.repo_text.trim().is_empty()
            && !self.app_name_text.trim().is_empty()
            && validate_maker_note(&self.note_text).ok
            && validate_maker_note_en(&self.note_en_text).ok
            && validate_custom_icon_url(&self.custom_icon_text).is_ok()
    }

    pub fn submit_to_github(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit() {
            return;
        }
        let repo_url = resolve_issue_repo_url(&self.repo_text, self.preflight.as_ref());
        let icon_url = validate_custom_icon_url(&self.custom_icon_text).unwrap_or_default();
        let url = build_launchpad_issue_url(
            None,
            &LaunchpadSubmitForm {
                repo_url: &repo_url,
                app_name: &self.app_name_text,
                category: self.category,
                maker_note: &self.note_text,
                maker_note_en: &self.note_en_text,
                launch_tier: self.launch_tier,
                custom_icon_url: &icon_url,
            },
        );
        crate::utils::external::open_external_url(&url, cx);
        self.close(cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}

impl Render for LaunchpadSubmitModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let oauth = self.app_store.read(cx).library.oauth_user.clone();
        let note_val = validate_maker_note(&self.note_text);
        let note_en_val = validate_maker_note_en(&self.note_en_text);
        let icon_val = validate_custom_icon_url(&self.custom_icon_text);
        let preflight_matches =
            self.preflight.is_some() && self.checked_key == self.current_preflight_key();
        let is_stale = self.preflight.is_some() && !preflight_matches;
        let can_submit = self.can_submit();

        let weak_entity = cx.weak_entity();
        let active_cat_label = format!(
            "{} · {}",
            self.category.as_key(),
            localized_category_label(self.category.as_key(), self.category.as_key(), locale)
        );
        let category_items: Vec<FlyoutMenuItem> = LaunchpadCategoryKey::ALL
            .iter()
            .map(|cat| {
                let cat_val = *cat;
                let lbl = format!(
                    "{} · {}",
                    cat.as_key(),
                    localized_category_label(cat.as_key(), cat.as_key(), locale)
                );
                let weak = weak_entity.clone();
                FlyoutMenuItem::action(lbl, move |_, _, cx| {
                    let _ = weak.update(cx, |m, cx| {
                        m.category = cat_val;
                        cx.notify();
                    });
                })
                .checked(self.category == cat_val)
            })
            .collect();
        let category_trigger = Button::new("lp-cat-select")
            .secondary()
            .h(px(30.0))
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().truncate().child(active_cat_label))
                    .child(Icon::new(YeziIcon::ChevronDown).size(px(13.0))),
            );

        let active_tier_label = t(locale, self.launch_tier.i18n_key()).to_string();
        let tier_items: Vec<FlyoutMenuItem> = LaunchpadTier::ALL
            .iter()
            .map(|tier| {
                let tier_val = *tier;
                let weak = weak_entity.clone();
                FlyoutMenuItem::action(t(locale, tier.i18n_key()), move |_, _, cx| {
                    let _ = weak.update(cx, |m, cx| {
                        m.launch_tier = tier_val;
                        cx.notify();
                    });
                })
                .checked(self.launch_tier == tier_val)
            })
            .collect();
        let tier_trigger = Button::new("lp-tier-select")
            .secondary()
            .h(px(30.0))
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(div().truncate().child(active_tier_label))
                    .child(Icon::new(YeziIcon::ChevronDown).size(px(13.0))),
            );

        let field_label = |text: &'static str, required: bool| {
            h_flex()
                .items_center()
                .gap(px(3.0))
                .text_size(theme.typography.sm)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .text_color(palette.text_primary)
                .child(t(locale, text))
                .when(required, |row| {
                    row.child(div().text_color(palette.text_tertiary).child("*"))
                })
        };

        let field_error = |msg: String| {
            h_flex()
                .items_center()
                .gap(px(4.0))
                .text_size(theme.typography.xs)
                .text_color(palette.status_danger)
                .child(
                    Icon::new(YeziIcon::XCircle)
                        .size(px(12.0))
                        .text_color(palette.status_danger),
                )
                .child(msg)
        };

        let note_err = if !self.note_text.is_empty() && !note_val.ok {
            if self.note_text.contains('\n') || self.note_text.contains('\r') {
                Some(t(locale, "launchpad.wizard.err_note_newline").to_string())
            } else if note_val.length > MAKER_NOTE_MAX_LENGTH {
                Some(t(locale, "launchpad.wizard.err_note_too_long").to_string())
            } else {
                Some(t(locale, "launchpad.wizard.err_note_empty").to_string())
            }
        } else {
            None
        };
        let note_en_err = if !self.note_en_text.is_empty() && !note_en_val.ok {
            if self.note_en_text.contains('\n') || self.note_en_text.contains('\r') {
                Some(t(locale, "launchpad.wizard.err_note_en_newline").to_string())
            } else {
                Some(t(locale, "launchpad.wizard.err_note_en_too_long").to_string())
            }
        } else {
            None
        };
        let icon_err = (!self.custom_icon_text.trim().is_empty() && icon_val.is_err())
            .then(|| t(locale, "launchpad.wizard.err_custom_icon_https").to_string());

        let quick_login = oauth.as_ref().map(|u| u.login.clone());
        let repo_input_fill = self.repo_input.clone();

        let left_form = v_flex()
            .flex_grow(1.05)
            .flex_basis(px(0.0))
            .min_w(px(300.0))
            .gap(px(12.0))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(field_label("launchpad.wizard.repo_label", true))
                            .when_some(quick_login, |r, login| {
                                let prefix = format!("@{login}/");
                                let lbl = t_args(
                                    locale,
                                    "launchpad.wizard.quick_fill_login",
                                    &[("login", login.as_str())],
                                );
                                r.child(
                                    Button::new("lp-quick-fill-login")
                                        .secondary()
                                        .xsmall()
                                        .h(px(26.0))
                                        .label(SharedString::from(lbl))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.repo_text = prefix.clone();
                                            repo_input_fill.update(cx, |s, cx| {
                                                s.set_value(prefix.clone(), window, cx);
                                            });
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "launchpad.wizard.repo_hint")),
                    )
                    .child(Input::new(&self.repo_input).h(px(30.0))),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.app_name_label", true))
                    .child(Input::new(&self.app_name_input).h(px(30.0))),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.category_label", false))
                    .child(FlyoutMenu::new(category_trigger).items(category_items)),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(field_label("launchpad.wizard.maker_note_label", true))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(if note_val.length > MAKER_NOTE_MAX_LENGTH {
                                        palette.status_danger
                                    } else {
                                        palette.text_tertiary
                                    })
                                    .child(format!(
                                        "{} / {}",
                                        note_val.length, MAKER_NOTE_MAX_LENGTH
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_h(px(58.0))
                            .child(Textarea::new(&self.note_input)),
                    )
                    .when_some(note_err, |col, err| col.child(field_error(err))),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.maker_note_en_label", false))
                    .child(Input::new(&self.note_en_input).h(px(30.0)))
                    .when_some(note_en_err, |col, err| col.child(field_error(err))),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.launch_tier_label", false))
                    .child(FlyoutMenu::new(tier_trigger).items(tier_items)),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.custom_icon_label", false))
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "launchpad.wizard.custom_icon_hint")),
                    )
                    .child(Input::new(&self.custom_icon_input).h(px(30.0)))
                    .when_some(icon_err, |col, err| col.child(field_error(err))),
            );

        let err_colors = NoticeTone::Error.colors(palette);
        let warn_colors = NoticeTone::Warning.colors(palette);
        let checks_list: Vec<AnyElement> = self
            .preflight
            .as_ref()
            .map(|pf| {
                pf.checks
                    .iter()
                    .map(|item| {
                        let (icon, icon_color, card_bg, card_border, text_color) =
                            match item.status {
                                PreflightCheckStatus::Pass => (
                                    YeziIcon::CheckCircle2,
                                    palette.text_primary,
                                    palette.bg_hover,
                                    palette.border_subtle,
                                    palette.text_secondary,
                                ),
                                PreflightCheckStatus::Warn => (
                                    YeziIcon::AlertTriangle,
                                    palette.status_warning,
                                    warn_colors.background,
                                    warn_colors.border,
                                    palette.text_primary,
                                ),
                                PreflightCheckStatus::Fail => (
                                    YeziIcon::XCircle,
                                    palette.status_danger,
                                    err_colors.background,
                                    palette.status_danger.alpha(0.25),
                                    palette.text_primary,
                                ),
                            };
                        h_flex()
                            .w_full()
                            .p(px(8.0))
                            .items_start()
                            .gap(px(8.0))
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(card_border)
                            .bg(card_bg)
                            .child(
                                Icon::new(icon)
                                    .size(px(14.0))
                                    .text_color(icon_color)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(theme.typography.xs)
                                    .text_color(text_color)
                                    .child(item.detail.clone()),
                            )
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        let resolved_repo = resolve_issue_repo_url(&self.repo_text, self.preflight.as_ref());
        let preview_entry = build_preview_launchpad_entry(
            &LaunchpadSubmitForm {
                repo_url: &resolved_repo,
                app_name: &self.app_name_text,
                category: self.category,
                maker_note: &self.note_text,
                maker_note_en: &self.note_en_text,
                launch_tier: self.launch_tier,
                custom_icon_url: &self.custom_icon_text,
            },
            self.preflight.as_ref(),
            oauth.as_ref(),
        );
        let noop_handler = LaunchpadCardHandlers {
            on_toggle_upvote: Rc::new(|_, _| {}),
            on_toggle_star: Rc::new(|_, _| {}),
            on_open_discussion: Rc::new(|_, _| {}),
            preview_disabled: true,
        };
        let preview_card = render_launchpad_card(
            LaunchpadCardProps {
                entry: &preview_entry,
                section: "wizard-preview",
                star_busy: false,
                focused: false,
                now_ms: 0.0,
                locale,
            },
            &self.app_store,
            &noop_handler,
            cx,
        );

        let right_col = v_flex()
            .flex_grow(1.0)
            .flex_basis(px(0.0))
            .min_w(px(300.0))
            .gap(px(16.0))
            .child(
                v_flex()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(8.0))
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "launchpad.wizard.checks_title")),
                            )
                            .child(
                                Button::new("lp-run-preflight-btn")
                                    .secondary()
                                    .small()
                                    .h(px(28.0))
                                    .icon(Icon::new(YeziIcon::SearchCheck).size(px(13.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        if self.checking {
                                            "launchpad.wizard.running_preflight"
                                        } else {
                                            "launchpad.wizard.run_preflight"
                                        },
                                    )))
                                    .disabled(self.checking)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_preflight(window, cx);
                                    })),
                            ),
                    )
                    .when(is_stale, |col| {
                        col.child(
                            h_flex()
                                .w_full()
                                .p(px(8.0))
                                .items_start()
                                .gap(px(8.0))
                                .rounded(theme.radii.sm)
                                .border_1()
                                .border_color(warn_colors.border)
                                .bg(warn_colors.background)
                                .child(
                                    Icon::new(YeziIcon::AlertTriangle)
                                        .size(px(14.0))
                                        .text_color(palette.status_warning)
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_primary)
                                        .child(t(locale, "launchpad.wizard.rerun_hint")),
                                ),
                        )
                    })
                    .when_some(self.preflight_error.clone(), |col, err| {
                        col.child(
                            h_flex()
                                .w_full()
                                .p(px(8.0))
                                .items_start()
                                .gap(px(8.0))
                                .rounded(theme.radii.sm)
                                .border_1()
                                .border_color(palette.status_danger.alpha(0.25))
                                .bg(err_colors.background)
                                .child(
                                    Icon::new(YeziIcon::XCircle)
                                        .size(px(14.0))
                                        .text_color(palette.status_danger)
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_primary)
                                        .child(err),
                                ),
                        )
                    })
                    .child(if checks_list.is_empty() {
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "launchpad.wizard.checks_empty"))
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .children(checks_list)
                            .into_any_element()
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "launchpad.wizard.preview_title")),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(theme.radii.lg)
                            .border_1()
                            .border_dashed()
                            .border_color(palette.border_default)
                            .bg(palette.bg_hover)
                            .child(preview_card),
                    ),
            );

        let body = h_flex()
            .w_full()
            .gap(px(16.0))
            .items_start()
            .flex_wrap()
            .child(left_form)
            .child(right_col)
            .into_any_element();

        let failed_msg = if preflight_matches && self.preflight.as_ref().is_some_and(|p| !p.ok) {
            Some(t(locale, "launchpad.wizard.err_preflight_failed"))
        } else {
            None
        };

        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().flex_1().min_w_0().when_some(failed_msg, |slot, msg| {
                slot.child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_tertiary)
                        .child(msg),
                )
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("lp-submit-cancel")
                            .secondary()
                            .h(px(30.0))
                            .label(SharedString::from(t(locale, "launchpad.wizard.cancel")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    )
                    .child(
                        Button::new("lp-submit-github")
                            .primary()
                            .h(px(30.0))
                            .icon(Icon::new(YeziIcon::ExternalLink).size(px(13.0)))
                            .label(SharedString::from(t(
                                locale,
                                "launchpad.wizard.submit_github",
                            )))
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_to_github(cx);
                            })),
                    ),
            )
            .into_any_element();

        ModalShell::new("yezi-launchpad-submit-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Xl)
            .max_height_ratio(0.90)
            .padding(px(20.0))
            .title(t(locale, "launchpad.wizard.title"))
            .subtitle(t(locale, "launchpad.wizard.subtitle"))
            .on_close(cx.listener(|this, _, _, cx| {
                this.close(cx);
            }))
            .body(body)
            .footer(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modals::init_keybindings;
    use crate::theme;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::launchpad::{PreflightCheckItem, PreflightCheckKey};

    #[gpui::test]
    fn launchpad_submit_preflight_controls_submit_eligibility(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| LaunchpadSubmitModal::new(st, window, cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        vcx.update(|_window, cx| {
            modal.update(cx, |m, _cx| {
                assert!(!m.can_submit());
                m.repo_text = "acme/demo".into();
                m.app_name_text = "Demo".into();
                m.note_text = "Great tool".into();
                m.checked_key = m.current_preflight_key();
                m.preflight = Some(LaunchpadPreflightResult {
                    ok: true,
                    canonical_id: "acme/demo".into(),
                    forge: "github".into(),
                    forge_host: "github.com".into(),
                    owner: "acme".into(),
                    repo: "demo".into(),
                    repo_name: "Demo".into(),
                    description: "Fast CLI".into(),
                    homepage: None,
                    license: "MIT".into(),
                    latest_version: "v1.0.0".into(),
                    platforms: vec!["windows".into()],
                    installable_asset_count: 1,
                    has_checksum_manifest: true,
                    resolved_icon_url: String::new(),
                    stars: 20,
                    forks: 2,
                    maker_avatar_url: String::new(),
                    already_in_catalog: false,
                    already_in_launchpad: false,
                    checks: vec![PreflightCheckItem {
                        key: PreflightCheckKey::License,
                        status: PreflightCheckStatus::Pass,
                        detail: "MIT allowed".into(),
                    }],
                });
                assert!(m.can_submit());

                // 修改仓库后预检过期，禁止提交直到重新预检
                m.repo_text = "acme/other".into();
                assert!(!m.can_submit());
            });
        });
    }
}

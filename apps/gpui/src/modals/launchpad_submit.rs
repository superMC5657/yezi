//! 广场投稿预检向导弹窗（`LaunchpadSubmitModal`）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{localized_category_label, FlyoutMenu, FlyoutMenuItem};
use crate::i18n::{t, t_args, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::launchpad_submit::{
    build_preview_launchpad_entry, tier_label_key, validate_custom_icon_url, validate_maker_note,
    validate_maker_note_en, LaunchpadCategoryKey, LaunchpadSubmitForm, LaunchpadTier,
    MAKER_NOTE_MAX_LENGTH,
};
use crate::views::launchpad::launchpad_card::{
    render_launchpad_card, LaunchpadCardHandlers, LaunchpadCardProps,
};
use gpui::InteractiveElement as _;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AnyWindowHandle, App, AppContext as _,
    Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{
    Input, InputEditsEvent, InputEvent, InputState, Textarea, TextareaState,
};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::launchpad::submission::LaunchpadIssueTarget;
use yezi_core::launchpad::{parse_preflight_coord, LaunchpadPreflightResult, PreflightCheckStatus};

#[cfg(test)]
type IssueOpener = Box<dyn Fn(&str, &App) -> gpui::Task<bool>>;

pub struct LaunchpadSubmitModal {
    app_store: Entity<AppStore>,
    repo_input: Entity<InputState>,
    app_name_input: Entity<InputState>,
    note_input: Entity<TextareaState>,
    note_en_input: Entity<InputState>,
    discord_input: Entity<InputState>,
    qq_input: Entity<InputState>,
    discord_text: String,
    qq_text: String,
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
    preflight_stale: bool,
    open_failed: bool,
    pending_urls: std::collections::HashSet<String>,
    draft_revision: u64,
    #[cfg(test)]
    issue_opener: IssueOpener,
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
    fn subscribe_text(
        input: &Entity<InputState>,
        set: fn(&mut Self, String),
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(input, move |this, _, ev: &InputEditsEvent, cx| {
            if let Some((_, text)) = ev.edits().last() {
                set(this, text.to_string());
                cx.notify();
            }
        })
    }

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

        let discord_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://discord.gg/…"));
        let qq_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://qm.qq.com/q/…"));
        let sub_discord = Self::subscribe_text(
            &discord_input,
            |m, text| {
                m.discord_text = text;
                m.draft_changed();
            },
            cx,
        );
        let sub_qq = Self::subscribe_text(
            &qq_input,
            |m, text| {
                m.qq_text = text;
                m.draft_changed();
            },
            cx,
        );
        let sub_repo = Self::subscribe_text(&repo_input, Self::set_repo_text, cx);
        let sub_icon = Self::subscribe_text(&custom_icon_input, Self::set_icon_text, cx);
        let sub_name = cx.subscribe_in(
            &app_name_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.app_name_text = st.read(cx).value().to_string();
                    this.draft_changed();
                    cx.notify();
                }
            },
        );
        let sub_note = cx.subscribe_in(&note_input, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.note_text = st.read(cx).value().to_string();
                this.draft_changed();
                cx.notify();
            }
        });
        let sub_note_en = cx.subscribe_in(
            &note_en_input,
            window,
            |this, st, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.note_en_text = st.read(cx).value().to_string();
                    this.draft_changed();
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
            discord_input,
            qq_input,
            discord_text: String::new(),
            qq_text: String::new(),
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
            preflight_stale: false,
            open_failed: false,
            pending_urls: Default::default(),
            draft_revision: 0,
            #[cfg(test)]
            issue_opener: Box::new(|_, _| panic!("unexpected browser launch")),
            preflight_error: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![
                sub_repo,
                sub_name,
                sub_note,
                sub_note_en,
                sub_icon,
                sub_discord,
                sub_qq,
            ],
        }
    }

    fn set_repo_text(&mut self, text: String) {
        if self.repo_text.trim() != text.trim() {
            self.invalidate_preflight();
        }
        self.repo_text = text;
    }

    fn set_icon_text(&mut self, text: String) {
        if self.custom_icon_text.trim() != text.trim() {
            self.invalidate_preflight();
        }
        self.custom_icon_text = text;
    }

    fn draft_changed(&mut self) {
        self.draft_revision += 1;
        self.open_failed = false;
    }

    fn invalidate_preflight(&mut self) {
        // Dropping the receipt and advancing the request sequence prevents A → B → A
        // from reviving either an accepted check or an in-flight response.
        self.preflight_stale |= self.checking || self.preflight.is_some();
        self.preflight_seq += 1;
        self.checking = false;
        self.preflight = None;
        self.preflight_error = None;
        self.draft_changed();
    }

    fn begin_preflight(&mut self, cx: &mut Context<Self>) -> u64 {
        self.draft_changed();
        self.preflight_seq += 1;
        self.checking = true;
        self.preflight = None;
        self.preflight_stale = false;
        self.preflight_error = None;
        cx.notify();
        self.preflight_seq
    }

    fn finish_preflight(
        &mut self,
        seq: u64,
        result: yezi_core::AppResult<LaunchpadPreflightResult>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        if self.preflight_seq != seq {
            return;
        }
        self.checking = false;
        match result {
            Ok(pf) if (pf.ok || !pf.canonical_id.is_empty()) && !self.current_project(&pf) => {
                self.preflight_stale = true;
            }
            Ok(pf) => {
                let suggested_name = pf.repo_name.clone();
                self.preflight = Some(pf);
                if self.app_name_text.trim().is_empty() && !suggested_name.is_empty() {
                    self.app_name_text = suggested_name.clone();
                    let input = self.app_name_input.clone();
                    let _ = window.update(cx, |_, window, cx| {
                        input.update(cx, |s, cx| s.set_value(suggested_name, window, cx));
                    });
                }
            }
            Err(err) => {
                self.preflight_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    pub fn run_preflight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        if self.checking || self.opening_current() {
            return;
        }
        self.open_failed = false;
        let raw_repo = self.repo_text.trim().to_string();
        if raw_repo.is_empty() {
            self.preflight_error =
                Some(t(locale, "launchpad.wizard.err_repo_required").to_string());
            self.repo_input.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }
        let icon_res = validate_custom_icon_url(&self.custom_icon_text);
        let custom_icon = match icon_res {
            Ok(clean) => clean,
            Err(_) => {
                self.preflight_error =
                    Some(t(locale, "launchpad.wizard.err_custom_icon_https").to_string());
                self.custom_icon_input
                    .read(cx)
                    .focus_handle(cx)
                    .focus(window, cx);
                cx.notify();
                return;
            }
        };

        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let seq = self.begin_preflight(cx);

        let wh = window.window_handle();
        let icon_arg = (!custom_icon.is_empty()).then_some(custom_icon);
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .preflight_launchpad_submission(&raw_repo, icon_arg.as_deref())
                    .await
            },
            move |this, res, cx| this.finish_preflight(seq, res, wh, cx),
        )
        .detach();
    }

    fn form(&self) -> LaunchpadSubmitForm {
        LaunchpadSubmitForm {
            repo_url: self.repo_text.clone(),
            app_name: self.app_name_text.clone(),
            category: self.category,
            maker_note: self.note_text.clone(),
            maker_note_en: self.note_en_text.clone(),
            launch_tier: self.launch_tier,
            discord_invite_url: self.discord_text.clone(),
            qq_group_url: self.qq_text.clone(),
            custom_icon_url: self.custom_icon_text.clone(),
        }
    }

    fn current_project(&self, pf: &LaunchpadPreflightResult) -> bool {
        if pf.ok {
            LaunchpadIssueTarget::from(pf).matches(&self.repo_text)
        } else {
            parse_preflight_coord(&self.repo_text).is_some_and(|(_, id)| id == pf.canonical_id)
        }
    }

    fn preflight_passed(&self) -> bool {
        !self.checking
            && self
                .preflight
                .as_ref()
                .is_some_and(|pf| pf.ok && self.current_project(pf))
    }

    fn issue_url(&self) -> Option<String> {
        let preflight = self.preflight.as_ref()?;
        yezi_core::services::build_launchpad_issue_url(
            None,
            &self.form(),
            &LaunchpadIssueTarget::from(preflight),
        )
        .ok()
    }

    fn opening_current(&self) -> bool {
        !self.pending_urls.is_empty()
            && self
                .issue_url()
                .is_some_and(|url| self.pending_urls.contains(&url))
    }

    pub fn can_submit(&self) -> bool {
        self.preflight_passed() && self.form().is_valid() && !self.opening_current()
    }

    pub fn submit_to_github(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit() {
            return;
        }
        let Some(url) = self.issue_url() else {
            self.open_failed = true;
            cx.notify();
            return;
        };
        let navigation = &self.app_store.read(cx).navigation;
        if !matches!(
            navigation.top_modal(),
            Some(crate::stores::OpenModal::LaunchpadSubmit)
        ) {
            return;
        }
        let window_version = navigation.version;
        let revision = self.draft_revision;
        self.pending_urls.insert(url.clone());
        self.open_failed = false;
        cx.notify();
        #[cfg(not(test))]
        let open = crate::utils::external::try_open_external_url(&url, cx);
        #[cfg(test)]
        let open = (self.issue_opener)(&url, cx);
        cx.spawn(async move |this, cx| {
            let opened = open.await;
            let _ = this.update(cx, |modal, cx| {
                modal.pending_urls.remove(&url);
                if modal.draft_revision != revision
                    || modal.app_store.read(cx).navigation.version != window_version
                {
                    cx.notify();
                    return;
                }
                modal.open_failed = !opened;
                if opened {
                    modal.close(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.invalidate_preflight();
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
        let current = self.preflight.as_ref();
        let is_stale = self.preflight_stale;
        let form = self.form();
        let (valid, invites) = form.validation();
        let opening = self.opening_current();
        let can_submit = !opening && self.preflight_passed() && valid;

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
                        if m.category == cat_val {
                            return;
                        }
                        m.category = cat_val;
                        m.draft_changed();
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

        let active_tier_label = t(locale, tier_label_key(self.launch_tier)).to_string();
        let tier_items: Vec<FlyoutMenuItem> = LaunchpadTier::ALL
            .iter()
            .map(|tier| {
                let tier_val = *tier;
                let weak = weak_entity.clone();
                FlyoutMenuItem::action(t(locale, tier_label_key(*tier)), move |_, _, cx| {
                    let _ = weak.update(cx, |m, cx| {
                        if m.launch_tier == tier_val {
                            return;
                        }
                        m.launch_tier = tier_val;
                        m.draft_changed();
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
                                            this.set_repo_text(prefix.clone());
                                            repo_input_fill.update(cx, |s, cx| {
                                                s.set_value(prefix.clone(), window, cx);
                                                s.focus(window, cx);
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
                    .debug_selector(|| "lp-category-field".into())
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
                    .debug_selector(|| "lp-tier-field".into())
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
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.discord_label", false))
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "launchpad.wizard.invite_hint")),
                    )
                    .child(Input::new(&self.discord_input).h(px(30.0)))
                    .when(!invites.discord_valid, |col| {
                        col.child(field_error(
                            t(locale, "launchpad.wizard.err_discord").to_string(),
                        ))
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .child(field_label("launchpad.wizard.qq_label", false))
                    .child(Input::new(&self.qq_input).h(px(30.0)))
                    .when(!invites.qq_valid, |col| {
                        col.child(field_error(
                            t(locale, "launchpad.wizard.err_qq").to_string(),
                        ))
                    }),
            );

        let err_colors = NoticeTone::Error.colors(palette);
        let warn_colors = NoticeTone::Warning.colors(palette);
        let checks_list: Vec<AnyElement> = current
            .map(|pf| {
                pf.checks
                    .iter()
                    .map(|item| {
                        let (icon, icon_color, card_bg, card_border, text_color) = match item.status
                        {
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

        let preview_entry = build_preview_launchpad_entry(&form, current, oauth.as_ref());
        let noop_handler = LaunchpadCardHandlers {
            on_open: Rc::new(|_, _| {}),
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
                upvote_busy: false,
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
                                    .disabled(self.checking || opening)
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

        let failed_msg = if self.open_failed {
            Some(t(locale, "launchpad.wizard.err_open_issue"))
        } else if current.is_some_and(|p| !p.ok) {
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
    use crate::stores::OpenModal;
    use crate::theme;
    use gpui::{TestAppContext, VisualContext as _, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::launchpad::{PreflightCheckItem, PreflightCheckKey};

    fn passing_result() -> LaunchpadPreflightResult {
        LaunchpadPreflightResult {
            ok: true,
            expires_at: i64::MAX,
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
        }
    }

    #[test]
    fn launchpad_submit_coordinates_use_shared_parser() {
        for (raw, expected) in [
            ("@acme/demo", "https://github.com/acme/demo"),
            ("acme/demo.git", "https://github.com/acme/demo"),
            ("cb:acme/demo", "https://codeberg.org/acme/demo"),
            ("gl:acme/demo", "https://gitlab.com/acme/demo"),
            (
                "https://codeberg.org/acme/demo.git?ref=main",
                "https://codeberg.org/acme/demo",
            ),
            (
                "gitea:git.example.org/acme/demo",
                "https://git.example.org/acme/demo",
            ),
        ] {
            let (coord, _) = parse_preflight_coord(raw).unwrap();
            let mut pf = passing_result();
            pf.canonical_id = coord.to_app_id().to_lowercase();
            pf.forge = coord.forge.as_str().into();
            assert_eq!(coord.project_url(), expected);
            pf.forge_host = coord.host;
            pf.owner = coord.owner;
            pf.repo = coord.repo;
            assert!(LaunchpadIssueTarget::from(&pf).matches(raw));
        }
        for bad in [
            "",
            "invalid query",
            "https://user@github.com/acme/demo",
            "acme/..",
        ] {
            assert!(parse_preflight_coord(bad).is_none());
        }
    }

    #[test]
    fn launchpad_submit_preflight_maps_to_native_issue_fixture() {
        use yezi_core::services::build_launchpad_issue_url;

        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/launchpad-submission.json"
        ))
        .unwrap();
        let form: LaunchpadSubmitForm = serde_json::from_value(fixture["form"].clone()).unwrap();
        let ipc: LaunchpadIssueTarget = serde_json::from_value(fixture["target"].clone()).unwrap();
        let (coord, _) = parse_preflight_coord(&form.repo_url).unwrap();
        let mut pf = passing_result();
        pf.forge = coord.forge.as_str().into();
        pf.canonical_id = coord.to_app_id().to_lowercase();
        pf.forge_host = coord.host;
        pf.owner = coord.owner;
        pf.repo = coord.repo;
        pf.resolved_icon_url = ipc.resolved_icon_url.clone();
        let base = fixture["baseIssueUrl"].as_str();
        let gpui = LaunchpadIssueTarget::from(&pf);
        assert_eq!(
            build_launchpad_issue_url(base, &form, &gpui).unwrap(),
            build_launchpad_issue_url(base, &form, &ipc).unwrap()
        );
    }

    fn open_submit(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AppStore>,
        Entity<LaunchpadSubmitModal>,
        VisualTestContext,
    ) {
        let ((store, modal), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                init_keybindings(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| s.open_modal(OpenModal::LaunchpadSubmit, cx));
                let modal = cx.new(|cx| LaunchpadSubmitModal::new(store.clone(), window, cx));
                ((store, modal.clone()), Root::new(modal, window, cx))
            });
        let vcx = VisualTestContext::from_window(handle.into(), cx);
        (store, modal, vcx)
    }

    fn draw(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn check(
        modal: &Entity<LaunchpadSubmitModal>,
        vcx: &mut VisualTestContext,
        result: LaunchpadPreflightResult,
    ) {
        let window = vcx.window_handle();
        modal.update(vcx, |m, cx| {
            let seq = m.begin_preflight(cx);
            m.finish_preflight(seq, Ok(result), window, cx);
        });
        draw(vcx);
    }

    type PendingOpens =
        std::rc::Rc<std::cell::RefCell<Vec<(String, tokio::sync::oneshot::Sender<bool>)>>>;

    fn delay_browser(
        modal: &Entity<LaunchpadSubmitModal>,
        vcx: &mut VisualTestContext,
    ) -> PendingOpens {
        let calls = PendingOpens::default();
        let pending = calls.clone();
        modal.update(vcx, |m, _| {
            m.issue_opener = Box::new(move |url, cx| {
                let (tx, rx) = tokio::sync::oneshot::channel();
                pending.borrow_mut().push((url.to_string(), tx));
                cx.background_executor()
                    .spawn(async move { rx.await.unwrap_or(false) })
            });
        });
        calls
    }

    fn ready_modal(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AppStore>,
        Entity<LaunchpadSubmitModal>,
        VisualTestContext,
    ) {
        let (store, modal, mut vcx) = open_submit(cx);
        modal.update(&mut vcx, |m, _| {
            m.repo_text = "acme/demo".into();
            m.app_name_text = "Demo".into();
            m.note_text = "Great tool".into();
        });
        check(&modal, &mut vcx, passing_result());
        (store, modal, vcx)
    }

    fn other_result() -> LaunchpadPreflightResult {
        LaunchpadPreflightResult {
            canonical_id: "acme/other".into(),
            repo: "other".into(),
            repo_name: "Other".into(),
            ..passing_result()
        }
    }

    #[gpui::test]
    fn submission_rejects_another_project_receipt_or_one_after_cancel(cx: &mut TestAppContext) {
        let (store, modal, mut vcx) = open_submit(cx);
        let window = vcx.window_handle();
        modal.update(&mut vcx, |m, _| m.set_repo_text("acme/demo".into()));
        check(&modal, &mut vcx, other_result());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.preflight.is_none() && m.preflight_stale && m.app_name_text.is_empty());
            m.submit_to_github(cx);
            let first = m.begin_preflight(cx);
            m.close(cx);
            m.finish_preflight(first, Ok(passing_result()), window, cx);
            assert!(m.preflight.is_none());
        });
        assert!(!store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
    }

    #[gpui::test]
    fn submission_validates_expiry_and_project_metadata(cx: &mut TestAppContext) {
        let (_, modal, mut vcx) = ready_modal(cx);
        for receipt in [
            LaunchpadPreflightResult {
                expires_at: 1,
                ..passing_result()
            },
            LaunchpadPreflightResult {
                forge_host: String::new(),
                ..passing_result()
            },
            LaunchpadPreflightResult {
                forge: "gitea".into(),
                ..passing_result()
            },
            LaunchpadPreflightResult {
                repo: "other".into(),
                ..passing_result()
            },
        ] {
            check(&modal, &mut vcx, receipt);
            modal.read_with(&vcx, |m, _| assert!(m.preflight_stale && !m.can_submit()));
        }
    }

    #[gpui::test]
    fn browser_receipts_do_not_touch_a_draft_after_text_edits(cx: &mut TestAppContext) {
        let (store, modal, mut vcx) = ready_modal(cx);
        let calls = delay_browser(&modal, &mut vcx);
        for opened in [true, false] {
            let suffix = if opened { "A" } else { "B" };
            let inputs = modal.read_with(&vcx, |m, _| {
                [
                    (m.app_name_input.clone(), format!("Tool {suffix}")),
                    (m.note_en_input.clone(), format!("English {suffix}")),
                    (
                        m.discord_input.clone(),
                        format!("https://discord.gg/{suffix}"),
                    ),
                    (m.qq_input.clone(), format!("https://qm.qq.com/q/{suffix}")),
                    (
                        m.custom_icon_input.clone(),
                        format!("https://example.test/{suffix}.png"),
                    ),
                    (m.repo_input.clone(), format!("acme/demo{suffix}")),
                ]
            });
            for (input, value) in inputs {
                let revision = modal.update(&mut vcx, |m, cx| {
                    m.submit_to_github(cx);
                    m.draft_revision
                });
                let (_, pending) = calls.borrow_mut().remove(0);
                vcx.update(|window, cx| {
                    input.update(cx, |st, cx| st.replace_all(value.clone(), window, cx))
                });
                pending.send(opened).unwrap();
                draw(&mut vcx);
                modal.read_with(&vcx, |m, cx| {
                    assert!(m.draft_revision > revision && !m.open_failed);
                    assert_eq!(input.read(cx).value().as_str(), value);
                });
                assert_eq!(
                    store.read_with(&vcx, |s, _| s.navigation.top_modal().cloned()),
                    Some(OpenModal::LaunchpadSubmit)
                );
                if !modal.read_with(&vcx, |m, _| m.can_submit()) {
                    modal.update(&mut vcx, |m, _| m.set_repo_text("acme/demo".into()));
                    check(&modal, &mut vcx, passing_result());
                }
            }
        }
    }

    #[gpui::test]
    fn delayed_browser_receipts_ignore_navigation_and_popped_overlays(cx: &mut TestAppContext) {
        use crate::stores::ViewType;
        let (store, modal, mut vcx) = ready_modal(cx);
        let calls = delay_browser(&modal, &mut vcx);
        for opened in [true, false] {
            for action in ["page", "overlay", "reopen"] {
                modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
                store.update(&mut vcx, |s, cx| {
                    if action == "page" {
                        s.navigate(ViewType::Settings, cx);
                        s.navigate(ViewType::Launchpad, cx);
                    } else if action == "reopen" {
                        s.close_top_modal(cx);
                        s.open_modal(OpenModal::LaunchpadSubmit, cx);
                    } else {
                        s.open_modal(OpenModal::RulesManager, cx);
                        s.close_top_modal(cx);
                    }
                });
                calls.borrow_mut().remove(0).1.send(opened).unwrap();
                draw(&mut vcx);
                assert_eq!(
                    store.read_with(&vcx, |s, _| s.navigation.top_modal().cloned()),
                    Some(OpenModal::LaunchpadSubmit)
                );
                modal.read_with(&vcx, |m, _| assert!(!m.open_failed && m.can_submit()));
            }
        }
    }

    #[gpui::test]
    fn menu_reselection_and_reverting_edits_do_not_duplicate_browser_opens(
        cx: &mut TestAppContext,
    ) {
        let (store, modal, mut vcx) = ready_modal(cx);
        vcx.simulate_resize(gpui::size(px(1300.), px(1100.)));
        let calls = delay_browser(&modal, &mut vcx);
        let choose = |vcx: &mut VisualTestContext, field: &'static str, keys: &str| {
            draw(vcx);
            let bounds = vcx.debug_bounds(field).unwrap();
            vcx.simulate_click(
                gpui::point(bounds.center().x, bounds.bottom() - px(12.)),
                gpui::Modifiers::none(),
            );
            draw(vcx);
            assert!(vcx.debug_bounds("flyout-menu").is_some(), "{field}");
            vcx.simulate_keystrokes(keys);
            draw(vcx);
        };
        for field in ["lp-category-field", "lp-tier-field"] {
            for opened in [true, false] {
                modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
                let original = modal.read_with(&vcx, |m, _| m.draft_revision);
                choose(&mut vcx, field, "enter");
                vcx.update(|window, cx| {
                    modal.update(cx, |m, cx| {
                        m.run_preflight(window, cx);
                        m.submit_to_github(cx);
                        assert_eq!(m.draft_revision, original);
                        assert!(!m.can_submit());
                    })
                });
                choose(&mut vcx, field, "down enter");
                modal.read_with(&vcx, |m, _| {
                    assert!(m.can_submit() && m.draft_revision > original)
                });
                choose(&mut vcx, field, "up enter");
                modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
                assert_eq!(calls.borrow().len(), 1);
                calls.borrow_mut().remove(0).1.send(opened).unwrap();
                draw(&mut vcx);
                assert!(store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
                modal.read_with(&vcx, |m, _| assert!(!m.open_failed && m.can_submit()));
            }
        }
    }

    #[gpui::test]
    fn delayed_browser_success_cannot_close_an_edited_or_reopened_submission(
        cx: &mut TestAppContext,
    ) {
        let (store, modal, mut vcx) = ready_modal(cx);
        let calls = delay_browser(&modal, &mut vcx);

        modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
        vcx.update(|window, cx| {
            let input = modal.read(cx).note_input.clone();
            input.update(cx, |s, cx| s.replace_all("second", window, cx));
        });
        modal.read_with(&vcx, |m, _| assert_eq!(m.note_text, "second"));
        let (url, first) = calls.borrow_mut().remove(0);
        assert!(url.contains("maker_note=Great+tool"));
        first.send(true).unwrap();
        draw(&mut vcx);
        assert!(store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.note_text, "second");
            m.submit_to_github(cx);
            m.submit_to_github(cx);
        });
        assert_eq!(calls.borrow().len(), 1);
        let (url, pending) = calls.borrow_mut().remove(0);
        assert!(url.contains("maker_note=second"));
        store.update(&mut vcx, |s, cx| {
            s.close_top_modal(cx);
            s.open_modal(OpenModal::LaunchpadSubmit, cx);
        });
        pending.send(true).unwrap();
        draw(&mut vcx);
        assert!(store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
    }

    #[gpui::test]
    fn delayed_browser_success_does_not_dismiss_a_new_detail(cx: &mut TestAppContext) {
        let (store, modal, mut vcx) = ready_modal(cx);
        let calls = delay_browser(&modal, &mut vcx);
        modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
        store.update(&mut vcx, |s, cx| {
            s.replace_or_open_app_detail("acme/other".into(), false, cx)
        });
        calls.borrow_mut().remove(0).1.send(true).unwrap();
        draw(&mut vcx);
        store.read_with(&vcx, |s, _| {
            assert!(matches!(s.navigation.modal_stack.as_slice(),
                [OpenModal::LaunchpadSubmit, OpenModal::AppDetail { app_id, .. }] if app_id == "acme/other"));
        });
        modal.read_with(&vcx, |m, _| assert!(m.pending_urls.is_empty()));
    }

    #[gpui::test]
    fn delayed_browser_failure_is_scoped_to_the_current_attempt(cx: &mut TestAppContext) {
        let (store, modal, mut vcx) = ready_modal(cx);
        let calls = delay_browser(&modal, &mut vcx);
        modal.update(&mut vcx, |m, cx| {
            m.submit_to_github(cx);
            m.set_repo_text("acme/other".into());
        });
        let (_, old) = calls.borrow_mut().remove(0);
        check(&modal, &mut vcx, other_result());
        modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
        let (url, attempt) = calls.borrow_mut().remove(0);
        assert!(url.contains("repo_url=https%3A%2F%2Fgithub.com%2Facme%2Fother"));
        attempt.send(false).unwrap();
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            assert!(m.open_failed);
            m.submit_to_github(cx);
        });
        let (_, retry) = calls.borrow_mut().remove(0);
        retry.send(true).unwrap();
        draw(&mut vcx);
        assert!(!store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
        old.send(false).unwrap();
        draw(&mut vcx);
        modal.read_with(&vcx, |m, _| assert!(!m.open_failed));
    }

    #[gpui::test]
    fn launchpad_submit_edits_invalidate_preview_and_failed_open_keeps_form(
        cx: &mut TestAppContext,
    ) {
        let (store, modal, mut vcx) = open_submit(cx);
        let calls = delay_browser(&modal, &mut vcx);
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.discord_input.update(cx, |s, cx| {
                    s.replace_all("https://discord.gg/CaSe", window, cx)
                });
                m.qq_input.update(cx, |s, cx| {
                    s.replace_all("https://qm.qq.com/q/Q_1", window, cx)
                });
                m.run_preflight(window, cx);
                assert!(m.repo_input.read(cx).focus_handle(cx).is_focused(window));
                m.repo_input
                    .update(cx, |s, cx| s.replace_all("@acme/demo", window, cx));
                m.custom_icon_input.update(cx, |s, cx| {
                    s.replace_all("http://bad.test/icon.png", window, cx)
                });
            })
        });
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.run_preflight(window, cx);
                assert!(m
                    .custom_icon_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window));
                m.custom_icon_input.update(cx, |s, cx| {
                    s.replace_all("https://bad.test/icon.png", window, cx)
                });
            })
        });
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.app_name_text = "Demo + 测试".into();
                m.note_text = "Great  tool".into();
                let mut pf = passing_result();
                pf.resolved_icon_url = "https://fallback.test/logo.png".into();
                m.preflight = Some(pf);
                assert!(m.can_submit());
                m.repo_input
                    .update(cx, |s, cx| s.replace_all("@acme/DEMO", window, cx));
            })
        });
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                assert!(m.preflight.is_none());
                m.submit_to_github(cx);
                assert!(calls.borrow().is_empty());
                m.repo_input
                    .update(cx, |s, cx| s.replace_all(" @acme/demo ", window, cx));
            })
        });
        modal.update(&mut vcx, |m, cx| {
            // Returning to the original coordinate does not revive its accepted preview.
            assert!(m.preflight.is_none());
            assert!(m.preflight_stale);
            m.submit_to_github(cx);
            assert!(calls.borrow().is_empty());

            let mut fresh = passing_result();
            fresh.resolved_icon_url = "https://fallback.test/logo.png".into();
            m.preflight = Some(fresh);
            let original = std::mem::replace(&mut m.qq_text, "https://qm.qq.com/q/x?bad".into());
            assert!(!m.can_submit());
            m.qq_text = original;
            m.submit_to_github(cx);
        });
        let (url, opened) = calls.borrow_mut().remove(0);
        assert!(url.contains("custom_icon_url=https%3A%2F%2Ffallback.test%2Flogo.png"));
        assert!(url.contains("discord_invite_url=https%3A%2F%2Fdiscord.gg%2FCaSe"));
        assert!(url.contains("qq_group_url=https%3A%2F%2Fqm.qq.com%2Fq%2FQ_1"));
        assert!(!url.contains("bad.test"));
        assert!(url.contains("maker_note=Great+tool"));
        assert!(url.contains("app_name=Demo+%2B+"));
        opened.send(false).unwrap();
        draw(&mut vcx);
        modal.read_with(&vcx, |m, _| {
            assert!(m.open_failed);
            assert!(m.can_submit());
            assert_eq!(m.note_text, "Great  tool");
        });
        assert!(store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
        modal.update(&mut vcx, |m, cx| m.submit_to_github(cx));
        calls.borrow_mut().remove(0).1.send(true).unwrap();
        draw(&mut vcx);
        assert!(!store.read_with(&vcx, |s, _| s.navigation.has_open_modal()));
    }

    #[gpui::test]
    fn launchpad_submit_edit_events_drop_late_checks_and_do_not_resurrect_preview(
        cx: &mut TestAppContext,
    ) {
        let (modal, window) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                init_keybindings(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);

                let modal = cx.new(|cx| LaunchpadSubmitModal::new(store, window, cx));

                (modal.clone(), Root::new(modal, window, cx))
            });
        let window = window.into();
        let mut vcx = VisualTestContext::from_window(window, cx);
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.note_text = "Great tool".into();
                m.repo_input
                    .update(cx, |s, cx| s.replace_all("acme/demo", window, cx));
                m.custom_icon_input.update(cx, |s, cx| {
                    s.replace_all("https://example.test/first.png", window, cx);
                });
            })
        });
        let old = modal.update(&mut vcx, |m, cx| m.begin_preflight(cx));
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                // Queue A → B → A together; a latest-value-only listener would
                // see A for both events and keep the outdated request alive.
                m.repo_input.update(cx, |s, cx| {
                    s.replace_all("acme/other", window, cx);
                    s.replace_all("acme/demo", window, cx);
                });
            })
        });
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.repo_text, "acme/demo");
            assert!(m.preflight_stale);
            let fresh = m.begin_preflight(cx);
            let mut delayed = passing_result();
            delayed.license = "MITNC-1.0".into();
            delayed
                .checks
                .iter_mut()
                .find(|c| c.key == PreflightCheckKey::License)
                .unwrap()
                .status = PreflightCheckStatus::Warn;
            m.finish_preflight(old, Ok(delayed), window, cx);
            assert!(m.checking, "late receipt must not clear the new busy state");
            assert!(m.preflight.is_none());
            assert!(m.app_name_text.is_empty(), "stale result must not autofill");
            m.finish_preflight(fresh, Ok(passing_result()), window, cx);
            assert!(m.can_submit());
        });
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.custom_icon_input.update(cx, |s, cx| {
                    s.replace_all("https://example.test/second.png", window, cx);
                    s.replace_all("https://example.test/first.png", window, cx);
                });
            })
        });
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.custom_icon_text, "https://example.test/first.png");
            assert!(m.preflight_stale);
            assert!(m.preflight.is_none());
            assert!(!m.can_submit());
            let checked = m.begin_preflight(cx);
            m.finish_preflight(checked, Ok(passing_result()), window, cx);
            assert!(m.can_submit());
        });
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.repo_input
                    .update(cx, |s, cx| s.replace_all(" acme/demo ", window, cx));
            })
        });
        modal.update(&mut vcx, |m, cx| {
            assert!(
                m.can_submit(),
                "trim-only edit leaves the checked input unchanged"
            );
            let retry = m.begin_preflight(cx);
            assert!(m.preflight.is_none());
            m.finish_preflight(retry, Err(yezi_core::AppError::new("offline")), window, cx);
            assert!(!m.can_submit());
            assert!(m
                .preflight_error
                .as_deref()
                .is_some_and(|err| err.contains("offline")));
            let retry = m.begin_preflight(cx);
            m.finish_preflight(retry, Ok(passing_result()), window, cx);
            assert!(m.can_submit());
        });
    }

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
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| LaunchpadSubmitModal::new(st, window, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        vcx.update(|_window, cx| {
            modal.update(cx, |m, _cx| {
                assert!(!m.can_submit());
                m.repo_text = "acme/demo".into();
                m.app_name_text = "Demo".into();
                m.note_text = "Great tool".into();
                m.preflight = Some(passing_result());
                assert!(m.can_submit());
                let result = m.preflight.as_mut().unwrap();
                result.license = "MITNC-1.0".into();
                result
                    .checks
                    .iter_mut()
                    .find(|c| c.key == PreflightCheckKey::License)
                    .unwrap()
                    .status = PreflightCheckStatus::Warn;
                assert!(m.can_submit());
                m.note_text = "line 1\nline 2".into();
                assert!(!m.can_submit());
                m.note_text = "Great tool".into();
                m.checking = true;
                assert!(!m.can_submit());
                m.checking = false;
                m.preflight.as_mut().unwrap().ok = false;
                assert!(!m.can_submit());
                m.preflight.as_mut().unwrap().ok = true;

                // 修改仓库后预检过期，禁止提交直到重新预检
                m.set_repo_text("acme/other".into());
                assert!(!m.can_submit());
            });
        });
    }
}

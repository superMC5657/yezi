//! 收录草稿表单（`PendingDraftForm`）：
//! 1. Section A 必选区（仓库托管源 + owner/repo + 自动补全、应用名、官方 10 分类、简介、OSI 协议实时门禁、官方主页、平台多选）；
//! 2. Section B 补充信息 / Section C 运行配置可折叠持久段（写入 `ui.pending.section_prefs`）；
//! 3. 「保存草稿」「收录进本地」「删除（二次确认）」全状态触发与行内校验错误提示。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineConfirmState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::pending::draft_model::{
    csv_to_list, expected_canonical_id, forge_from_item_id, format_identifiers_text, list_to_csv,
    make_blank_draft_item, parse_identifiers_text, parse_pending_section_prefs,
    serialize_pending_section_prefs, validate_for_draft, validate_for_submit, PendingSectionPrefs,
    ValidationErrors, PENDING_SECTIONS_PREF_KEY, PRESET_CATEGORIES, SUPPORTED_PLATFORM_CHOICES,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use yezi_core::db::custom_apps::is_allowed_license;
use yezi_core::forge::ForgeType;
use yezi_core::github::models::CatalogItem;
use yezi_core::services::catalog_custom::{get_license_allowlist, LicenseAllowlist};

/// 按序列化值比较两份草稿（`identifiers` 为无序映射，逐字段比较需忽略其迭代顺序）。
pub fn catalog_items_differ(a: &CatalogItem, b: &CatalogItem) -> bool {
    serde_json::to_value(a).ok() != serde_json::to_value(b).ok()
}

pub struct PendingDraftForm {
    app_store: Entity<AppStore>,
    editing_item: CatalogItem,
    is_new_draft: bool,
    forge: ForgeType,
    section_prefs: PendingSectionPrefs,
    allowlist: LicenseAllowlist,
    errors: ValidationErrors,
    feedback: Entity<FeedbackState>,
    /// 最近一次载入/保存时的表单快照，用于脏态判定。
    clean_snapshot: CatalogItem,
    autofilling: bool,
    collecting: bool,
    delete_confirm: Entity<InlineConfirmState>,

    forge_host_input: Entity<InputState>,
    owner_input: Entity<InputState>,
    repo_input: Entity<InputState>,
    name_input: Entity<InputState>,
    category_name_input: Entity<InputState>,
    description_input: Entity<InputState>,
    license_input: Entity<InputState>,
    homepage_input: Entity<InputState>,

    // Section B
    default_version_input: Entity<InputState>,
    description_en_input: Entity<InputState>,
    icon_input: Entity<InputState>,
    aliases_input: Entity<InputState>,
    alternatives_input: Entity<InputState>,
    publishers_input: Entity<InputState>,

    // Section C
    identifiers_input: Entity<TextareaState>,
    install_dirs_input: Entity<InputState>,
    search_subdirs_input: Entity<InputState>,

    _subscriptions: Vec<Subscription>,
}

impl PendingDraftForm {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let section_prefs = YeziGlobal::try_global(cx)
            .and_then(|g| {
                g.core
                    .settings()
                    .ui_prefs_get(PENDING_SECTIONS_PREF_KEY)
                    .ok()
                    .flatten()
            })
            .map(|raw| parse_pending_section_prefs(Some(raw.as_str())))
            .unwrap_or_default();

        let allowlist = get_license_allowlist();
        let delete_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));

        let forge_host_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("gitea.example.com"));
        let owner_input = cx.new(|cx| InputState::new(window, cx).placeholder("owner"));
        let repo_input = cx.new(|cx| InputState::new(window, cx).placeholder("repo"));
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.name"))
        });
        let category_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.category_name"))
        });
        let description_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.description"))
        });
        let license_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("MIT / Apache-2.0"));
        let homepage_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://..."));

        let default_version_input = cx.new(|cx| InputState::new(window, cx).placeholder("v1.0.0"));
        let description_en_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "pending.placeholders.description_en"))
        });
        let icon_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://..."));
        let aliases_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.csv"))
        });
        let alternatives_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.csv"))
        });
        let publishers_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.csv"))
        });

        let identifiers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t(locale, "pending.identifiers_hint"))
                .auto_grow(3, 8)
        });
        let install_dirs_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.csv"))
        });
        let search_subdirs_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "pending.placeholders.csv"))
        });

        let mut subs = Vec::new();
        for inp in [
            &forge_host_input,
            &owner_input,
            &repo_input,
            &name_input,
            &category_name_input,
            &description_input,
            &license_input,
            &homepage_input,
            &default_version_input,
            &description_en_input,
            &icon_input,
            &aliases_input,
            &alternatives_input,
            &publishers_input,
            &install_dirs_input,
            &search_subdirs_input,
        ] {
            let sub = cx.subscribe(inp, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_fields_from_inputs(cx);
                    cx.notify();
                }
            });
            subs.push(sub);
        }
        subs.push(
            cx.subscribe(&identifiers_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_fields_from_inputs(cx);
                    cx.notify();
                }
            }),
        );
        subs.push(cx.observe(&delete_confirm, |_, _, cx| cx.notify()));
        let feedback = cx.new(|_| FeedbackState::new());
        subs.push(cx.observe(&feedback, |_, _, cx| cx.notify()));

        Self {
            app_store,
            editing_item: make_blank_draft_item(),
            is_new_draft: true,
            forge: ForgeType::GitHub,
            section_prefs,
            allowlist,
            errors: ValidationErrors::default(),
            feedback,
            clean_snapshot: make_blank_draft_item(),
            autofilling: false,
            collecting: false,
            delete_confirm,
            forge_host_input,
            owner_input,
            repo_input,
            name_input,
            category_name_input,
            description_input,
            license_input,
            homepage_input,
            default_version_input,
            description_en_input,
            icon_input,
            aliases_input,
            alternatives_input,
            publishers_input,
            identifiers_input,
            install_dirs_input,
            search_subdirs_input,
            _subscriptions: subs,
        }
    }

    pub fn current_item(&self) -> &CatalogItem {
        &self.editing_item
    }

    pub fn is_new_draft(&self) -> bool {
        self.is_new_draft
    }

    /// 表单是否存在未保存的修改（相对最近一次载入/保存快照）。
    pub fn is_dirty(&self) -> bool {
        catalog_items_differ(&self.editing_item, &self.clean_snapshot)
    }

    /// 在表单行内显示一条反馈（`Success`/`Info` 自动消失）。
    pub fn show_feedback(
        &mut self,
        tone: NoticeTone,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    pub fn load_item(
        &mut self,
        item: CatalogItem,
        is_new_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (forge, host) = forge_from_item_id(&item.id);
        self.editing_item = item.clone();
        self.is_new_draft = is_new_draft;
        self.forge = forge;
        self.errors = ValidationErrors::default();
        self.feedback.update(cx, |f, cx| f.clear(cx));
        self.delete_confirm.update(cx, |t, cx| t.reset(cx));
        self.write_inputs_from_item(&item, host.unwrap_or_default(), window, cx);
        self.sync_fields_from_inputs(cx);
        self.clean_snapshot = self.editing_item.clone();
        cx.notify();
    }

    /// 将条目全部 17 个文本字段回写到对应 `InputState`（宿主单独传入）。
    fn write_inputs_from_item(
        &self,
        item: &CatalogItem,
        forge_host: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text_fields: [(&Entity<InputState>, String); 16] = [
            (&self.forge_host_input, forge_host),
            (&self.owner_input, item.owner.clone()),
            (&self.repo_input, item.repo.clone()),
            (&self.name_input, item.name.clone()),
            (&self.category_name_input, item.category_name.clone()),
            (&self.description_input, item.description.clone()),
            (&self.license_input, item.license.clone()),
            (
                &self.homepage_input,
                item.homepage.clone().unwrap_or_default(),
            ),
            (&self.default_version_input, item.default_version.clone()),
            (
                &self.description_en_input,
                item.description_en.clone().unwrap_or_default(),
            ),
            (&self.icon_input, item.icon.clone()),
            (&self.aliases_input, list_to_csv(&item.aliases)),
            (&self.alternatives_input, list_to_csv(&item.alternatives)),
            (&self.publishers_input, list_to_csv(&item.publishers)),
            (&self.install_dirs_input, list_to_csv(&item.install_dirs)),
            (
                &self.search_subdirs_input,
                list_to_csv(&item.search_subdirs),
            ),
        ];
        for (input, value) in text_fields {
            input.update(cx, |i, cx| i.set_value(value, window, cx));
        }
        let idents = format_identifiers_text(&item.identifiers);
        self.identifiers_input
            .update(cx, |i, cx| i.set_value(idents, window, cx));
    }

    fn sync_fields_from_inputs(&mut self, cx: &App) {
        let owner = self.owner_input.read(cx).value().trim().to_string();
        let repo = self.repo_input.read(cx).value().trim().to_string();
        let host = self.forge_host_input.read(cx).value().trim().to_string();

        self.editing_item.owner = owner.clone();
        self.editing_item.repo = repo.clone();
        self.editing_item.id = expected_canonical_id(
            self.forge,
            if host.is_empty() {
                None
            } else {
                Some(host.as_str())
            },
            &owner,
            &repo,
        );
        self.editing_item.name = self.name_input.read(cx).value().to_string();
        self.editing_item.category_name = self.category_name_input.read(cx).value().to_string();
        self.editing_item.description = self.description_input.read(cx).value().to_string();
        self.editing_item.license = self.license_input.read(cx).value().trim().to_string();
        let hp = self.homepage_input.read(cx).value().trim().to_string();
        self.editing_item.homepage = if hp.is_empty() { None } else { Some(hp) };

        self.editing_item.default_version = self
            .default_version_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let den = self
            .description_en_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        self.editing_item.description_en = if den.is_empty() { None } else { Some(den) };
        self.editing_item.icon = self.icon_input.read(cx).value().trim().to_string();
        self.editing_item.aliases = csv_to_list(self.aliases_input.read(cx).value().as_ref());
        self.editing_item.alternatives =
            csv_to_list(self.alternatives_input.read(cx).value().as_ref());
        self.editing_item.publishers = csv_to_list(self.publishers_input.read(cx).value().as_ref());

        self.editing_item.identifiers =
            parse_identifiers_text(self.identifiers_input.read(cx).value().as_ref());
        self.editing_item.install_dirs =
            csv_to_list(self.install_dirs_input.read(cx).value().as_ref());
        self.editing_item.search_subdirs =
            csv_to_list(self.search_subdirs_input.read(cx).value().as_ref());
    }

    fn toggle_section(&mut self, which: char, cx: &mut Context<Self>) {
        match which {
            'b' => self.section_prefs.b = !self.section_prefs.b,
            'c' => self.section_prefs.c = !self.section_prefs.c,
            _ => return,
        }
        if let Some(global) = YeziGlobal::try_global(cx) {
            let json = serialize_pending_section_prefs(&self.section_prefs);
            let _ = global
                .core
                .settings()
                .ui_prefs_set(PENDING_SECTIONS_PREF_KEY, &json);
        }
        cx.notify();
    }

    fn toggle_platform(&mut self, platform: &str, cx: &mut Context<Self>) {
        let mut set: BTreeSet<String> = self
            .editing_item
            .platforms
            .iter()
            .map(|s| s.to_lowercase())
            .collect();
        if set.contains(platform) {
            set.remove(platform);
        } else {
            set.insert(platform.to_string());
        }
        self.editing_item.platforms = set.into_iter().collect();
        cx.notify();
    }

    fn handle_autofill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_fields_from_inputs(cx);
        let id = self.editing_item.id.clone();
        if id.trim().is_empty() {
            let locale = Locale::current(cx);
            self.errors = validate_for_draft(&self.editing_item);
            self.show_feedback(
                NoticeTone::Warning,
                t(locale, "pending.errors.id_required"),
                cx,
            );
            cx.notify();
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let window_handle = window.window_handle();
        self.autofilling = true;
        self.feedback.update(cx, |f, cx| f.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.detail().get_app_details(&id, false).await },
            move |this, res, cx| {
                this.autofilling = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(detail) => {
                        if this.editing_item.name.trim().is_empty() {
                            this.editing_item.name = detail.core.name.clone();
                        }
                        if this.editing_item.description.trim().is_empty() {
                            this.editing_item.description = detail.core.description.clone();
                        }
                        if this
                            .editing_item
                            .description_en
                            .as_deref()
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                        {
                            this.editing_item.description_en = detail.core.description_en.clone();
                        }
                        if this
                            .editing_item
                            .homepage
                            .as_deref()
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                        {
                            this.editing_item.homepage = detail.core.homepage.clone();
                        }
                        if this.editing_item.license.trim().is_empty() {
                            this.editing_item.license = detail.core.license.clone();
                        }
                        if this.editing_item.icon.trim().is_empty() {
                            this.editing_item.icon = detail.core.icon.clone();
                        }
                        if this.editing_item.default_version.trim().is_empty() {
                            this.editing_item.default_version = detail.core.latest_version.clone();
                        }
                        if !detail.core.platforms.is_empty() {
                            this.editing_item.platforms = detail.core.platforms.clone();
                        }
                        this.show_feedback(
                            NoticeTone::Success,
                            t(locale, "pending.autofill_ok"),
                            cx,
                        );
                        let merged = this.editing_item.clone();
                        let host = this.forge_host_input.read(cx).value().to_string();
                        cx.spawn(async move |weak, cx| {
                            let _ = cx.update_window(window_handle, |_, window, cx| {
                                let _ = weak.update(cx, |form, cx| {
                                    form.write_inputs_from_item(&merged, host, window, cx);
                                    form.sync_fields_from_inputs(cx);
                                    cx.notify();
                                });
                            });
                        })
                        .detach();
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.show_feedback(
                            NoticeTone::Error,
                            t_args(
                                locale,
                                "pending.autofill_failed",
                                &[("error", msg.as_str())],
                            ),
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn handle_save_draft(&mut self, cx: &mut Context<Self>) {
        self.sync_fields_from_inputs(cx);
        let errors = validate_for_draft(&self.editing_item);
        let locale = Locale::current(cx);
        if !errors.is_empty() {
            self.errors = errors;
            self.show_feedback(NoticeTone::Warning, t(locale, "pending.fix_errors"), cx);
            cx.notify();
            return;
        }
        self.errors = ValidationErrors::default();
        let item = self.editing_item.clone();
        self.is_new_draft = false;
        self.clean_snapshot = item.clone();
        self.show_feedback(
            NoticeTone::Success,
            t_args(locale, "pending.saved", &[("id", item.id.as_str())]),
            cx,
        );
        self.app_store.update(cx, |s, cx| {
            s.save_custom_app(item, cx);
        });
        cx.notify();
    }

    fn handle_collect_local(&mut self, cx: &mut Context<Self>) {
        self.sync_fields_from_inputs(cx);
        self.allowlist = get_license_allowlist();
        let errors = validate_for_submit(&self.editing_item, &self.allowlist);
        let locale = Locale::current(cx);
        if !errors.is_empty() {
            self.errors = errors;
            self.show_feedback(NoticeTone::Warning, t(locale, "pending.fix_errors"), cx);
            cx.notify();
            return;
        }
        if self.collecting {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.errors = ValidationErrors::default();
        let item = self.editing_item.clone();
        let id = item.id.clone();
        self.collecting = true;
        cx.notify();

        // 先落盘草稿，成功后才纳管，避免与 `collect_local_app` 并发竞态。
        spawn_core(
            cx,
            async move { core.custom().save_custom_app(item.clone()).map(|_| item) },
            move |this, res, cx| {
                this.collecting = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(saved) => {
                        this.is_new_draft = false;
                        this.clean_snapshot = saved;
                        this.app_store.update(cx, |s, cx| {
                            s.collect_local_app(&id, cx);
                        });
                        this.show_feedback(
                            NoticeTone::Success,
                            t_args(locale, "pending.collected", &[("id", id.as_str())]),
                            cx,
                        );
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.show_feedback(
                            NoticeTone::Error,
                            t_args(locale, "pending.save_failed", &[("error", msg.as_str())]),
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn handle_delete_draft(&mut self, cx: &mut Context<Self>) {
        if self.is_new_draft || self.editing_item.id.trim().is_empty() {
            return;
        }
        let is_confirming = self.delete_confirm.read(cx).is_confirming();
        if !is_confirming {
            self.delete_confirm.update(cx, |t, cx| t.begin(cx));
            return;
        }
        self.delete_confirm.update(cx, |t, cx| t.reset(cx));
        let id = self.editing_item.id.clone();
        self.app_store.update(cx, |s, cx| {
            s.delete_custom_app(&id, cx);
        });
    }

    fn render_field_label(
        label: impl Into<SharedString>,
        error: Option<&str>,
        theme: &YeziTheme,
        locale: Locale,
    ) -> AnyElement {
        let palette = &theme.palette;
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(theme.typography.xs)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_secondary)
                    .child(label.into()),
            )
            .when_some(error, |this, err_key| {
                this.child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.status_danger)
                        .child(t(locale, err_key).to_string()),
                )
            })
            .into_any_element()
    }
}

impl Render for PendingDraftForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let current_lic = self.editing_item.license.trim().to_string();
        let license_status: Option<(NoticeTone, String)> = if current_lic.is_empty() {
            None
        } else if !self.allowlist.enabled
            || is_allowed_license(&current_lic, &self.allowlist.allowed)
        {
            Some((
                NoticeTone::Success,
                t_args(
                    locale,
                    "pending.license_ok",
                    &[("license", current_lic.as_str())],
                ),
            ))
        } else {
            Some((
                NoticeTone::Warning,
                t(locale, "pending.errors.license_osi").to_string(),
            ))
        };

        let delete_confirming = self.delete_confirm.read(cx).is_confirming();

        v_flex()
            .id("pending-draft-form")
            .w_full()
            .flex_1()
            .min_w(px(320.0))
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(14.0))
            .when_some(self.feedback.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
            .child(
                // Section A: Coords + Core metadata
                v_flex()
                    .w_full()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "pending.sections.coords").to_string()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                h_flex().items_center().gap(px(6.0)).children(
                                    [
                                        (ForgeType::GitHub, "GitHub"),
                                        (ForgeType::Codeberg, "Codeberg"),
                                        (ForgeType::Gitea, "Gitea"),
                                        (ForgeType::GitLab, "GitLab"),
                                    ]
                                    .into_iter()
                                    .map(|(f, label)| {
                                        let active = self.forge == f;
                                        let btn = Button::new(SharedString::from(format!(
                                            "forge-{}",
                                            f.as_str()
                                        )))
                                        .xsmall()
                                        .compact()
                                        .label(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.forge = f;
                                            this.sync_fields_from_inputs(cx);
                                            cx.notify();
                                        }));
                                        if active {
                                            btn.primary()
                                        } else {
                                            btn.secondary()
                                        }
                                    }),
                                ),
                            )
                            .child(
                                Button::new("pending-autofill-repo")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(self.autofilling)
                                    .icon(Icon::new(YeziIcon::Sparkles).size(px(13.0)))
                                    .label(if self.autofilling {
                                        t(locale, "pending.autofilling_repo")
                                    } else {
                                        t(locale, "pending.autofill_from_repo")
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.handle_autofill(window, cx);
                                    })),
                            ),
                    )
                    .when(self.forge != ForgeType::GitHub, |this| {
                        this.child(
                            v_flex()
                                .w_full()
                                .gap(px(4.0))
                                .child(Self::render_field_label(
                                    t(locale, "pending.field_forge_host"),
                                    None,
                                    theme,
                                    locale,
                                ))
                                .child(Input::new(&self.forge_host_input).small()),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(10.0))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(4.0))
                                    .child(Self::render_field_label(
                                        t(locale, "pending.fields.owner"),
                                        self.errors.identity,
                                        theme,
                                        locale,
                                    ))
                                    .child(Input::new(&self.owner_input).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(4.0))
                                    .child(Self::render_field_label(
                                        t(locale, "pending.fields.repo"),
                                        None,
                                        theme,
                                        locale,
                                    ))
                                    .child(Input::new(&self.repo_input).small()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .pt(px(6.0))
                            .child(t(locale, "pending.sections.core").to_string()),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(4.0))
                            .child(Self::render_field_label(
                                t(locale, "pending.fields.name"),
                                self.errors.name,
                                theme,
                                locale,
                            ))
                            .child(Input::new(&self.name_input).small()),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(Self::render_field_label(
                                t(locale, "pending.fields.category"),
                                self.errors.category,
                                theme,
                                locale,
                            ))
                            .child(h_flex().w_full().flex_wrap().gap(px(6.0)).children(
                                PRESET_CATEGORIES.iter().map(|(cat_id, name_key)| {
                                    let active = self.editing_item.category == *cat_id;
                                    let id_owned = (*cat_id).to_string();
                                    let name_val = t(locale, name_key).to_string();
                                    let btn = Button::new(SharedString::from(format!(
                                        "pending-cat-{cat_id}"
                                    )))
                                    .xsmall()
                                    .compact()
                                    .label(name_val.clone())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.editing_item.category = id_owned.clone();
                                        this.editing_item.category_name = name_val.clone();
                                        this.category_name_input.update(cx, |i, cx| {
                                            i.set_value(name_val.clone(), window, cx);
                                        });
                                        cx.notify();
                                    }));
                                    if active {
                                        btn.primary()
                                    } else {
                                        btn.secondary()
                                    }
                                }),
                            ))
                            .child(Input::new(&self.category_name_input).small()),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(4.0))
                            .child(Self::render_field_label(
                                t(locale, "pending.fields.description"),
                                self.errors.description,
                                theme,
                                locale,
                            ))
                            .child(Input::new(&self.description_input).small()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(10.0))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(4.0))
                                    .child(Self::render_field_label(
                                        t(locale, "pending.fields.license"),
                                        self.errors.license,
                                        theme,
                                        locale,
                                    ))
                                    .child(Input::new(&self.license_input).small())
                                    .when_some(license_status, |this, (tone, msg)| {
                                        this.child(StatusTag::new(msg).tone(tone))
                                    }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap(px(4.0))
                                    .child(Self::render_field_label(
                                        t(locale, "pending.fields.homepage"),
                                        self.errors.homepage,
                                        theme,
                                        locale,
                                    ))
                                    .child(Input::new(&self.homepage_input).small()),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(Self::render_field_label(
                                t(locale, "pending.fields.platforms"),
                                None,
                                theme,
                                locale,
                            ))
                            .child(h_flex().gap(px(6.0)).children(
                                SUPPORTED_PLATFORM_CHOICES.iter().map(|(pid, label)| {
                                    let active = self
                                        .editing_item
                                        .platforms
                                        .iter()
                                        .any(|p| p.eq_ignore_ascii_case(pid));
                                    let p_owned = (*pid).to_string();
                                    let btn = Button::new(SharedString::from(format!(
                                        "pending-plat-{pid}"
                                    )))
                                    .xsmall()
                                    .compact()
                                    .label(*label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_platform(&p_owned, cx);
                                    }));
                                    if active {
                                        btn.primary()
                                    } else {
                                        btn.secondary()
                                    }
                                }),
                            )),
                    ),
            )
            // Section B: Expandable supplemental
            .child(
                v_flex()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .gap(px(8.0))
                    .child(
                        Button::new("pending-toggle-sec-b")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(if self.section_prefs.b {
                                YeziIcon::ChevronUp
                            } else {
                                YeziIcon::ChevronDown
                            }))
                            .label(t(locale, "pending.sections.supplemental"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_section('b', cx);
                            })),
                    )
                    .when(self.section_prefs.b, |this| {
                        this.child(
                            v_flex()
                                .w_full()
                                .gap(px(8.0))
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.fields.default_version"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.default_version_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.fields.description_en"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.description_en_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.fields.icon"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.icon_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.fields.aliases"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.aliases_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.field_alternatives"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.alternatives_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.field_publishers"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.publishers_input).small()),
                                ),
                        )
                    }),
            )
            // Section C: Expandable runtime config
            .child(
                v_flex()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .gap(px(8.0))
                    .child(
                        Button::new("pending-toggle-sec-c")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(if self.section_prefs.c {
                                YeziIcon::ChevronUp
                            } else {
                                YeziIcon::ChevronDown
                            }))
                            .label(t(locale, "pending.sections.runtime"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_section('c', cx);
                            })),
                    )
                    .when(self.section_prefs.c, |this| {
                        this.child(
                            v_flex()
                                .w_full()
                                .gap(px(8.0))
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.fields.identifiers"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Textarea::new(&self.identifiers_input)),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.field_install_dirs"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.install_dirs_input).small()),
                                )
                                .child(
                                    v_flex()
                                        .gap(px(4.0))
                                        .child(Self::render_field_label(
                                            t(locale, "pending.field_search_subdirs"),
                                            None,
                                            theme,
                                            locale,
                                        ))
                                        .child(Input::new(&self.search_subdirs_input).small()),
                                ),
                        )
                    }),
            )
            // Footer actions
            .child(
                h_flex()
                    .w_full()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("pending-save-draft")
                                    .secondary()
                                    .small()
                                    .label(t(locale, "pending.save"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_save_draft(cx);
                                    })),
                            )
                            .child(
                                Button::new("pending-collect-local")
                                    .primary()
                                    .small()
                                    .disabled(self.collecting)
                                    .label(if self.collecting {
                                        t(locale, "pending.collecting")
                                    } else {
                                        t(locale, "pending.collect_local")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_collect_local(cx);
                                    })),
                            ),
                    )
                    .when(!self.is_new_draft, |this| {
                        this.child(
                            Button::new("pending-delete-draft")
                                .danger()
                                .small()
                                .label(if delete_confirming {
                                    t(locale, "pending.confirm_delete")
                                } else {
                                    t(locale, "pending.delete")
                                })
                                .tooltip(t(locale, "pending.delete_hint"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.handle_delete_draft(cx);
                                })),
                        )
                    }),
            )
    }
}

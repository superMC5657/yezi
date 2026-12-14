//! 收录草稿表单（`PendingDraftForm`）：
//! 1. Section A 必选区（仓库托管源 + owner/repo + 自动补全、应用名、官方 10 分类、简介、OSI 协议实时门禁、官方主页、平台多选）；
//! 2. Section B 补充信息 / Section C 运行配置可折叠持久段（写入 `ui.pending.section_prefs`）；
//! 3. 「保存草稿」「收录进本地」「删除（二次确认）」全状态触发与行内校验错误提示。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    FeedbackState, FlyoutMenu, FlyoutMenuItem, InlineConfirmState, InlineNotice,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::pending::draft_model::{
    csv_to_list, expected_canonical_id, forge_from_item_id, format_identifiers_text, list_to_csv,
    make_blank_draft_item, parse_identifiers_text, parse_pending_section_prefs,
    serialize_pending_section_prefs, validate_for_draft, validate_for_submit, DraftSection,
    PendingSectionPrefs, ValidationErrors, PENDING_SECTIONS_PREF_KEY, PRESET_CATEGORIES,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, AppContext as _, Context,
    Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::sync::Arc;
use std::time::Duration;
use yezi_core::forge::ForgeType;
use yezi_core::github::models::CatalogItem;
use yezi_core::services::catalog_custom::{get_license_allowlist, LicenseAllowlist};

/// 按序列化值比较两份草稿（`identifiers` 为无序映射，逐字段比较需忽略其迭代顺序）。
pub fn catalog_items_differ(a: &CatalogItem, b: &CatalogItem) -> bool {
    serde_json::to_value(a).ok() != serde_json::to_value(b).ok()
}

/// 草稿表单的 10 个单行文本字段（顺序即 `PendingDraftForm::inputs` 下标）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DraftField {
    Owner,
    Repo,
    Name,
    CategoryName,
    License,
    Homepage,
    DefaultVersion,
    Icon,
    Aliases,
    Platforms,
}

impl DraftField {
    const COUNT: usize = 10;
    const ALL: [Self; Self::COUNT] = [
        Self::Owner,
        Self::Repo,
        Self::Name,
        Self::CategoryName,
        Self::License,
        Self::Homepage,
        Self::DefaultVersion,
        Self::Icon,
        Self::Aliases,
        Self::Platforms,
    ];

    fn placeholder(self, locale: Locale) -> SharedString {
        let text = match self {
            Self::Owner | Self::Repo => "rustdesk",
            Self::Name => t(locale, "pending.placeholders.name"),
            Self::CategoryName => t(locale, "pending.placeholders.category_name"),
            Self::License => "MIT",
            Self::Homepage => "https://example.com",
            Self::DefaultVersion => "v0.1.0",
            Self::Icon => "https://...",
            Self::Aliases => t(locale, "pending.placeholders.csv"),
            Self::Platforms => "windows, linux",
        };
        SharedString::from(text.to_string())
    }

    fn value_of(self, item: &CatalogItem) -> String {
        match self {
            Self::Owner => item.owner.clone(),
            Self::Repo => item.repo.clone(),
            Self::Name => item.name.clone(),
            Self::CategoryName => item.category_name.clone(),
            Self::License => item.license.clone(),
            Self::Homepage => item.homepage.clone().unwrap_or_default(),
            Self::DefaultVersion => item.default_version.clone(),
            Self::Icon => item.icon.clone(),
            Self::Aliases => list_to_csv(&item.aliases),
            Self::Platforms => list_to_csv(&item.platforms),
        }
    }

    fn apply(self, item: &mut CatalogItem, raw: &str) {
        let trimmed = raw.trim();
        let non_empty = || (!trimmed.is_empty()).then(|| trimmed.to_string());
        match self {
            Self::Owner => item.owner = trimmed.to_string(),
            Self::Repo => item.repo = trimmed.to_string(),
            Self::Name => item.name = raw.to_string(),
            Self::CategoryName => item.category_name = raw.to_string(),
            Self::License => item.license = trimmed.to_string(),
            Self::Homepage => item.homepage = non_empty(),
            Self::DefaultVersion => item.default_version = trimmed.to_string(),
            Self::Icon => item.icon = trimmed.to_string(),
            Self::Aliases => item.aliases = csv_to_list(raw),
            Self::Platforms => item.platforms = csv_to_list(raw),
        }
    }
}

pub struct PendingDraftForm {
    app_store: Entity<AppStore>,
    editing_item: CatalogItem,
    is_new_draft: bool,
    forge: ForgeType,
    forge_host: Option<String>,
    section_prefs: PendingSectionPrefs,
    allowlist: LicenseAllowlist,
    errors: ValidationErrors,
    feedback: Entity<FeedbackState>,
    /// 最近一次载入/保存时的表单快照，用于脏态判定。
    clean_snapshot: CatalogItem,
    collecting: bool,
    delete_confirm: Entity<InlineConfirmState>,

    inputs: [Entity<InputState>; DraftField::COUNT],
    description_input: Entity<TextareaState>,
    description_en_input: Entity<TextareaState>,
    identifiers_input: Entity<TextareaState>,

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
        let delete_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(4000)));

        let inputs = DraftField::ALL.map(|field| {
            cx.new(|cx| InputState::new(window, cx).placeholder(field.placeholder(locale)))
        });

        let description_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t(locale, "pending.placeholders.description"))
                .auto_grow(2, 4)
        });
        let description_en_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t(locale, "pending.placeholders.description_en"))
                .auto_grow(2, 4)
        });
        let identifiers_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("windows=rustdesk.exe")
                .auto_grow(2, 6)
        });

        let mut subs = Vec::new();
        for inp in &inputs {
            subs.push(cx.subscribe(inp, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_fields_from_inputs(cx);
                    cx.notify();
                }
            }));
        }
        for ta in [&description_input, &description_en_input, &identifiers_input] {
            subs.push(cx.subscribe(ta, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_fields_from_inputs(cx);
                    cx.notify();
                }
            }));
        }
        subs.push(cx.observe(&delete_confirm, |_, _, cx| cx.notify()));
        let feedback = cx.new(|_| FeedbackState::new());
        subs.push(cx.observe(&feedback, |_, _, cx| cx.notify()));

        Self {
            app_store,
            editing_item: make_blank_draft_item(),
            is_new_draft: true,
            forge: ForgeType::GitHub,
            forge_host: None,
            section_prefs,
            allowlist,
            errors: ValidationErrors::default(),
            feedback,
            clean_snapshot: make_blank_draft_item(),
            collecting: false,
            delete_confirm,
            inputs,
            description_input,
            description_en_input,
            identifiers_input,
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
        self.forge_host = host;
        self.errors = ValidationErrors::default();
        self.feedback.update(cx, |f, cx| f.clear(cx));
        self.delete_confirm.update(cx, |t, cx| t.reset(cx));
        self.write_inputs_from_item(&item, window, cx);
        self.sync_fields_from_inputs(cx);
        self.clean_snapshot = self.editing_item.clone();
        cx.notify();
    }

    fn write_inputs_from_item(
        &self,
        item: &CatalogItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for field in DraftField::ALL {
            let value = field.value_of(item);
            self.input(field)
                .update(cx, |i, cx| i.set_value(value, window, cx));
        }
        self.description_input
            .update(cx, |i, cx| i.set_value(item.description.clone(), window, cx));
        self.description_en_input.update(cx, |i, cx| {
            i.set_value(item.description_en.clone().unwrap_or_default(), window, cx)
        });
        let idents = format_identifiers_text(&item.identifiers);
        self.identifiers_input
            .update(cx, |i, cx| i.set_value(idents, window, cx));
    }

    fn sync_fields_from_inputs(&mut self, cx: &App) {
        for field in DraftField::ALL {
            let raw = self.input(field).read(cx).value().to_string();
            field.apply(&mut self.editing_item, &raw);
        }
        self.editing_item.description = self.description_input.read(cx).value().to_string();
        let desc_en = self.description_en_input.read(cx).value().trim().to_string();
        self.editing_item.description_en = (!desc_en.is_empty()).then_some(desc_en);
        self.editing_item.id = expected_canonical_id(
            self.forge,
            self.forge_host.as_deref(),
            &self.editing_item.owner,
            &self.editing_item.repo,
        );
        self.editing_item.identifiers =
            parse_identifiers_text(self.identifiers_input.read(cx).value().as_ref());
    }

    #[cfg(test)]
    pub(super) fn edit_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input(DraftField::Name)
            .update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
        self.sync_fields_from_inputs(cx);
        cx.notify();
    }

    fn input(&self, field: DraftField) -> &Entity<InputState> {
        &self.inputs[field as usize]
    }

    fn toggle_section(&mut self, section: DraftSection, cx: &mut Context<Self>) {
        self.section_prefs.toggle(section);
        if let Some(global) = YeziGlobal::try_global(cx) {
            let json = serialize_pending_section_prefs(&self.section_prefs);
            let _ = global
                .core
                .settings()
                .ui_prefs_set(PENDING_SECTIONS_PREF_KEY, &json);
        }
        cx.notify();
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

    fn render_field(
        label: impl Into<SharedString>,
        control: impl IntoElement,
        error: Option<&str>,
        hint: Option<SharedString>,
        theme: &YeziTheme,
        locale: Locale,
    ) -> AnyElement {
        let palette = &theme.palette;
        v_flex()
            .w_full()
            .gap(px(4.0))
            .mb(px(12.0))
            .child(
                div()
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .text_color(palette.text_secondary)
                    .child(label.into()),
            )
            .child(control)
            .when_some(hint, |this, text| {
                this.child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(text),
                )
            })
            .when_some(error, |this, err_key| {
                this.child(
                    div()
                        .border_l_2()
                        .border_color(palette.status_danger)
                        .pl(px(6.0))
                        .text_size(theme.typography.xs)
                        .text_color(palette.status_danger)
                        .child(t(locale, err_key).to_string()),
                )
            })
            .into_any_element()
    }

    fn render_static_section_header(
        icon: YeziIcon,
        title: impl Into<SharedString>,
        theme: &YeziTheme,
    ) -> AnyElement {
        let palette = &theme.palette;
        h_flex()
            .w_full()
            .items_center()
            .gap(px(6.0))
            .pt(px(8.0))
            .pb(px(6.0))
            .my(px(8.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .child(
                Icon::new(icon)
                    .size(px(13.0))
                    .text_color(palette.text_secondary),
            )
            .child(
                div()
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(title.into()),
            )
            .into_any_element()
    }

    fn render_collapsible_header(
        id: &'static str,
        icon: YeziIcon,
        title: impl Into<SharedString>,
        open: bool,
        theme: &YeziTheme,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let palette = &theme.palette;
        h_flex()
            .id(id)
            .w_full()
            .items_center()
            .justify_between()
            .p(px(8.0))
            .mt(px(12.0))
            .mb(px(8.0))
            .rounded(theme.radii.sm)
            .bg(palette.bg_input)
            .border_1()
            .border_color(palette.border_subtle)
            .cursor_pointer()
            .hover(|s| s.bg(palette.bg_hover))
            .on_click(on_click)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::new(icon)
                            .size(px(13.0))
                            .text_color(palette.text_secondary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(title.into()),
                    ),
            )
            .child(
                Icon::new(if open {
                    YeziIcon::ChevronDown
                } else {
                    YeziIcon::ChevronRight
                })
                .size(px(14.0))
                .text_color(palette.text_tertiary),
            )
            .into_any_element()
    }

    fn render_category_dropdown(
        &self,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let current_label = PRESET_CATEGORIES
            .iter()
            .find(|(cid, _)| *cid == self.editing_item.category)
            .map(|(_, key)| t(locale, key).to_string())
            .unwrap_or_else(|| t(locale, "pending.placeholders.category").to_string());
        let weak = cx.entity().downgrade();
        let items: Vec<FlyoutMenuItem> = PRESET_CATEGORIES
            .iter()
            .map(|(cat_id, name_key)| {
                let id_owned = (*cat_id).to_string();
                let name_val = t(locale, name_key).to_string();
                let active = self.editing_item.category == *cat_id;
                let w = weak.clone();
                FlyoutMenuItem::action(name_val.clone(), move |_, window, cx| {
                    let _ = w.update(cx, |this, cx| {
                        this.editing_item.category = id_owned.clone();
                        this.editing_item.category_name = name_val.clone();
                        this.input(DraftField::CategoryName).update(cx, |i, cx| {
                            i.set_value(name_val.clone(), window, cx);
                        });
                        cx.notify();
                    });
                })
                .checked(active)
            })
            .collect();

        let trigger = Button::new("pending-category-select")
            .outline()
            .w_full()
            .h(theme.space(32.0))
            .px(theme.space(8.0))
            .rounded(theme.radii.sm)
            .bg(theme.palette.bg_input)
            .border_color(theme.palette.border_subtle)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .text_color(theme.palette.text_primary)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .child(current_label)
                    .child(
                        Icon::new(YeziIcon::ChevronDown)
                            .size(px(13.0))
                            .text_color(theme.palette.text_tertiary),
                    ),
            );

        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopLeft)
            .min_width(px(240.0))
            .items(items)
            .into_any_element()
    }
}

impl Render for PendingDraftForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let theme = &theme;
        let palette = &theme.palette;
        let delete_confirming = self.delete_confirm.read(cx).is_confirming();
        let header_title = if self.is_new_draft {
            t(locale, "pending.new_draft").to_string()
        } else {
            self.editing_item.id.clone()
        };

        let mono_input = |field: DraftField| {
            div()
                .w_full()
                .font_family(theme.mono_font_family.clone())
                .child(Input::new(self.input(field)).small())
        };

        let save_btn = {
            let btn = Button::new("pending-save-draft")
                .xsmall()
                .compact()
                .label(t(locale, "pending.save"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.handle_save_draft(cx);
                }));
            if self.is_new_draft {
                btn.primary()
            } else {
                btn.secondary()
            }
        };

        v_flex()
            .id("pending-draft-form")
            .w_full()
            .py(px(16.0))
            .px(px(20.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .pb(px(12.0))
                    .mb(px(2.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        Icon::new(YeziIcon::PencilLine)
                            .size(px(15.0))
                            .text_color(palette.text_secondary),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(13.5))
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(header_title),
                    ),
            )
            .when_some(self.feedback.read(cx).feedback().cloned(), |this, entry| {
                this.child(div().mt(px(8.0)).child(InlineNotice::new(entry.tone, entry.text)))
            })
            // Coords section (only when creating)
            .when(self.is_new_draft, |this| {
                this.child(Self::render_static_section_header(
                    YeziIcon::ShieldCheck,
                    t(locale, "pending.sections.coords"),
                    theme,
                ))
                .child(Self::render_field(
                    t(locale, "pending.fields.owner"),
                    mono_input(DraftField::Owner),
                    self.errors.identity,
                    None,
                    theme,
                    locale,
                ))
                .child(Self::render_field(
                    t(locale, "pending.fields.repo"),
                    mono_input(DraftField::Repo),
                    None,
                    None,
                    theme,
                    locale,
                ))
            })
            // Core section (always open)
            .child(Self::render_static_section_header(
                YeziIcon::FileText,
                t(locale, "pending.sections.core"),
                theme,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.name"),
                Input::new(self.input(DraftField::Name)).small(),
                self.errors.name,
                None,
                theme,
                locale,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.description"),
                Textarea::new(&self.description_input),
                self.errors.description,
                None,
                theme,
                locale,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.category"),
                self.render_category_dropdown(locale, theme, cx),
                self.errors.category,
                None,
                theme,
                locale,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.license"),
                mono_input(DraftField::License),
                self.errors.license,
                None,
                theme,
                locale,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.homepage"),
                Input::new(self.input(DraftField::Homepage)).small(),
                self.errors.homepage,
                None,
                theme,
                locale,
            ))
            .child(Self::render_field(
                t(locale, "pending.fields.default_version"),
                mono_input(DraftField::DefaultVersion),
                None,
                None,
                theme,
                locale,
            ))
            // Section B: Supplemental (open by default)
            .child(Self::render_collapsible_header(
                "pending-toggle-sec-b",
                YeziIcon::AlignLeft,
                t(locale, "pending.sections.supplemental"),
                self.section_prefs.is_open(DraftSection::Supplement),
                theme,
                cx.listener(|this, _, _, cx| {
                    this.toggle_section(DraftSection::Supplement, cx);
                }),
            ))
            .when(
                self.section_prefs.is_open(DraftSection::Supplement),
                |this| {
                    this.child(Self::render_field(
                        t(locale, "pending.fields.category_name"),
                        Input::new(self.input(DraftField::CategoryName)).small(),
                        None,
                        None,
                        theme,
                        locale,
                    ))
                    .child(Self::render_field(
                        t(locale, "pending.fields.description_en"),
                        Textarea::new(&self.description_en_input),
                        None,
                        None,
                        theme,
                        locale,
                    ))
                    .child(Self::render_field(
                        t(locale, "pending.fields.icon"),
                        Input::new(self.input(DraftField::Icon)).small(),
                        None,
                        None,
                        theme,
                        locale,
                    ))
                    .child(Self::render_field(
                        t(locale, "pending.fields.aliases"),
                        Input::new(self.input(DraftField::Aliases)).small(),
                        None,
                        None,
                        theme,
                        locale,
                    ))
                },
            )
            // Section C: Runtime (collapsed by default)
            .child(Self::render_collapsible_header(
                "pending-toggle-sec-c",
                YeziIcon::Sliders,
                t(locale, "pending.sections.runtime"),
                self.section_prefs.is_open(DraftSection::Runtime),
                theme,
                cx.listener(|this, _, _, cx| {
                    this.toggle_section(DraftSection::Runtime, cx);
                }),
            ))
            .when(self.section_prefs.is_open(DraftSection::Runtime), |this| {
                this.child(Self::render_field(
                    t(locale, "pending.fields.platforms"),
                    mono_input(DraftField::Platforms),
                    None,
                    None,
                    theme,
                    locale,
                ))
                .child(Self::render_field(
                    t(locale, "pending.fields.identifiers"),
                    div()
                        .w_full()
                        .font_family(theme.mono_font_family.clone())
                        .child(Textarea::new(&self.identifiers_input)),
                    None,
                    Some(t(locale, "pending.identifiers_hint").into()),
                    theme,
                    locale,
                ))
            })
            // Footer actions
            .child(
                h_flex()
                    .w_full()
                    .mt(px(16.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(save_btn)
                            .when(!self.is_new_draft, |this| {
                                let del_btn = Button::new("pending-delete-draft")
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::Trash2).size(px(13.0)))
                                    .label(if delete_confirming {
                                        t(locale, "pending.confirm_delete")
                                    } else {
                                        t(locale, "pending.delete")
                                    })
                                    .tooltip(t(locale, "pending.delete_hint"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_delete_draft(cx);
                                    }));
                                let del_btn = if delete_confirming {
                                    del_btn.danger()
                                } else {
                                    del_btn.secondary()
                                };
                                this.child(del_btn).when(delete_confirming, |row| {
                                    row.child(
                                        Button::new("pending-delete-cancel")
                                            .ghost()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                                            .tooltip(t(locale, "common.cancel"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.delete_confirm
                                                    .update(cx, |t, cx| t.reset(cx));
                                            })),
                                    )
                                })
                            }),
                    )
                    .when(!self.is_new_draft, |this| {
                        this.child(
                            Button::new("pending-collect-local")
                                .primary()
                                .xsmall()
                                .compact()
                                .disabled(self.collecting)
                                .icon(Icon::new(YeziIcon::Inbox).size(px(13.0)))
                                .label(if self.collecting {
                                    t(locale, "pending.collecting")
                                } else {
                                    t(locale, "pending.collect_local")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.handle_collect_local(cx);
                                })),
                        )
                    }),
            )
    }
}

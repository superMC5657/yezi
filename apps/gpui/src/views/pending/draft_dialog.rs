//! 收录草稿弹窗（`PendingDraftDialog`）：新建、编辑、收录与删除。
//! 页头随输入实时预览；字段按两列等宽排列，不常用的「补充信息」「平台与标识」默认收起
//! （展开状态写入 `ui.pending.section_prefs`）。校验问题显示在对应控件下方，
//! 写入失败写在弹窗底部，成功后关闭并用轻提示告知。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::controls::FORM_CONTROL_HEIGHT;
use crate::components::settings_row::{field_surface, SettingsField, SettingsSelect};
use crate::components::{
    bare_input, ActionButton, AppIconFrame, AppIconFrameSize, FeedbackState, InlineConfirmState,
};
use crate::i18n::{t, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{
    AppStore, DraftEditorIntro, DraftEditorTarget, EntryChange, EntryWrite, OpenModal, ViewFocus,
    ViewType,
};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::categories::CATEGORY_DEFINITIONS;
use crate::views::pending::draft_model::{
    csv_to_list, duplicate_archived_as_draft, expected_canonical_id, forge_from_item_id,
    format_identifiers_text, list_to_csv, make_blank_draft_item, parse_identifiers_text,
    parse_pending_section_prefs, serialize_pending_section_prefs, validate_for_draft,
    validate_for_submit, DraftSection, PendingSectionPrefs, ValidationErrors,
    PENDING_SECTIONS_PREF_KEY,
};
use crate::views::pending::fields::{
    dialog_notice, field_group, field_pair, form_field, section_toggle,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Div, Entity,
    FocusHandle, Focusable, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{h_flex, v_flex, Icon};
use std::time::Duration;
use yezi_core::forge::ForgeType;
use yezi_core::github::models::CatalogItem;
use yezi_core::services::catalog_custom::get_license_allowlist;
use yezi_core::services::DraftWrite;

/// 按序列化值比较两份草稿（`identifiers` 为无序映射，逐字段比较需忽略其迭代顺序）。
pub fn catalog_items_differ(a: &CatalogItem, b: &CatalogItem) -> bool {
    serde_json::to_value(a).ok() != serde_json::to_value(b).ok()
}

/// 草稿表单的 10 个单行文本字段（顺序即 `PendingDraftDialog::inputs` 下标）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DraftField {
    Owner,
    Repo,
    ReleaseRepo,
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
    const COUNT: usize = 11;
    const ALL: [Self; Self::COUNT] = [
        Self::Owner,
        Self::Repo,
        Self::ReleaseRepo,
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
            Self::ReleaseRepo => "owner/repo",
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
            Self::ReleaseRepo => item.release_repo.clone().unwrap_or_default(),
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
            Self::ReleaseRepo => {
                item.release_repo = (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }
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

    /// 改动后撤掉这个字段上的问题；仓库两段共同决定 ID，一起撤掉。
    fn clear_error(self, errors: &mut ValidationErrors) {
        match self {
            Self::Owner | Self::Repo => errors.identity = None,
            Self::ReleaseRepo => errors.release_repo = None,
            Self::Name => errors.name = None,
            Self::License => errors.license = None,
            Self::Homepage => errors.homepage = None,
            _ => {}
        }
    }
}

pub struct PendingDraftDialog {
    app_store: Entity<AppStore>,
    /// 打开这个弹窗的指令，关闭时据此找到自己。
    spec: OpenModal,
    focus: FocusHandle,
    /// 正在编辑的草稿 ID，新建时为空。
    source_id: Option<String>,
    version_token: String,
    item: CatalogItem,
    /// 最近一次载入或保存的内容，用来判断表单有没有改动。
    saved: CatalogItem,
    /// 只在提交时解析，未写完整的行也属于未保存的内容。
    identifiers_text: SharedString,
    saved_identifiers_text: SharedString,
    forge: ForgeType,
    forge_host: Option<String>,
    section_prefs: PendingSectionPrefs,
    errors: ValidationErrors,
    feedback: Entity<FeedbackState>,
    writing: bool,
    /// 有改动时第一次关闭只提醒，再次关闭才放弃；继续编辑后重新提醒。
    discard_armed: bool,
    delete_confirm: Entity<InlineConfirmState>,

    inputs: [Entity<InputState>; DraftField::COUNT],
    description_input: Entity<TextareaState>,
    description_en_input: Entity<TextareaState>,
    identifiers_input: Entity<TextareaState>,

    _subscriptions: Vec<Subscription>,
}

impl Focusable for PendingDraftDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PendingDraftDialog {
    pub fn new(
        app_store: Entity<AppStore>,
        target: DraftEditorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let spec = OpenModal::DraftEditor(target.clone());
        let stored = |id: &str| {
            let entries = &app_store.read(cx).library.custom_app_entries;
            let entry = entries.as_deref()?.iter().find(|entry| entry.id == id)?;
            Some(entry)
        };
        let mut version_token = String::new();
        let (source_id, item, intro) = match target {
            DraftEditorTarget::Edit { id, intro } => match stored(&id) {
                Some(entry) if !entry.archived && entry.status == "draft" => {
                    version_token = entry.version_token.clone();
                    (Some(id), entry.item.clone(), intro)
                }
                _ => (None, make_blank_draft_item(), DraftEditorIntro::None),
            },
            DraftEditorTarget::Duplicate { id } => {
                let copy = stored(&id).map(|entry| duplicate_archived_as_draft(&entry.item));
                let item = copy.unwrap_or_else(make_blank_draft_item);
                (None, item, DraftEditorIntro::None)
            }
            DraftEditorTarget::Blank { owner, repo } => {
                let mut item = make_blank_draft_item();
                (item.owner, item.repo) = (owner, repo);
                (None, item, DraftEditorIntro::None)
            }
        };
        let (forge, forge_host) = forge_from_item_id(&item.id);
        let section_prefs = YeziGlobal::try_global(cx)
            .and_then(|g| g.ui_pref(PENDING_SECTIONS_PREF_KEY))
            .map(|raw| parse_pending_section_prefs(Some(raw.as_str())))
            .unwrap_or_default();

        let inputs = DraftField::ALL.map(|field| {
            let value = field.value_of(&item);
            cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(field.placeholder(locale));
                input.set_value(value, window, cx);
                input
            })
        });
        let mut area = |placeholder: &'static str, rows: usize, value: String| {
            cx.new(|cx| {
                let mut area = TextareaState::new(window, cx)
                    .placeholder(placeholder)
                    .auto_grow(2, rows);
                area.set_value(value, window, cx);
                area
            })
        };
        let description_input = area(
            t(locale, "pending.placeholders.description"),
            4,
            item.description.clone(),
        );
        let description_en_input = area(
            t(locale, "pending.placeholders.description_en"),
            4,
            item.description_en.clone().unwrap_or_default(),
        );
        let identifiers_input = area(
            "windows=rustdesk.exe",
            6,
            format_identifiers_text(&item.identifiers),
        );
        let identifiers_text = identifiers_input.read(cx).value();

        let mut subs = Vec::new();
        for (field, input) in DraftField::ALL.into_iter().zip(&inputs) {
            subs.push(cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.on_edited(|errors| field.clear_error(errors), cx);
                }
            }));
        }
        let description = description_input.entity_id();
        for area in [
            &description_input,
            &description_en_input,
            &identifiers_input,
        ] {
            subs.push(
                cx.subscribe(area, move |this, area, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let is_description = area.entity_id() == description;
                        this.on_edited(
                            |errors| {
                                if is_description {
                                    errors.description = None;
                                }
                            },
                            cx,
                        );
                    }
                }),
            );
        }
        let delete_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(4000)));
        subs.push(cx.observe(&delete_confirm, |_, _, cx| cx.notify()));
        let feedback = cx.new(|_| FeedbackState::new());
        subs.push(cx.observe(&feedback, |_, _, cx| cx.notify()));

        let mut dialog = Self {
            app_store,
            spec,
            focus: cx.focus_handle(),
            source_id,
            version_token,
            saved: item.clone(),
            saved_identifiers_text: identifiers_text.clone(),
            identifiers_text,
            item,
            forge,
            forge_host,
            section_prefs,
            errors: ValidationErrors::default(),
            feedback,
            writing: false,
            discard_armed: false,
            delete_confirm,
            inputs,
            description_input,
            description_en_input,
            identifiers_input,
            _subscriptions: subs,
        };
        dialog.sync_fields_from_inputs(cx);
        dialog.saved = dialog.item.clone();
        dialog.introduce(intro, window, cx);
        dialog
    }

    /// 说明为什么打开：校验没通过时标出问题，刚按仓库地址建好时告知已存为草稿。
    fn introduce(&mut self, intro: DraftEditorIntro, window: &mut Window, cx: &mut Context<Self>) {
        match intro {
            DraftEditorIntro::None => {}
            DraftEditorIntro::FixErrors => {
                // 弹窗宿主随后会把焦点放到弹窗上，等它完成再定位字段。
                cx.defer_in(window, |this, window, cx| {
                    let _ = this.validate(true, window, cx);
                });
            }
            DraftEditorIntro::Created { warning: None } => self.show_feedback(
                NoticeTone::Success,
                t(Locale::current(cx), "pending.from_repo.created"),
                cx,
            ),
            DraftEditorIntro::Created {
                warning: Some(warning),
            } => self.show_feedback(NoticeTone::Warning, warning, cx),
        }
    }

    pub(crate) fn is_writing(&self) -> bool {
        self.writing
    }

    /// 表单是否存在未保存的修改（相对最近一次载入/保存的内容）。
    fn is_dirty(&self) -> bool {
        self.identifiers_text != self.saved_identifiers_text
            || catalog_items_differ(&self.item, &self.saved)
    }

    fn show_feedback(
        &mut self,
        tone: NoticeTone,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    fn clear_feedback(&mut self, cx: &mut Context<Self>) {
        self.discard_armed = false;
        self.feedback.update(cx, |f, cx| f.clear(cx));
    }

    /// 内容改动后撤掉对应字段的问题与上一次操作留下的提示。
    fn on_edited(
        &mut self,
        clear_error: impl FnOnce(&mut ValidationErrors),
        cx: &mut Context<Self>,
    ) {
        let before = self.item.clone();
        let previous_identifiers = self.identifiers_text.clone();
        self.sync_fields_from_inputs(cx);
        // 载入内容与焦点变化也会触发输入事件，此时内容没有变。
        if previous_identifiers != self.identifiers_text {
            self.errors.identifiers = None;
        } else if !catalog_items_differ(&before, &self.item) {
            return;
        }
        clear_error(&mut self.errors);
        self.clear_feedback(cx);
        cx.notify();
    }

    fn sync_fields_from_inputs(&mut self, cx: &App) {
        for field in DraftField::ALL {
            let raw = self.input(field).read(cx).value().to_string();
            field.apply(&mut self.item, &raw);
        }
        self.item.description = self.description_input.read(cx).value().to_string();
        let desc_en = self
            .description_en_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        self.item.description_en = (!desc_en.is_empty()).then_some(desc_en);
        self.item.id = expected_canonical_id(
            self.forge,
            self.forge_host.as_deref(),
            &self.item.owner,
            &self.item.repo,
        );
        self.identifiers_text = self.identifiers_input.read(cx).value();
    }

    fn input(&self, field: DraftField) -> &Entity<InputState> {
        &self.inputs[field as usize]
    }

    fn toggle_section(&mut self, section: DraftSection, cx: &mut Context<Self>) {
        self.section_prefs.toggle(section);
        if let Some(global) = YeziGlobal::try_global(cx) {
            let json = serialize_pending_section_prefs(&self.section_prefs);
            drop(global.set_ui_pref(cx, PENDING_SECTIONS_PREF_KEY, json));
        }
        cx.notify();
    }

    /// 校验并标出问题，返回是否通过。`strict` 为收录要求，否则只检查能否保存。
    fn validate(
        &mut self,
        strict: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<CatalogItem> {
        self.sync_fields_from_inputs(cx);
        let mut item = self.item.clone();
        self.errors = if strict {
            validate_for_submit(&item, &get_license_allowlist())
        } else {
            validate_for_draft(&item)
        };
        if self.identifiers_text != self.saved_identifiers_text {
            if let Some(identifiers) = parse_identifiers_text(&self.identifiers_text) {
                item.identifiers = identifiers;
            } else {
                self.errors.identifiers = Some("pending.errors.identifiers_format");
                self.section_prefs.c = true;
            }
        }
        cx.notify();
        if self.errors.is_empty() {
            return Some(item);
        }
        self.show_feedback(
            NoticeTone::Warning,
            t(Locale::current(cx), "pending.fix_errors"),
            cx,
        );
        self.focus_first_error(window, cx);
        None
    }

    fn focus_first_error(&self, window: &mut Window, cx: &mut Context<Self>) {
        let errors = &self.errors;
        let input = |field| self.input(field).read(cx).focus_handle(cx);
        let target = if errors.identity.is_some() && self.source_id.is_none() {
            input(DraftField::Owner)
        } else if errors.release_repo.is_some() {
            input(DraftField::ReleaseRepo)
        } else if errors.name.is_some() {
            input(DraftField::Name)
        } else if errors.description.is_some() {
            self.description_input.read(cx).focus_handle(cx)
        } else if errors.license.is_some() {
            input(DraftField::License)
        } else if errors.homepage.is_some() {
            input(DraftField::Homepage)
        } else if errors.identifiers.is_some() {
            self.identifiers_input.read(cx).focus_handle(cx)
        } else {
            return;
        };
        window.focus(&target, cx);
    }

    /// 保存；`collect` 时随后收录进本地。收录的是已保存的内容，没有改动就不重复保存。
    fn submit(&mut self, collect: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing || YeziGlobal::try_global(cx).is_none() {
            return;
        }
        let Some(item) = self.validate(collect, window, cx) else {
            return;
        };
        self.clear_feedback(cx);
        if let Some(id) = self
            .source_id
            .clone()
            .filter(|_| collect && !self.is_dirty())
        {
            self.change_entry(&id, EntryChange::Collect, cx);
            return;
        }
        let intent = if self.source_id.as_ref() == Some(&item.id) {
            DraftWrite::Edit(self.version_token.clone())
        } else {
            DraftWrite::Create
        };
        let on_done = self.on_written(cx);
        self.writing = true;
        self.app_store.update(cx, |store, cx| {
            store.write_draft(item, intent, collect, on_done, cx)
        });
        cx.notify();
    }

    fn change_entry(&mut self, id: &str, change: EntryChange, cx: &mut Context<Self>) {
        let on_done = self.on_written(cx);
        self.writing = self.app_store.update(cx, |store, cx| {
            store.change_custom_entry(id, change, on_done, cx)
        });
        cx.notify();
    }

    fn delete_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.source_id.clone().filter(|_| !self.writing) {
            self.clear_feedback(cx);
            self.change_entry(&id, EntryChange::Delete(self.version_token.clone()), cx);
        }
    }

    /// 写入结束后的处理：完成则关闭并交给轻提示，否则留在弹窗里说明原因。
    fn on_written(
        &self,
        cx: &Context<Self>,
    ) -> impl FnOnce(&mut AppStore, &EntryWrite, &mut Context<AppStore>) -> bool + 'static {
        let (dialog, spec) = (cx.weak_entity(), self.spec.clone());
        let creating = self.source_id.is_none();
        move |store, write, cx| {
            if !write.done {
                let shown = dialog.update(cx, |this, cx| this.on_write_failed(write, cx));
                return shown.is_ok();
            }
            store.close_modal(&spec, cx);
            if creating {
                store.navigate_with_focus(ViewType::Pending, Some(ViewFocus::PendingDrafts), cx);
            }
            false
        }
    }

    fn on_write_failed(&mut self, write: &EntryWrite, cx: &mut Context<Self>) {
        self.writing = false;
        if let Some(entry) = &write.entry {
            // 已经保存，只是没能收录。写入期间表单只读，屏幕上的内容就是刚保存的内容。
            self.source_id = Some(entry.id.clone());
            self.version_token = entry.version_token.clone();
            self.item.identifiers = entry.item.identifiers.clone();
            self.saved_identifiers_text = self.identifiers_text.clone();
            self.saved = self.item.clone();
        }
        self.show_feedback(write.tone, write.message.clone(), cx);
        cx.notify();
    }

    /// 关闭弹窗；写入期间不能关闭，有未保存的修改时先提醒一次。
    pub(crate) fn request_close(&mut self, cx: &mut Context<Self>) {
        if self.writing {
            return;
        }
        if self.is_dirty() && !self.discard_armed {
            self.discard_armed = true;
            self.show_feedback(
                NoticeTone::Warning,
                t(Locale::current(cx), "pending.unsaved_discard_hint"),
                cx,
            );
            return;
        }
        self.app_store
            .update(cx, |store, cx| store.close_modal(&self.spec, cx));
    }

    fn select_category(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = CATEGORY_DEFINITIONS
            .iter()
            .find(|category| category.id == id)
        else {
            return;
        };
        let name = t(Locale::current(cx), category.name_key);
        self.input(DraftField::CategoryName)
            .update(cx, |input, cx| input.set_value(name, window, cx));
        self.item.category = id.to_string();
        self.sync_fields_from_inputs(cx);
        self.errors.category = None;
        self.clear_feedback(cx);
        cx.notify();
    }

    fn text_field(
        &self,
        title: &'static str,
        field: DraftField,
        error: Option<&'static str>,
        locale: Locale,
        theme: &YeziTheme,
    ) -> Div {
        let control = SettingsField::new(self.input(field), t(locale, title).to_string())
            .form()
            .readonly(self.writing)
            .into_any_element();
        form_field(title, None, Some(control), error, locale, theme)
    }

    fn area_field(
        &self,
        title: &'static str,
        hint: Option<&'static str>,
        area: &Entity<TextareaState>,
        error: Option<&'static str>,
        (locale, theme): (Locale, &YeziTheme),
        focused: bool,
    ) -> Div {
        let control = field_surface(focused, theme)
            .w_full()
            .rounded(theme.radii.lg)
            .child(
                Textarea::new(area)
                    .appearance(false)
                    .text_size(theme.typography.base)
                    .readonly(self.writing)
                    .aria_label(t(locale, title).to_string()),
            )
            .into_any_element();
        form_field(title, hint, Some(control), error, locale, theme)
    }

    /// 仓库所有者与仓库名同处一个输入框，中间以斜杠分隔。坐标保存后不能再改，只在有问题时提示。
    fn coords_field(&self, locale: Locale, theme: &YeziTheme, window: &Window, cx: &App) -> Div {
        let parts = [
            (DraftField::Owner, "pending.fields.owner"),
            (DraftField::Repo, "pending.fields.repo"),
        ];
        let focused = parts.iter().any(|(field, _)| {
            self.input(*field)
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        });
        let [owner, repo] = parts.map(|(field, label)| {
            div().flex_1().min_w_0().px(px(9.0)).child(
                bare_input(self.input(field), theme)
                    .text_size(theme.typography.base)
                    .readonly(self.writing)
                    .aria_label(t(locale, label).to_string()),
            )
        });
        let control = self.source_id.is_none().then(|| {
            field_surface(focused, theme)
                .h(theme.control(FORM_CONTROL_HEIGHT))
                .w_full()
                .rounded(theme.radii.lg)
                .child(owner)
                .child(div().text_color(theme.palette.text_tertiary).child("/"))
                .child(repo)
                .into_any_element()
        });
        form_field(
            "pending.fields.coords",
            None,
            control,
            self.errors.identity,
            locale,
            theme,
        )
    }

    fn category_field(&self, locale: Locale, theme: &YeziTheme, cx: &Context<Self>) -> Div {
        let title = "pending.fields.category";
        let current = self.item.category.as_str();
        let active = CATEGORY_DEFINITIONS
            .iter()
            .map(|category| category.id)
            .find(|id| *id == current)
            .unwrap_or_default();
        let placeholder = if current.is_empty() {
            t(locale, "pending.placeholders.category")
        } else {
            current
        };
        let options = CATEGORY_DEFINITIONS
            .iter()
            .map(|category| {
                (
                    category.id,
                    t(locale, category.name_key).to_string().into(),
                    None,
                )
            })
            .collect();
        let control = SettingsSelect::new(
            "pending-category-select",
            t(locale, title).to_string(),
            active,
            options,
            cx.listener(|this, id: &&'static str, window, cx| {
                this.select_category(id, window, cx);
            }),
        )
        .form()
        .placeholder(placeholder.to_string())
        .disabled(self.writing)
        .into_any_element();
        form_field(
            title,
            None,
            Some(control),
            self.errors.category,
            locale,
            theme,
        )
    }

    /// 可收起的一组字段：标题行，展开时下面接 `fields`。
    fn section(
        &self,
        id: &'static str,
        title: &'static str,
        section: DraftSection,
        fields: impl FnOnce() -> Div,
        (locale, theme): (Locale, &YeziTheme),
        cx: &Context<Self>,
    ) -> Div {
        let open = self.section_prefs.is_open(section);
        v_flex()
            .w_full()
            .child(section_toggle(
                id,
                title,
                open,
                locale,
                theme,
                cx.listener(move |this, _, _, cx| this.toggle_section(section, cx)),
            ))
            .when(open, |body| {
                body.child(fields().pt(theme.space(4.0)).pb(theme.space(24.0)))
            })
    }

    /// 页头图标：还没有名称和图标时用占位图形。
    fn header_icon(&self, title: &str, id: &str, theme: &YeziTheme) -> AnyElement {
        let palette = &theme.palette;
        if !self.item.name.trim().is_empty() || !self.item.icon.trim().is_empty() {
            return AppIconFrame::new(title.to_string())
                .app_id(id)
                .size(AppIconFrameSize::Lg)
                .icon_source(&self.item.icon)
                .into_any_element();
        }
        let size = theme.space(AppIconFrameSize::Lg.frame_px());
        h_flex()
            .flex_shrink_0()
            .size(size)
            .justify_center()
            .rounded(theme.radii.lg)
            .bg(palette.bg_input)
            .border_1()
            .border_color(palette.border_subtle)
            .child(
                Icon::new(YeziIcon::Package)
                    .size(size * 0.45)
                    .text_color(palette.text_tertiary),
            )
            .into_any_element()
    }

    /// 首次点击换成确认文字并给出取消，再次点击才删除；超时自动复位。
    fn delete_button(&self, locale: Locale, cx: &Context<Self>) -> AnyElement {
        const ID: &str = "pending-delete-draft";
        let button = |label| {
            ActionButton::new(ID, t(locale, label))
                .in_dialog()
                .tooltip(t(locale, "pending.delete_hint"))
                .disabled(self.writing)
        };
        if !self.delete_confirm.read(cx).is_confirming() {
            return div()
                // 无底色按钮的文字与弹窗内容左对齐
                .ml(px(-12.0))
                .child(
                    button("pending.delete")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.delete_confirm
                                .update(cx, |confirm, cx| confirm.begin(cx));
                        })),
                )
                .into_any_element();
        }
        h_flex()
            .flex_shrink_0()
            .gap(px(2.0))
            .child(
                button("pending.confirm_delete")
                    .danger()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.delete_confirm
                            .update(cx, |confirm, cx| confirm.reset(cx));
                        this.delete_draft(cx);
                    })),
            )
            .child(
                ActionButton::icon_only(
                    "pending-delete-draft-cancel",
                    YeziIcon::X,
                    t(locale, "common.cancel"),
                )
                .in_dialog()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.delete_confirm
                        .update(cx, |confirm, cx| confirm.reset(cx));
                })),
            )
            .into_any_element()
    }

    /// 左侧是删除与操作结果，右侧是保存与收录；新建时只有保存。
    fn footer(&self, locale: Locale, cx: &Context<Self>) -> Div {
        let editing = self.source_id.is_some();
        let save = ActionButton::new("pending-save-draft", t(locale, "pending.save"))
            .in_dialog()
            .disabled(self.writing || (editing && !self.is_dirty()))
            .on_click(cx.listener(|this, _, window, cx| this.submit(false, window, cx)));
        let collect = editing.then(|| {
            ActionButton::new("pending-collect-local", t(locale, "pending.collect_local"))
                .primary()
                .in_dialog()
                .disabled(self.writing)
                .on_click(cx.listener(|this, _, window, cx| this.submit(true, window, cx)))
        });
        h_flex()
            .w_full()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.0))
                    .when(editing, |start| start.child(self.delete_button(locale, cx)))
                    .children(
                        self.feedback
                            .read(cx)
                            .feedback()
                            .map(|notice| dialog_notice(notice).flex_1()),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(8.0))
                    .child(if editing { save } else { save.primary() })
                    .children(collect),
            )
    }
}

impl Render for PendingDraftDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let theme = &theme;
        let focused =
            |area: &Entity<TextareaState>| area.read(cx).focus_handle(cx).is_focused(window);
        let text = |title: &'static str, field: DraftField, error: Option<&'static str>| {
            self.text_field(title, field, error, locale, theme)
        };
        let area = |title: &'static str,
                    hint: Option<&'static str>,
                    area: &Entity<TextareaState>,
                    error: Option<&'static str>| {
            self.area_field(title, hint, area, error, (locale, theme), focused(area))
        };

        let main = field_group(theme)
            .when(
                self.source_id.is_none() || self.errors.identity.is_some(),
                |group| group.child(self.coords_field(locale, theme, window, cx)),
            )
            .child(text(
                "pending.fields.release_repo",
                DraftField::ReleaseRepo,
                self.errors.release_repo,
            ))
            .child(field_pair(
                text("pending.fields.name", DraftField::Name, self.errors.name),
                self.category_field(locale, theme, cx),
                theme,
            ))
            .child(area(
                "pending.fields.description",
                None,
                &self.description_input,
                self.errors.description,
            ))
            .child(field_pair(
                text(
                    "pending.fields.license",
                    DraftField::License,
                    self.errors.license,
                ),
                text(
                    "pending.fields.default_version",
                    DraftField::DefaultVersion,
                    None,
                ),
                theme,
            ))
            .child(text(
                "pending.fields.homepage",
                DraftField::Homepage,
                self.errors.homepage,
            ));
        let supplemental = || {
            field_group(theme)
                .child(field_pair(
                    text(
                        "pending.fields.category_name",
                        DraftField::CategoryName,
                        None,
                    ),
                    text("pending.fields.aliases", DraftField::Aliases, None),
                    theme,
                ))
                .child(text("pending.fields.icon", DraftField::Icon, None))
                .child(area(
                    "pending.fields.description_en",
                    None,
                    &self.description_en_input,
                    None,
                ))
        };
        let runtime = || {
            field_group(theme)
                .child(text(
                    "pending.fields.platforms",
                    DraftField::Platforms,
                    None,
                ))
                .child(area(
                    "pending.fields.identifiers",
                    Some("pending.identifiers_hint"),
                    &self.identifiers_input,
                    self.errors.identifiers,
                ))
        };
        let body = main.child(
            v_flex()
                .w_full()
                .pt(theme.space(4.0))
                // 末尾是展开标题，本身带留白
                .mb(theme.space(-12.0))
                .child(self.section(
                    "pending-toggle-sec-b",
                    "pending.sections.supplemental",
                    DraftSection::Supplement,
                    supplemental,
                    (locale, theme),
                    cx,
                ))
                .child(self.section(
                    "pending-toggle-sec-c",
                    "pending.sections.runtime",
                    DraftSection::Runtime,
                    runtime,
                    (locale, theme),
                    cx,
                )),
        );

        let id = self.source_id.as_deref().unwrap_or(&self.item.id);
        let title = [self.item.name.trim(), id, t(locale, "pending.new_draft")]
            .into_iter()
            .find(|text| !text.is_empty())
            .unwrap_or_default()
            .to_string();
        ModalShell::new("pending-draft")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Md)
            .icon(self.header_icon(&title, id, theme))
            .when(!id.is_empty() && id != title, |shell| {
                shell.subtitle(id.to_string())
            })
            .title(title)
            .close_disabled(self.writing)
            .on_close(cx.listener(|this, _, _, cx| this.request_close(cx)))
            .body(body)
            .footer(self.footer(locale, cx))
    }
}

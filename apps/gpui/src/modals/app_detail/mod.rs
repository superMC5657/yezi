//! 应用详情弹窗（`AppDetailModal`）：
//! 顶栏操作与 L1–L5 图标轮换、OS/Arch 资产排序与三态安装/便携/仅下载、多语言 README Markdown（零直连图片缓存）
//! 以及底部零网络相似开源项目原地对比跳转。

pub mod asset_list;
pub mod header;
pub mod install_actions;
mod readme_preview;
pub mod readme_section;
pub mod similar_apps;

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::components::controls::render_vertical_scrollbar;
use crate::components::{FocusScroll, RevealOnFocus as _};
use crate::i18n::{t_args, Locale};
use crate::modals::app_detail::asset_list::{
    prepare_sorted_assets, render_asset_list, SortedAssetsResult,
};
use crate::modals::app_detail::header::{render_detail_header, DetailHeaderState};
use crate::modals::app_detail::install_actions::{render_install_actions, InstallActionsProps};
use crate::modals::app_detail::readme_section::{
    render_readme_section, ReadmeLang, ReadmeSectionProps,
};
use crate::modals::app_detail::similar_apps::render_similar_apps;
use crate::modals::modal_shell::{modal_width, MODAL_PADDING};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{AppEvent, AppStore, AssetImageCache, OpenModal};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::plugins::{TextCommands, TextSource};
use gpui::{
    div, point, prelude::FluentBuilder as _, px, App, AppContext as _, AsyncApp, Context, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::v_flex;
use std::sync::Arc;
use std::{ops::Deref, rc::Rc};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconCycleResult;
use yezi_core::models::{AppCore, AppDetail, AppSummary, ReadmeVariant, ReleaseAsset};
use yezi_core::services::{SimilarAppItem, SimilarAppsQuery};

/// 从 `AppDetail` 或 `AppStore` 骨架投影出的详情视图快照。
#[derive(Clone)]
pub struct DetailSnapshot {
    pub app_store: Entity<AppStore>,
    pub summary: Rc<AppSummary>,
    pub release: Option<yezi_core::models::ReleaseRecord>,
    pub cached_at: Option<i64>,
    pub is_stale: Option<bool>,
}

impl Deref for DetailSnapshot {
    type Target = AppCore;
    fn deref(&self) -> &Self::Target {
        &self.summary.core
    }
}

impl DetailSnapshot {
    fn from_parts(
        app_store: Entity<AppStore>,
        app_id: &str,
        detail: Option<&AppDetail>,
        cx: &App,
    ) -> Self {
        crate::frame_trace::count("28.detail.snapshot");
        let (owner_fb, repo_fb) = app_id
            .split_once('/')
            .map(|(o, r)| (o.to_string(), r.to_string()))
            .unwrap_or_else(|| (String::new(), app_id.to_string()));

        let core = detail
            .map(|d| d.core.clone())
            .or_else(|| {
                app_store
                    .read(cx)
                    .catalog
                    .find_by_id(app_id)
                    .map(|s| s.core.clone())
            })
            .unwrap_or_else(|| AppCore {
                id: app_id.to_string(),
                name: repo_fb.clone(),
                description_en: None,
                owner: owner_fb,
                repo: repo_fb,
                icon: String::new(),
                icon_bg: crate::theme::DEFAULT_ICON_BG.to_string(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: "external".to_string(),
                category_name: String::new(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: Vec::new(),
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            });

        Self {
            app_store,
            summary: Rc::new(AppSummary { core }),
            release: detail.and_then(|d| d.release.clone()),
            cached_at: detail.and_then(|d| d.cached_at),
            is_stale: detail.and_then(|d| d.is_stale),
        }
    }
}

/// 应用详情弹窗 GPUI 实体视图。
pub struct AppDetailModal {
    detail_read: TaskSlot,
    readme_read: TaskSlot,
    similar_read: TaskSlot,
    icon_read: TaskSlot,
    app_store: Entity<AppStore>,
    app_id: String,
    reads_closed: bool,
    req_seq: u64,
    detail: Option<AppDetail>,
    snapshot: Option<Rc<DetailSnapshot>>,
    asset_projection: Option<(Option<String>, Rc<SortedAssetsResult>)>,
    is_loading: bool,
    is_refreshing: bool,
    refresh_success_notice: bool,
    refresh_notice_seq: u64,
    load_error: Option<String>,
    selected_asset_name: Option<String>,
    selected_package_choice: Option<[u8; 32]>,
    show_all_assets: bool,
    /// 已打开的安装位置弹窗，以及它对应的安装选择
    install_location: Option<(OpenModal, (String, ReleaseAsset))>,
    icon_cycle: Option<IconCycleResult>,
    is_cycling_icon: bool,
    readme: crate::components::markdown_view::MarkdownDocument,
    readme_nav: Option<crate::components::markdown_view::ReadmeNavigation>,
    readme_contents: bool,
    commands: Entity<TextCommands>,
    /// 插件结果是否正占用正文的位置，以及切换前正文滚动到哪里。
    replaced: bool,
    readme_offset: gpui::Point<gpui::Pixels>,
    preview: Option<readme_preview::Preview>,
    readme_variants: Vec<ReadmeVariant>,
    readme_lang: ReadmeLang,
    variants_loading: bool,
    has_user_selected_readme_lang: bool,
    #[cfg(test)]
    last_variants_force_refresh: Option<bool>,
    similar_items: Vec<SimilarAppItem>,
    target_alternatives: Vec<String>,
    scroll_handle: ScrollHandle,
    asset_scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    pub(super) owner_focus_handle: FocusHandle,
    asset_cache: Option<Entity<AssetImageCache>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for AppDetailModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppDetailModal {
    pub fn new(
        app_store: Entity<AppStore>,
        app_id: String,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let asset_cache = AssetImageCache::try_global(cx);
        let sub_store = cx.observe(&app_store, |this, _, cx| {
            if this.detail.is_none() {
                this.snapshot = None;
            }
            this.dismiss_stale_install_location(cx);
            cx.notify();
        });
        let sub_events = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| match event {
            AppEvent::DetailCacheInvalidate { app_id }
                if canonical_lookup_id(app_id) == canonical_lookup_id(&this.app_id) =>
            {
                this.readme_variants.clear();
                this.variants_loading = false;
                if this.detail.as_ref().is_some_and(|d| d.release.is_some()) {
                    this.clear_release_selection(cx);
                }
                this.begin_load_for_current(false, cx);
            }
            AppEvent::CatalogSynced
                if this.detail.is_none()
                    || this.detail.as_ref().is_some_and(|d| d.release.is_some()) =>
            {
                this.clear_release_selection(cx);
                this.begin_load_for_current(false, cx);
            }
            AppEvent::OAuthChanged => {
                this.preview = None;
                this.readme_variants.clear();
                this.variants_loading = false;
                if this.detail.as_ref().is_some_and(|d| d.is_private) {
                    this.detail = None;
                    this.invalidate_detail_projection();
                    this.dismiss_stale_install_location(cx);
                }
                this.begin_load_for_current(false, cx);
            }
            _ => {}
        });
        let commands = cx.new(|cx| TextCommands::new(app_store.clone(), cx));
        let sub_commands = cx.observe(&commands, |this, commands, cx| {
            let replaced = commands.read(cx).replaces();
            if this.replaced != replaced {
                this.replaced = replaced;
                if replaced {
                    this.readme_offset = this.scroll_handle.offset();
                } else {
                    this.scroll_handle.set_offset(this.readme_offset);
                }
            }
            cx.notify();
        });
        let subs = vec![sub_store, sub_events, sub_commands];

        let mut modal = Self {
            detail_read: TaskSlot::default(),
            readme_read: TaskSlot::default(),
            similar_read: TaskSlot::default(),
            icon_read: TaskSlot::default(),
            app_store,
            app_id: app_id.clone(),
            reads_closed: false,
            req_seq: 0,
            detail: None,
            snapshot: None,
            asset_projection: None,
            is_loading: true,
            is_refreshing: force_refresh,
            refresh_success_notice: false,
            refresh_notice_seq: 0,
            load_error: None,
            selected_asset_name: None,
            selected_package_choice: None,
            show_all_assets: false,
            install_location: None,
            icon_cycle: None,
            is_cycling_icon: false,
            readme: Default::default(),
            readme_nav: None,
            readme_contents: false,
            commands,
            replaced: false,
            readme_offset: Default::default(),
            preview: None,
            readme_variants: Vec::new(),
            readme_lang: ReadmeLang::from_locale(Locale::current(cx)),
            variants_loading: false,
            has_user_selected_readme_lang: false,
            #[cfg(test)]
            last_variants_force_refresh: None,
            similar_items: Vec::new(),
            target_alternatives: Vec::new(),
            scroll_handle: ScrollHandle::new(),
            asset_scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            owner_focus_handle: cx.focus_handle().tab_stop(true),
            asset_cache,
            _subscriptions: subs,
        };
        modal.record_visit(cx);
        modal.begin_load_for_current(force_refresh, cx);
        modal
    }

    pub fn app_store(&self) -> &Entity<AppStore> {
        &self.app_store
    }

    pub fn current_app_id(&self) -> &str {
        &self.app_id
    }

    pub fn req_seq(&self) -> u64 {
        self.req_seq
    }

    pub fn detail(&self) -> Option<&AppDetail> {
        self.detail.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.is_loading
    }

    pub fn selected_asset_name(&self) -> Option<&str> {
        self.selected_asset_name.as_deref()
    }

    pub fn show_all_assets(&self) -> bool {
        self.show_all_assets
    }

    pub fn readme_lang(&self) -> ReadmeLang {
        self.readme_lang
    }

    pub fn readme_variants(&self) -> &[ReadmeVariant] {
        &self.readme_variants
    }

    pub fn is_refreshing(&self) -> bool {
        self.is_refreshing
    }

    pub fn variants_loading(&self) -> bool {
        self.variants_loading
    }

    pub fn has_user_selected_readme_lang(&self) -> bool {
        self.has_user_selected_readme_lang
    }

    #[cfg(test)]
    pub fn last_variants_force_refresh(&self) -> Option<bool> {
        self.last_variants_force_refresh
    }

    pub fn similar_items(&self) -> &[SimilarAppItem] {
        &self.similar_items
    }

    #[cfg(test)]
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    #[cfg(test)]
    pub fn asset_scroll_handle(&self) -> &ScrollHandle {
        &self.asset_scroll_handle
    }

    /// 原地切换弹窗目标应用（如点击底部「相似开源项目」），同步改写 `modal_stack` 栈顶条目；
    /// `ModalHost` 发现栈顶仍为同一详情实例时复用本实体，不会重建或重复请求。
    pub fn switch_app(
        &mut self,
        next_app_id: String,
        force_refresh: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_for_app(next_app_id.clone(), force_refresh, cx);
        self.app_store.update(cx, |s, cx| {
            s.replace_or_open_app_detail(next_app_id, force_refresh, cx);
        });
    }

    /// 重置为新目标应用并发起一次加载（不触碰 `modal_stack`；供 `ModalHost` 外部替换复用）。
    pub fn reset_for_app(
        &mut self,
        next_app_id: String,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.preview = None;
        self.readme_contents = false;
        self.commands
            .update(cx, |commands, cx| commands.show(None, cx));
        self.replaced = false;
        self.app_id = next_app_id;
        self.detail = None;
        self.invalidate_detail_projection();
        self.refresh_success_notice = false;
        self.refresh_notice_seq = self.refresh_notice_seq.wrapping_add(1);
        self.load_error = None;
        self.selected_asset_name = None;
        self.selected_package_choice = None;
        self.show_all_assets = false;
        self.icon_cycle = None;
        self.is_cycling_icon = false;
        self.readme_variants.clear();
        self.variants_loading = false;
        self.has_user_selected_readme_lang = false;
        #[cfg(test)]
        {
            self.last_variants_force_refresh = None;
        }
        self.readme_lang = ReadmeLang::from_locale(Locale::current(cx));
        self.similar_items.clear();
        self.target_alternatives.clear();
        self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
        self.asset_scroll_handle.set_offset(point(px(0.0), px(0.0)));
        self.dismiss_stale_install_location(cx);
        self.record_visit(cx);
        self.begin_load_for_current(force_refresh, cx);
        cx.notify();
    }

    /// 注入详情响应（携带 `seq` 验证防乱序覆写；主要供测试与内部复用）。
    pub fn apply_loaded_detail(
        &mut self,
        seq: u64,
        detail: AppDetail,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.reads_closed || seq != self.req_seq {
            return false;
        }
        let was_refreshing = self.is_refreshing;
        self.is_loading = false;
        self.is_refreshing = false;
        self.load_error = None;
        if was_refreshing && detail.is_stale != Some(true) {
            self.refresh_success_notice = true;
            self.refresh_notice_seq = self.refresh_notice_seq.wrapping_add(1);
            let notice_seq = self.refresh_notice_seq;
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2800))
                    .await;
                let _ = this.update(cx, |modal, cx| {
                    if modal.refresh_notice_seq == notice_seq {
                        modal.refresh_success_notice = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let normalized_variants =
            normalize_readme_variants(detail.readme_variants.clone().unwrap_or_default());
        if !normalized_variants.is_empty() {
            self.readme_variants = normalized_variants;
            self.variants_loading = false;
            self.sync_readme_lang_to_variants(cx);
        } else if was_refreshing {
            self.readme_variants.clear();
        }
        if self.detail.as_ref().and_then(|d| d.release_target.as_ref())
            != detail.release_target.as_ref()
        {
            self.selected_asset_name = None;
            self.selected_package_choice = None;
        }
        self.detail = Some(detail.clone());
        self.invalidate_detail_projection();
        self.dismiss_stale_install_location(cx);
        self.sync_readme();
        self.app_store.update(cx, |store, cx| {
            store.apply_detail_write_through(&detail, cx);
        });
        cx.notify();
        true
    }

    /// 处理主详情拉取完成：应用详情并在强制刷新后串行补拉 README 变体（避免竞态）。
    pub fn on_detail_loaded(
        &mut self,
        seq: u64,
        force_refresh: bool,
        detail: AppDetail,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.apply_loaded_detail(seq, detail, cx) {
            return false;
        }
        self.load_similar_apps(cx);
        if force_refresh {
            if self.readme_variants.is_empty() {
                self.load_readme_variants(true, cx);
            }
        } else if self.readme_variants.is_empty() && !self.variants_loading {
            self.load_readme_variants(false, cx);
        }
        true
    }

    /// 写回按需加载的 README 变体（`seq` 过期丢弃；空结果不入缓存、不覆盖非强刷下的有效变体，但强刷返回空/失败时清空旧变体）。
    pub fn apply_loaded_readme_variants(
        &mut self,
        seq: u64,
        force_refresh: bool,
        res: Result<Vec<ReadmeVariant>, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.reads_closed || self.req_seq != seq {
            return false;
        }
        self.variants_loading = false;
        match res {
            Ok(raw) => {
                let normalized = normalize_readme_variants(raw);
                if !normalized.is_empty() {
                    self.readme_variants = normalized;
                } else if force_refresh {
                    self.readme_variants.clear();
                }
            }
            Err(_) => {
                if force_refresh {
                    self.readme_variants.clear();
                }
            }
        }
        self.sync_readme_lang_to_variants(cx);
        self.sync_readme();
        cx.notify();
        true
    }

    fn sync_readme_lang_to_variants(&mut self, cx: &App) {
        if self.has_user_selected_readme_lang || self.variants_loading {
            return;
        }
        let has_zh = self
            .readme_variants
            .iter()
            .any(|v| v.lang.eq_ignore_ascii_case("zh-CN"));
        let has_en = self
            .readme_variants
            .iter()
            .any(|v| v.lang.eq_ignore_ascii_case("en-US"));
        let desired = match (has_zh, has_en) {
            (true, true) => ReadmeLang::from_locale(Locale::current(cx)),
            (true, false) => ReadmeLang::ZhCn,
            (false, true) => ReadmeLang::EnUs,
            (false, false) => return,
        };
        self.readme_lang = desired;
    }

    fn clear_release_selection(&mut self, cx: &mut Context<Self>) {
        self.detail = None;
        self.selected_asset_name = None;
        self.selected_package_choice = None;
        self.invalidate_detail_projection();
        self.dismiss_stale_install_location(cx);
    }

    pub fn select_asset(&mut self, name: String, cx: &mut Context<Self>) {
        if self.read_only_release() {
            return;
        }
        self.selected_package_choice = self
            .detail
            .as_ref()
            .and_then(|d| d.releases.iter().find(|a| a.name == name))
            .and_then(|a| a.actions?.observed_package_choice);
        self.selected_asset_name = Some(name);
        cx.notify();
    }

    pub(super) fn selected_observed_package(&self) -> Option<(&str, [u8; 32])> {
        if self.is_loading || self.is_refreshing {
            return None;
        }
        let name = self.selected_asset_name.as_deref()?;
        let current = self
            .detail
            .as_ref()?
            .releases
            .iter()
            .find(|a| a.name == name)?
            .actions?
            .observed_package_choice?;
        (self.selected_package_choice == Some(current)).then_some((name, current))
    }

    pub fn toggle_show_all_assets(&mut self, cx: &mut Context<Self>) {
        self.show_all_assets = !self.show_all_assets;
        cx.notify();
    }

    pub fn set_readme_lang(&mut self, lang: ReadmeLang, cx: &mut Context<Self>) {
        self.has_user_selected_readme_lang = true;
        if self.readme_lang != lang {
            self.readme_lang = lang;
            self.sync_readme();
            cx.notify();
        }
    }

    pub fn force_refresh(&mut self, cx: &mut Context<Self>) {
        self.begin_load_for_current(true, cx);
    }

    fn release_target(&self) -> Option<&yezi_core::models::SharedReleaseTarget> {
        self.detail.as_ref().and_then(|d| d.release_target.as_ref())
    }

    /// 显示中的安装包与它所属的版本号。安装位置弹窗只对打开那一刻的这份选择有效。
    fn install_choice(&mut self, cx: &App) -> Option<(String, ReleaseAsset)> {
        let snap = self.snapshot(cx);
        let asset = self.sorted_assets(&snap.repo).primary.clone()?;
        Some((snap.latest_version.clone(), asset))
    }

    /// 便携程序先选安装位置，确认后才开始安装。
    pub(super) fn open_install_location(&mut self, cx: &mut Context<Self>) {
        let Some(choice) = self.install_choice(cx) else {
            return;
        };
        let dialog = OpenModal::InstallLocation {
            app_id: self.snapshot(cx).id.clone(),
            asset: (&choice.1).into(),
            selected_asset: self.selected_asset_name.clone(),
            release_target: self.release_target().cloned(),
        };
        self.install_location = Some((dialog.clone(), choice));
        self.app_store
            .update(cx, |store, cx| store.open_modal(dialog, cx));
    }

    /// 刷新换了版本或安装包、或应用已装好时，关掉还开着的安装位置弹窗，免得按旧选择安装。
    fn dismiss_stale_install_location(&mut self, cx: &mut Context<Self>) {
        let Some((dialog, reviewed)) = self.install_location.take() else {
            return;
        };
        let store = self.app_store.read(cx);
        if !store.navigation.modal_stack.contains(&dialog) {
            return;
        }
        if !store.library.is_installed(&self.app_id)
            && matches!(&dialog, OpenModal::InstallLocation { release_target, .. } if release_target.as_ref() == self.release_target())
            && self.install_choice(cx).as_ref() == Some(&reviewed)
        {
            self.install_location = Some((dialog, reviewed));
            return;
        }
        self.app_store
            .update(cx, |store, cx| store.close_modal(&dialog, cx));
    }

    pub fn cycle_icon(&mut self, cx: &mut Context<Self>) {
        if self.is_cycling_icon {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;
        self.is_cycling_icon = true;
        cx.notify();

        spawn_core(
            cx,
            async move { core.icons().cycle_app_icon(&id_owned).await },
            move |this, res, cx| {
                this.apply_icon_cycle_result(seq, res.map_err(|e| e.to_string()), cx);
            },
        )
        .detach();
    }

    /// 写回图标轮换结果（`seq` 过期则丢弃）：成功时同步 `IconStore` 与目录图标，失败弹错误 Toast。
    pub fn apply_icon_cycle_result(
        &mut self,
        seq: u64,
        res: Result<IconCycleResult, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.req_seq != seq {
            return false;
        }
        self.is_cycling_icon = false;
        let locale = Locale::current(cx);
        match res {
            Ok(cycle) => {
                if !cycle.is_cataloged && self.icon_cycle.as_ref().is_some_and(|c| c.is_cataloged) {
                    cx.notify();
                    return true;
                }
                if let Some(icon_store) = self.app_store.read(cx).icon_store() {
                    let id_for_store = self.app_id.clone();
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_cycle_result(&id_for_store, &cycle, cx);
                    });
                }
                self.icon_cycle = Some(cycle);
            }
            Err(err) => {
                self.app_store.update(cx, |s, cx| {
                    s.emit_toast(
                        t_args(
                            locale,
                            "toast.icon_cycle_failed",
                            &[("error", err.as_str())],
                        ),
                        NoticeTone::Error,
                        cx,
                    );
                });
            }
        }
        cx.notify();
        true
    }

    pub fn icon_cycle(&self) -> Option<&IconCycleResult> {
        self.icon_cycle.as_ref()
    }

    pub fn is_cycling_icon(&self) -> bool {
        self.is_cycling_icon
    }

    pub fn toggle_github_star(&mut self, cx: &mut Context<Self>) {
        let state = self.app_store.read(cx).repository_star(&self.app_id);
        let Some(starred) = state.starred else {
            return;
        };
        self.app_store.update(cx, |store, cx| {
            store.request_repository_star(&self.app_id, Some(!starred), cx, |_| {});
        });
    }

    fn sync_readme(&mut self) {
        let base = self
            .detail
            .as_ref()
            .map_or("", |d| d.readme_markdown.as_str());
        let active = readme_section::pick_active_readme_markdown(
            base,
            &self.readme_variants,
            self.readme_lang,
        );
        if self.readme.matches(active) {
            return;
        }
        self.readme_contents = false;
        self.readme_nav = None;
        self.preview = None;
        self.readme = active.to_owned().into();
    }

    /// 插件命令只针对当前显示的这份原文。
    fn text_source(&self) -> Option<TextSource> {
        let shown = !self.is_loading
            && !self.variants_loading
            && self.load_error.is_none()
            && !self.readme.is_empty();
        let lang = self.readme_lang.as_str();
        let translated = self
            .readme_variants
            .iter()
            .any(|v| v.lang.eq_ignore_ascii_case(lang) && !v.markdown.trim().is_empty());
        shown.then(|| TextSource {
            app_id: self.app_id.clone(),
            kind: yezi_core::services::plugins::Kind::Readme,
            language: if translated {
                lang.into()
            } else {
                String::new()
            },
            release_id: None,
            tag: None,
            text: self.readme.clone(),
        })
    }

    fn cancel_reads(&mut self) {
        self.detail_read.cancel();
        self.readme_read.cancel();
        self.similar_read.cancel();
        self.icon_read.cancel();
        self.variants_loading = false;
    }

    #[cfg(test)]
    pub(crate) fn attach_pending_detail_read(
        &mut self,
        task: impl std::future::Future<Output = ()> + Send + 'static,
        delivered: std::rc::Rc<std::cell::Cell<bool>>,
        cx: &mut Context<Self>,
    ) {
        let task = spawn_core(cx, task, move |_, (), _| delivered.set(true));
        self.detail_read.replace(task);
    }

    pub(crate) fn close_reads(&mut self) {
        self.reads_closed = true;
        self.cancel_reads();
    }

    fn record_visit(&self, cx: &mut Context<Self>) {
        let id_for_unmask = self.app_id.clone();
        self.app_store.update(cx, |s, cx| {
            s.unmask_recent_view(&id_for_unmask, cx);
            s.record_app_view(&id_for_unmask, cx);
        });
    }

    fn begin_load_for_current(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        if self.reads_closed {
            return;
        }
        self.cancel_reads();
        self.req_seq = self.req_seq.wrapping_add(1);
        self.is_loading = self.detail.is_none();
        self.is_refreshing = force_refresh;
        self.load_error = None;
        if force_refresh {
            // 强制刷新详情期间先清空旧变体并暂缓并发变体请求，待主详情返回后再携带 force_refresh=true 穿透重拉。
            self.readme_variants.clear();
            self.variants_loading = false;
        }

        self.sync_readme();
        self.load_detail(force_refresh, cx);
        self.load_similar_apps(cx);
        if !force_refresh {
            self.load_readme_variants(false, cx);
        }
        self.load_star_and_icon_state(cx);
    }

    fn load_detail(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.is_loading = false;
            self.is_refreshing = false;
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;

        let task = spawn_core(
            cx,
            async move {
                let detail = core
                    .detail()
                    .get_app_details(&id_owned, force_refresh)
                    .await?;
                Ok::<_, yezi_core::AppError>(detail)
            },
            move |this, res, cx| {
                if this.reads_closed || this.req_seq != seq {
                    return;
                }
                match res {
                    Ok(detail) => {
                        this.on_detail_loaded(seq, force_refresh, detail, cx);
                    }
                    Err(err) => {
                        this.is_loading = false;
                        this.is_refreshing = false;
                        this.load_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        );
        self.detail_read.replace(task);
    }

    fn load_readme_variants(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            self.last_variants_force_refresh = Some(force_refresh);
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.variants_loading = false;
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;
        self.variants_loading = true;

        let task = spawn_core(
            cx,
            async move {
                core.detail()
                    .get_readme_variants(&id_owned, force_refresh)
                    .await
            },
            move |this, res, cx| {
                this.apply_loaded_readme_variants(
                    seq,
                    force_refresh,
                    res.map(|r| r.variants).map_err(|e| e.to_string()),
                    cx,
                );
            },
        );
        self.readme_read.replace(task);
    }

    fn load_similar_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let snap = self.snapshot(cx);
        let seq = self.req_seq;
        let query = SimilarAppsQuery {
            app_id: snap.id.clone(),
            name: (!snap.name.is_empty()).then(|| snap.name.clone()),
            owner: (!snap.owner.is_empty()).then(|| snap.owner.clone()),
            category: (!snap.category.is_empty()).then(|| snap.category.clone()),
            description: (!snap.description.is_empty()).then(|| snap.description.clone()),
            description_en: snap.description_en.clone(),
            limit: Some(4),
        };

        let task = spawn_core(
            cx,
            async move { core.detail().get_similar_apps(query).await },
            move |this, res, cx| {
                if this.reads_closed || this.req_seq != seq {
                    return;
                }
                if let Ok(resp) = res {
                    this.similar_items = resp.items;
                    if !resp.target_alternatives.is_empty() {
                        this.target_alternatives = resp.target_alternatives;
                    }
                    // 预热推荐项确认图标
                    if let Some(icon_store) = this.app_store.read(cx).icon_store() {
                        let rows: Vec<(String, String)> = this
                            .similar_items
                            .iter()
                            .filter(|i| !i.app.core.icon.trim().is_empty())
                            .map(|i| (i.app.core.id.clone(), i.app.core.icon.clone()))
                            .collect();
                        if !rows.is_empty() {
                            icon_store.update(cx, |s, cx| {
                                let refs: Vec<(&str, &str)> = rows
                                    .iter()
                                    .map(|(id, url)| (id.as_str(), url.as_str()))
                                    .collect();
                                s.queue_assembled_row_icons(&refs, cx);
                            });
                        }
                    }
                    cx.notify();
                }
            },
        );
        self.similar_read.replace(task);
    }

    fn load_star_and_icon_state(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;
        self.app_store.update(cx, |store, cx| {
            store.request_repository_star(&self.app_id, None, cx, |_| {});
        });

        let task = spawn_core(
            cx,
            async move { core.icons().restore_or_fetch_icon_cycle(&id_owned).await },
            move |this, res, cx| {
                if this.reads_closed || this.req_seq != seq {
                    return;
                }
                if let Ok(cycle) = res {
                    if !cycle.is_cataloged
                        && (this.is_cycling_icon
                            || this.icon_cycle.as_ref().is_some_and(|c| c.is_cataloged))
                    {
                        return;
                    }
                    if let Some(icon_store) = this.app_store.read(cx).icon_store() {
                        let result = icon_store
                            .update(cx, |s, cx| s.admit_restored_icon(&this.app_id, &cycle, cx));
                        if !cycle.is_cataloged && !result.accepted {
                            return;
                        }
                    }
                    this.icon_cycle = Some(cycle);
                    cx.notify();
                }
            },
        );
        self.icon_read.replace(task);
    }
}

impl AppDetailModal {
    fn invalidate_detail_projection(&mut self) {
        self.snapshot = None;
        self.asset_projection = None;
    }

    fn snapshot(&mut self, cx: &App) -> Rc<DetailSnapshot> {
        self.snapshot
            .get_or_insert_with(|| {
                Rc::new(DetailSnapshot::from_parts(
                    self.app_store.clone(),
                    &self.app_id,
                    self.detail.as_ref(),
                    cx,
                ))
            })
            .clone()
    }

    fn read_only_release(&self) -> bool {
        use yezi_core::models::ReleaseStatus;
        self.detail.as_ref().is_some_and(|d| {
            (d.is_stale == Some(true)
                && d.release_target.is_none()
                && d.core.forge.as_deref() == Some("github"))
                || d.release.as_ref().is_some_and(|r| {
                    matches!(r.status, ReleaseStatus::Unavailable | ReleaseStatus::Empty)
                })
        })
    }

    fn sorted_assets(&mut self, repo: &str) -> Rc<SortedAssetsResult> {
        if let Some((_, result)) = self
            .asset_projection
            .as_ref()
            .filter(|(name, _)| name == &self.selected_asset_name)
        {
            return result.clone();
        }
        let releases = self.detail.as_ref().map_or(&[][..], |d| &d.releases);
        crate::frame_trace::count("28.detail.assets");
        let mut result = prepare_sorted_assets(
            releases,
            (!repo.is_empty()).then_some(repo),
            self.selected_asset_name.as_deref(),
        );
        if self.read_only_release() {
            result.primary = None;
        }
        let result = Rc::new(result);
        self.asset_projection = Some((self.selected_asset_name.clone(), result.clone()));
        result
    }
}

impl Render for AppDetailModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app_store.read(cx).track_task(&self.app_id, window);
        if let Some(preview) = &self.preview {
            if preview.dark == YeziTheme::global(cx).is_dark() {
                return self.render_preview(window, cx);
            }
            // 预览替代正文，主题变化时返回正文重新选择 picture 图源。
            self.preview = None;
        }
        let snap = self.snapshot(cx);
        let star = self.app_store.read(cx).repository_star(&self.app_id);
        let sorted_assets = self.sorted_assets(&snap.repo);

        let header = render_detail_header(
            &snap,
            DetailHeaderState {
                primary_asset: sorted_assets.primary.as_ref(),
                icon_cycle: self.icon_cycle.as_ref(),
                is_cycling_icon: self.is_cycling_icon,
                is_starred: star.starred.unwrap_or(false),
                is_starring: star.pending,
                star_unknown: star.starred.is_none(),
                stars: star.stars.unwrap_or(snap.stars),
                is_loading: self.is_loading,
                is_refreshing: self.is_refreshing,
                refresh_success_notice: self.refresh_success_notice,
                load_error: self.load_error.as_deref(),
                target_alternatives: &self.target_alternatives,
                owner_focus_handle: &self.owner_focus_handle,
            },
            cx,
        );

        let total_assets_count = sorted_assets.all_sorted.len();
        let install_bar = render_install_actions(
            &snap,
            InstallActionsProps {
                primary_asset: sorted_assets.primary.as_ref(),
                selected_asset_name: self.selected_asset_name.as_deref(),
                observed_package: self.selected_observed_package(),
                total_assets_count,
                show_all_assets: self.show_all_assets,
                is_loading: self.is_loading || self.is_refreshing,
                load_error: self.load_error.as_deref(),
            },
            cx,
        );

        let show_asset_drawer = self.show_all_assets && total_assets_count > 0;
        let is_busy_for_assets = {
            let key = canonical_lookup_id(&snap.id);
            let st = self.app_store.read(cx);
            st.library.installing_app_ids.contains(&key)
                || st
                    .downloads
                    .get(&snap.id)
                    .is_some_and(|t| t.status.is_active())
        };
        let asset_section = render_asset_list(
            &sorted_assets,
            self.show_all_assets,
            is_busy_for_assets || self.read_only_release() || self.is_refreshing,
            self.selected_observed_package().map(|(name, _)| name),
            &self.asset_scroll_handle,
            cx,
        );

        let mut repo_ctx = crate::components::MarkdownRepoContext::new(
            snap.owner.clone(),
            snap.repo.clone(),
            snap.forge_host
                .clone()
                .unwrap_or_else(|| "github.com".into()),
            Some(snap.id.clone()),
        );
        repo_ctx.readme = true;
        let nav = self.readme.navigation(&repo_ctx, window, cx);
        self.readme_nav = Some(nav.clone());
        let source = self.text_source();
        self.commands
            .update(cx, |commands, cx| commands.show(source, cx));
        let readme_section = render_readme_section(
            &snap,
            ReadmeSectionProps {
                readme: &self.readme,
                nav,
                repo_ctx,
                scroll: self.scroll_handle.clone(),
                contents: self.readme_contents,
                commands: self.commands.clone(),
                variants: &self.readme_variants,
                active_lang: self.readme_lang,
                variants_loading: self.variants_loading,
                is_loading: self.is_loading,
                load_error: self.load_error.as_deref(),
                asset_cache: self.asset_cache.clone(),
            },
            cx,
        );

        let theme = YeziTheme::global(cx);
        let padding = theme.space(MODAL_PADDING);
        let gap = theme.space(16.0);
        let content_width = modal_width(ModalSize::Lg, window, theme) - padding * 2.0 - px(2.0);
        let similar_section =
            render_similar_apps(&self.similar_items, &self.app_store, content_width, cx);

        let body = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .id("detail-modal-scroll-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .map(|area| FocusScroll::new(&self.scroll_handle).vertical(area, gap))
                    .p(padding)
                    .child(
                        v_flex()
                            .w_full()
                            .gap(gap)
                            .child(div().w_full().child(install_bar).reveal_on_focus())
                            .when(show_asset_drawer, |col| col.child(asset_section))
                            .child(readme_section)
                            .when(!self.similar_items.is_empty(), |col| {
                                col.child(similar_section)
                            }),
                    ),
            )
            .child(render_vertical_scrollbar(
                "detail-modal-body-scrollbar",
                &self.scroll_handle,
            ));

        ModalShell::new("yezi-app-detail-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Lg)
            .flush()
            .scrollable_body(false)
            .custom_header(header)
            .body(body)
    }
}

fn normalize_readme_variants(variants: Vec<ReadmeVariant>) -> Vec<ReadmeVariant> {
    variants
        .into_iter()
        .filter(|v| !v.markdown.trim().is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::models::InstallPlacement;

    fn cycle(level: i32) -> IconCycleResult {
        IconCycleResult {
            path: None,
            remote_url: format!("https://example.com/l{level}.png"),
            level,
            source: String::new(),
            is_fallback: level > 1,
            total_levels: 5,
            is_cataloged: false,
        }
    }

    #[gpui::test]
    fn cycle_icon_result_applies_current_seq_and_drops_stale(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/alpha".into(), false, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(!m.apply_icon_cycle_result(seq + 7, Ok(cycle(3)), cx));
            assert!(m.icon_cycle().is_none());

            assert!(m.apply_icon_cycle_result(seq, Ok(cycle(3)), cx));
            assert_eq!(m.icon_cycle().map(|c| c.level), Some(3));
            assert!(!m.is_cycling_icon());

            // 失败时保留上一级结果，仅解除忙碌态
            assert!(m.apply_icon_cycle_result(seq, Err("boom".into()), cx));
            assert_eq!(m.icon_cycle().map(|c| c.level), Some(3));
            assert!(!m.is_cycling_icon());
        });

        // 原地切换应用会清空轮换结果并使旧序号失效
        vcx.update(|_, cx| {
            modal.update(cx, |m, cx| m.reset_for_app("acme/beta".into(), false, cx));
        });
        modal.update(&mut vcx, |m, cx| {
            assert!(m.icon_cycle().is_none());
            assert!(!m.apply_icon_cycle_result(seq, Ok(cycle(4)), cx));
        });
    }

    #[gpui::test]
    fn issue28_detail_progress_uses_same_snapshot(cx: &mut TestAppContext) {
        use crate::frame_trace as trace;
        use yezi_core::events::CoreEvent;
        use yezi_core::models::{DownloadProgressPayload, DownloadState};
        let ((store, modal), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                let modal = cx
                    .new(|cx| AppDetailModal::new(store.clone(), "acme/issue28".into(), false, cx));
                modal.update(cx, |m, cx| {
                    assert!(m.apply_loaded_detail(
                        m.req_seq(),
                        make_detail("acme/issue28", false, None),
                        cx
                    ));
                });
                ((store, modal.clone()), Root::new(modal, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        let draw = |v: &mut VisualTestContext| {
            v.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        for _ in 0..3 {
            draw(&mut vcx);
            vcx.run_until_parked();
        }
        trace::enable_for_test();
        for downloaded_bytes in 1..=20 {
            store.update(&mut vcx, |s, cx| {
                s.handle_core_event(
                    &CoreEvent::DownloadProgress(DownloadProgressPayload {
                        attempt_id: None,
                        task_id: "acme/issue28".into(),
                        downloaded_bytes,
                        total_bytes: 100,
                        speed_bytes_per_sec: 1,
                        state: DownloadState::Downloading,
                        message: None,
                        file_name: Some("fixture.zip".into()),
                    }),
                    cx,
                )
            });
            vcx.run_until_parked();
            draw(&mut vcx);
        }
        assert_eq!(
            store.read_with(&vcx, |s, _| s
                .downloads
                .get("acme/issue28")
                .map(|t| t.downloaded_bytes)),
            Some(20)
        );
        let repeat = trace::value("28.detail.snapshot");
        assert_eq!(trace::value("28.detail.assets"), 0);
        modal.update(&mut vcx, |m, cx| {
            let mut d = make_detail("acme/issue28", false, None);
            d.core.name = "New metadata".into();
            assert!(m.apply_loaded_detail(m.req_seq(), d, cx));
        });
        for _ in 0..3 {
            draw(&mut vcx);
        }
        let update = trace::value("28.detail.snapshot") - repeat;
        assert_eq!(
            modal.read_with(&vcx, |m, _| m.detail().unwrap().core.name.clone()),
            "New metadata"
        );
        eprintln!("28 detail events=20 stable_build={repeat} changed_metadata_build={update}");
        assert!(update > 0);
        assert_eq!((repeat, update), (0, 1));
    }

    fn make_detail(id: &str, is_private: bool, variants: Option<Vec<ReadmeVariant>>) -> AppDetail {
        let (owner, repo) = id.split_once('/').unwrap_or(("acme", "demo"));
        AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: id.to_string(),
                name: repo.to_string(),
                description_en: None,
                owner: owner.to_string(),
                repo: repo.to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "desc".to_string(),
                stars: 1,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "v1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "Dev".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
            changelog: String::new(),
            readme_markdown: "# Main".to_string(),
            readme_variants: variants,
            releases: Vec::new(),
            cached_at: Some(1_700_000_000),
            is_stale: None,
            is_private,
        }
    }

    fn variant(lang: &str, md: &str) -> ReadmeVariant {
        ReadmeVariant {
            lang: lang.to_string(),
            path: if lang == "zh-CN" {
                "README.zh-CN.md".to_string()
            } else {
                "README.md".to_string()
            },
            markdown: md.to_string(),
            read_at: None,
        }
    }

    #[gpui::test]
    fn force_refresh_defers_variants_until_detail_loads_and_bypasses_cache(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/alpha".into(), false, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // 非强制打开会尝试请求非强制变体
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.last_variants_force_refresh(), Some(false));
        });

        let seq1 = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.on_detail_loaded(
                seq1,
                false,
                make_detail(
                    "acme/alpha",
                    false,
                    Some(vec![variant("zh-CN", "# 旧中文")])
                ),
                cx
            ));
            assert_eq!(m.readme_variants().len(), 1);
            m.set_readme_lang(ReadmeLang::ZhCn, cx);
            assert!(m.has_user_selected_readme_lang());

            // 触发强制刷新：立即清空旧变体，并在主详情刷新在途期间不抢跑请求非强制变体
            m.force_refresh(cx);
            assert!(m.readme_variants().is_empty());
            assert!(!m.variants_loading());
            assert_eq!(m.last_variants_force_refresh(), Some(false));
        });

        // 主详情返回不含变体 -> 触发携带 force_refresh=true 的变体穿透请求
        let seq_force = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.on_detail_loaded(
                seq_force,
                true,
                make_detail("acme/alpha", false, None),
                cx
            ));
            assert_eq!(m.last_variants_force_refresh(), Some(true));
        });

        // 若主详情已直接返回非空新变体，则直接采用而不重复发起 force_refresh 变体请求
        modal.update(&mut vcx, |m, cx| {
            m.force_refresh(cx);
        });
        let seq_force2 = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.on_detail_loaded(
                seq_force2,
                true,
                make_detail(
                    "acme/alpha",
                    false,
                    Some(vec![variant("zh-CN", "# 新中文")])
                ),
                cx
            ));
            assert_eq!(m.readme_variants()[0].markdown, "# 新中文");
        });
    }

    #[gpui::test]
    fn split_release_switch_clears_selection_and_rejects_a_late_same_tag_detail(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let id = "yetone/cumora";
        let modal =
            cx.update(|cx| cx.new(|cx| AppDetailModal::new(store.clone(), id.into(), false, cx)));
        let initial = modal.read_with(cx, |m, _| m.req_seq());
        store.update(cx, |s, cx| s.trigger_app_event(AppEvent::CatalogSynced, cx));
        modal.update(cx, |m, cx| {
            assert!(m.req_seq() > initial);
            assert!(!m.apply_loaded_detail(initial, make_detail(id, false, None), cx));
            let make = |repo: &str| {
                let mut detail = make_detail(id, false, None);
                detail.release_target = Some(
                    yezi_core::models::ReleaseTarget {
                        default_asset: None,
                        candidates: None,
                        digests: Default::default(),
                        app_id: id.into(),
                        repo: repo.into(),
                        id: "494102258".into(),
                        tag: "v0.21.1".into(),
                        assets: Some(Default::default()),
                    }
                    .into(),
                );
                detail.release = Some(yezi_core::models::ReleaseRecord {
                    apk_checksums: None,
                    asset_count: None,
                    asset_ids: Default::default(),
                    repo: repo.into(),
                    id: Some("494102258".into()),
                    page: Some(format!("https://github.com/{repo}/releases/tag/v0.21.1")),
                    date: None,
                    status: yezi_core::models::ReleaseStatus::Available,
                });
                detail.core.latest_version = "v0.21.1".into();
                detail
            };
            let first = m.req_seq();
            assert!(m.apply_loaded_detail(first, make("yetone/cumora-releases"), cx));
            m.select_asset("Cumora-Setup-0.21.1.exe".into(), cx);
            m.force_refresh(cx);
            let next = m.req_seq();
            assert!(m.apply_loaded_detail(next, make("org/second"), cx));
            assert!(m.selected_asset_name().is_none());
            assert!(!m.apply_loaded_detail(first, make("yetone/cumora-releases"), cx));
            assert_eq!(m.release_target().unwrap().repo, "org/second");
            assert!(m
                .snapshot(cx)
                .release
                .as_ref()
                .unwrap()
                .page
                .as_ref()
                .unwrap()
                .contains("org/second"));
            let mut replacement = make("org/second");
            let name = "Cumora-Setup-0.21.1.exe";
            Arc::make_mut(replacement.release_target.as_mut().unwrap()).assets =
                Some([(name.into(), "replacement".into())].into());
            m.select_asset(name.into(), cx);
            assert_eq!(m.selected_asset_name(), Some(name));
            assert!(m.apply_loaded_detail(next, replacement, cx));
            assert!(m.selected_asset_name().is_none());
            let mut stale = make("org/second");
            stale.release.as_mut().unwrap().status = yezi_core::models::ReleaseStatus::Unavailable;
            stale.release_target = None;
            stale.is_stale = Some(true);
            stale.releases.push(yezi_core::models::ReleaseAsset {
                upstream_id: None,
                name: "cumora.zip".into(),
                download_url: String::new(),
                size_bytes: 123,
                sha256: None,
                os: "windows".into(),
                arch: "x86_64".into(),
                kind: "portable_zip".into(),
                recommended: false,
                actions: None,
            });
            let mut legacy = stale.clone();
            legacy.release = None;
            assert!(m.apply_loaded_detail(next, legacy, cx));
            assert!(m.sorted_assets("cumora").primary.is_none());
            assert!(m.apply_loaded_detail(next, stale, cx));
            m.select_asset("cumora.zip".into(), cx);
            assert!(m.selected_asset_name().is_none());
            let assets = m.sorted_assets("cumora");
            assert_eq!(assets.all_sorted.len(), 1);
            assert!(assets.primary.is_none());
        });
    }

    #[gpui::test]
    #[cfg(debug_assertions)]
    fn split_detail_patches_version_and_date_together_and_ignores_stale_release(
        cx: &mut TestAppContext,
    ) {
        let store = init_detail_test_store(cx);
        store.update(cx,|store,_|{
            let id="acme/tool";
            let mut detail=make_detail(id,false,None);
            detail.core.released_at=Some("2020-01-01".into());
            store.catalog.full_catalog_apps=vec![yezi_core::models::AppSummary{core:detail.core.clone()}];
            detail.core.latest_version="latest".into();
            for date in [Some("2026-08-02"),None] {
                detail.release=Some(serde_json::from_value(serde_json::json!({"repo":"other/builds","id":"R1","date":date,"status":"available"})).unwrap());
                store.catalog.patch_detail_summary(&detail);
                let mut stale=detail.clone();
                stale.is_stale=Some(true);
                stale.core.latest_version="v1".into();
                store.catalog.patch_detail_summary(&stale);
                let row=&store.catalog.full_catalog_apps[0].core;
                assert_eq!(row.latest_version,"latest");
                assert_eq!(row.released_at.as_deref(),date);
            }
        });
    }

    #[gpui::test]
    fn logout_clears_other_learned_only_from_private_detail(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        store.update(cx, |store, cx| {
            let id = "acme/private";
            let mut detail = make_detail(id, true, None);
            detail.core.is_cataloged = Some(false);
            detail.core.platforms.clear();
            store.apply_detail_write_through(&detail, cx);
            assert!(store.platform_filter.resolved_other_ids.contains(id));
            store.handle_core_event(&yezi_core::events::CoreEvent::OAuthExpired, cx);
            assert!(!store.platform_filter.resolved_other_ids.contains(id));
        });
    }

    #[gpui::test]
    fn empty_variants_and_cross_events_isolate_and_clear_stale_state(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/priv".into(), false, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.on_detail_loaded(
                seq,
                false,
                make_detail("acme/priv", true, Some(vec![variant("zh-CN", "# 私有")])),
                cx
            ));
            // 非强刷返回空变体不覆盖有效变体，也不锁死后续重试
            assert!(m.apply_loaded_readme_variants(seq, false, Ok(vec![]), cx));
            assert_eq!(m.readme_variants().len(), 1);
            assert!(m.apply_loaded_readme_variants(
                seq,
                false,
                Ok(vec![variant("en-US", "# EN"), variant("zh-CN", "# 中文")]),
                cx
            ));
            assert_eq!(m.readme_variants().len(), 2);
            // 强刷返回空或错误时清理旧变体，回退主 README
            assert!(m.apply_loaded_readme_variants(seq, true, Err("net".into()), cx));
            assert!(m.readme_variants().is_empty());

            assert!(m.apply_loaded_readme_variants(
                seq,
                false,
                Ok(vec![variant("zh-CN", "# 恢复")]),
                cx
            ));
            m.set_readme_lang(ReadmeLang::ZhCn, cx);
        });

        // 1. 不匹配 app_id 的 DetailCacheInvalidate 不应干扰当前弹窗
        let seq_before = modal.read_with(&vcx, |m, _| m.req_seq());
        store.update(&mut vcx, |s, cx| {
            s.trigger_app_event(AppEvent::detail_cache_invalidate("other/repo"), cx);
        });
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.req_seq(), seq_before);
            assert_eq!(m.readme_variants().len(), 1);
        });

        // 2. 匹配 app_id 的 DetailCacheInvalidate 清空旧变体并推进 req_seq
        store.update(&mut vcx, |s, cx| {
            s.trigger_app_event(AppEvent::detail_cache_invalidate("Acme/Priv"), cx);
        });
        modal.read_with(&vcx, |m, _| {
            assert!(m.req_seq() > seq_before);
            assert!(m.readme_variants().is_empty());
        });

        // 3. OAuthChanged（登出/401）：清除私有仓库 detail 与变体，防止滞后响应回流
        let seq_logged_in = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.on_detail_loaded(
                seq_logged_in,
                false,
                make_detail("acme/priv", true, Some(vec![variant("zh-CN", "# 私有")])),
                cx
            ));
            assert!(m.detail().is_some());
        });
        store.update(&mut vcx, |s, cx| {
            s.library.oauth_user = None;
            s.trigger_app_event(AppEvent::OAuthChanged, cx);
        });
        modal.read_with(&vcx, |m, _| {
            assert!(m.req_seq() > seq_logged_in);
            assert!(
                m.detail().is_none(),
                "private detail must purge on OAuth logout"
            );
            assert!(m.readme_variants().is_empty());
        });

        // 4. 原地切换应用重置手动选择标志、变体与序号
        modal.update(&mut vcx, |m, cx| {
            m.set_readme_lang(ReadmeLang::ZhCn, cx);
            assert!(m.has_user_selected_readme_lang());
            m.reset_for_app("acme/next".into(), false, cx);
            assert!(!m.has_user_selected_readme_lang());
            assert!(m.readme_variants().is_empty());
            assert!(!m.apply_loaded_readme_variants(
                seq_logged_in,
                false,
                Ok(vec![variant("zh-CN", "# 滞后")]),
                cx
            ));
        });
    }

    #[gpui::test]
    fn readme_lang_auto_aligns_unless_user_selected(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/align".into(), false, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let seq1 = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.readme_lang(), ReadmeLang::EnUs);
            // 仅存在 zh-CN 变体且用户未手动选择时，自动对齐为 ZhCn
            assert!(m.apply_loaded_readme_variants(
                seq1,
                false,
                Ok(vec![variant("zh-CN", "# 仅中文")]),
                cx
            ));
            assert_eq!(m.readme_lang(), ReadmeLang::ZhCn);

            // 用户手动切换为 EnUs 后，新到达的 [zh-CN] 不应覆盖用户选择
            m.set_readme_lang(ReadmeLang::EnUs, cx);
            assert!(m.has_user_selected_readme_lang());
            assert!(m.apply_loaded_readme_variants(
                seq1,
                false,
                Ok(vec![variant("zh-CN", "# 仍中文")]),
                cx
            ));
            assert_eq!(m.readme_lang(), ReadmeLang::EnUs);

            // reset_for_app 重置手动选择标志后，再次恢复自动对齐
            m.reset_for_app("acme/align-next".into(), false, cx);
            assert!(!m.has_user_selected_readme_lang());
            assert_eq!(m.readme_lang(), ReadmeLang::EnUs);
        });

        let seq2 = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(
                seq2,
                make_detail(
                    "acme/align-next",
                    false,
                    Some(vec![variant("zh-CN", "# 仅中文")]),
                ),
                cx
            ));
            assert_eq!(m.readme_lang(), ReadmeLang::ZhCn);
        });
    }

    fn round_two_similar_window(
        cx: &mut TestAppContext,
    ) -> (Entity<AppDetailModal>, VisualTestContext) {
        use yezi_core::models::AppSummary;
        let mut modal = None;
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let m = cx.new(|cx| AppDetailModal::new(store, "acme/source".into(), false, cx));
            m.update(cx, |m, cx| {
                m.apply_loaded_detail(m.req_seq(), make_detail("acme/source", false, None), cx);
                m.similar_items = (0..4)
                    .map(|i| {
                        let mut core = make_detail(&format!("acme/similar-{i}"), false, None).core;
                        core.name = format!("An unusually long application title 示例应用 {i}");
                        core.platforms = ["windows", "linux", "macos", "android"]
                            .map(str::to_owned)
                            .to_vec();
                        SimilarAppItem {
                            app: AppSummary { core },
                            similarity: 1.0,
                            reasons: vec![yezi_core::recommend::Reason::Owner {
                                owner: "an-unusually-long-owner-account".into(),
                            }],
                            alternatives: Vec::new(),
                        }
                    })
                    .collect();
            });
            modal = Some(m.clone());

            Root::new(m, window, cx)
        });
        (
            modal.unwrap(),
            VisualTestContext::from_window(handle.into(), cx),
        )
    }

    #[gpui::test]
    fn round_two_similar_grid_preserves_wide_columns_and_reflows_at_large_type(
        cx: &mut TestAppContext,
    ) {
        let (_, mut vcx) = round_two_similar_window(cx);
        let draw = |vcx: &mut VisualTestContext, width| {
            vcx.simulate_resize(gpui::size(px(width), px(900.)));
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        };
        draw(&mut vcx, 2560.);
        let cards = |vcx: &mut VisualTestContext| {
            [
                "detail-similar-card-0",
                "detail-similar-card-1",
                "detail-similar-card-2",
                "detail-similar-card-3",
            ]
            .into_iter()
            .map(|id| vcx.debug_bounds(id).unwrap())
            .collect::<Vec<_>>()
        };
        let wide = cards(&mut vcx);
        assert!(wide.iter().all(|c| c.top() == wide[0].top()));
        assert!(wide[3].right() - wide[0].left() <= px(760.));
        vcx.update(|window, cx| {
            theme::set_ui_scale(theme::UiScale::Scale150, Some(window), cx);
            theme::set_font_scale(theme::FontScale::Large, Some(window), cx);
        });
        draw(&mut vcx, 1120.);
        let scaled = cards(&mut vcx);
        assert_eq!(scaled[0].top(), scaled[1].top());
        assert!(scaled[2].top() >= scaled[0].bottom(), "{scaled:?}");
        draw(&mut vcx, 560.);
        let narrow = cards(&mut vcx);
        assert!(narrow[1].top() >= narrow[0].bottom() || narrow[2].top() >= narrow[0].bottom());
        assert!(narrow
            .iter()
            .all(|c| c.left() >= px(0.) && c.right() <= px(560.)));
    }

    /// 头部的按钮和链接都能用 Tab 走到；继续往下走，弹窗正文跟着滚到相似应用。
    #[gpui::test]
    fn tab_reaches_the_header_actions_and_scrolls_the_body(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        let (modal, mut vcx) = round_two_similar_window(cx);
        modal.update(&mut vcx, |m, cx| {
            m.readme = "一段正文\n\n".repeat(80).into();
            cx.notify();
        });
        vcx.simulate_resize(gpui::size(px(1120.), px(700.)));
        let press = |vcx: &mut VisualTestContext, key| {
            press_card_key(vcx, key);
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        };
        let on_owner = |vcx: &mut VisualTestContext| {
            let owner = modal.read_with(vcx, |m, _| m.owner_focus_handle.clone());
            vcx.update(|window, _| owner.is_focused(window))
        };
        vcx.run_until_parked();
        let mut before_owner = 0;
        press(&mut vcx, "tab");
        while !on_owner(&mut vcx) {
            before_owner += 1;
            assert!(before_owner < 12, "the author link is not a tab stop");
            press(&mut vcx, "tab");
        }
        // 强刷、关注、收藏、加星、移入、分享、关闭；没有登录时加星仍可按
        assert!(before_owner >= 6, "{before_owner}");
        press(&mut vcx, "shift-tab");
        press(&mut vcx, "shift-tab");
        press(&mut vcx, "enter");
        let store = modal.read_with(&vcx, |m, _| m.app_store.clone());
        assert!(store.read_with(&vcx, |s, _| matches!(
            s.navigation.modal_stack.last(),
            Some(OpenModal::ShareBadge { .. })
        )));

        let last_card_visible = |vcx: &mut VisualTestContext| {
            let card = vcx.debug_bounds("detail-similar-card-3").unwrap();
            let body = modal.read_with(vcx, |m, _| m.scroll_handle.bounds());
            card.top() >= body.top() && card.bottom() <= body.bottom()
        };
        assert!(!last_card_visible(&mut vcx));
        let mut steps = 0;
        while !last_card_visible(&mut vcx) {
            steps += 1;
            assert!(steps < 40, "the modal body never scrolled to the last card");
            press(&mut vcx, "tab");
        }
    }

    #[gpui::test]
    fn round_two_similar_card_can_activate_with_keyboard(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        let (modal, mut vcx) = round_two_similar_window(cx);
        vcx.simulate_resize(gpui::size(px(1120.), px(900.)));
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let point = vcx.debug_bounds("detail-similar-card-1").unwrap().center();
        vcx.simulate_mouse_down(point, gpui::MouseButton::Left, gpui::Modifiers::none());
        press_card_key(&mut vcx, "space");
        modal.read_with(&vcx, |m, _| assert_eq!(m.app_id, "acme/similar-1"));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn detail_routes_pinned_discussion_isolate_wheel(cx: &mut TestAppContext) {
        use crate::modals::ModalViewInstance;
        use crate::shell::MainShellView;
        use crate::stores::ViewType;
        use crate::views::{
            launchpad::{tests::make_entry, LaunchpadView},
            ViewRoute, ViewRouter,
        };
        use gpui::{size, Modifiers, MouseButton, NavigationDirection, ScrollDelta, ScrollEvent};
        use yezi_core::launchpad::LaunchpadFeedResponse;

        let id = "superMC5657/jbgit";
        let ((store, shell), window) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);

                let plaza = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
                plaza.update(cx, |view, cx| {
                    view.set_test_feed(
                        LaunchpadFeedResponse {
                            spotlight: vec![make_entry(id, true, &["windows"])],
                            items: (0..24)
                                .map(|i| make_entry(&format!("other/tool{i}"), false, &["windows"]))
                                .collect(),
                            discussions_repo: "yezi/discussions".into(),
                            submit_issue_url: String::new(),
                            submit_web_url: String::new(),
                            generated_at: None,
                            cached_at: None,
                            is_stale: false,
                        },
                        cx,
                    )
                });
                let router = ViewRouter::new().with_route(ViewRoute::Launchpad, move |_, _, _| {
                    plaza.clone().into_any_element()
                });
                let root =
                    cx.new(|cx| MainShellView::with_router(store.clone(), router, window, cx));

                ((store, root.clone()), Root::new(root, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.simulate_resize(size(px(1280.), px(820.)));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|w, cx| w.draw(cx).clear(cx));
        };
        let host = shell.read_with(&vcx, |s, _| s.modal_host().clone());
        let page = shell.read_with(&vcx, |s, _| s.view_shell().clone());
        let click = |vcx: &mut VisualTestContext, selector: &'static str| {
            let p = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"))
                .center();
            vcx.simulate_click(p, Modifiers::none());
            draw(vcx);
        };
        let detail = |vcx: &VisualTestContext| {
            host.read_with(vcx, |h, _| match &h.stack().top().unwrap().view {
                ModalViewInstance::AppDetail(e) => e.clone(),
                _ => panic!("expected an app detail"),
            })
        };
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Launchpad, cx));
        draw(&mut vcx);
        draw(&mut vcx);
        click(&mut vcx, "lp-card-spotlight-supermc5657/jbgit");
        let discussion = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::LaunchpadDiscussion(e) => e.clone(),
            _ => panic!("expected the pinned discussion"),
        });
        discussion.update(&mut vcx, |m, cx| {
            let mut d = crate::modals::launchpad_discussion::tests::sample_discussion(true);
            d.body = "Long post paragraph.\n\n".repeat(80);
            m.apply_detail(d, cx);
        });
        draw(&mut vcx);
        let scroll = |vcx: &mut VisualTestContext, position| {
            vcx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-70.))),
                ..Default::default()
            });
            draw(vcx);
        };
        let painted_layers = |vcx: &mut VisualTestContext| {
            vcx.update(|w, cx| {
                let overlay = theme::YeziTheme::global(cx).palette.overlay_bg;
                w.painted_quads()
                    .into_iter()
                    .filter(|q| {
                        q.background == gpui::Background::from(overlay)
                            || q.background == gpui::Background::from(overlay.alpha(0.32))
                    })
                    .count()
            })
        };
        for (vw, scale, target_width) in [
            (1280., theme::UiScale::Scale125, 1000.),
            (1120., theme::UiScale::Scale150, 1060.),
            (1280., theme::UiScale::Scale100, 800.),
        ] {
            vcx.update(|window, cx| theme::set_ui_scale(scale, Some(window), cx));
            vcx.simulate_resize(size(px(vw), px(820.)));
            draw(&mut vcx);
            let width = vcx.debug_bounds("lp-disc-post").unwrap().size.width;
            assert!(
                (f32::from(width) - target_width + 2.).abs() <= 3.,
                "{vw}: {width:?}"
            );
        }
        let post_y = |v: &mut VisualTestContext| v.debug_bounds("lp-disc-post").unwrap().top();
        let initial = post_y(&mut vcx);
        scroll(&mut vcx, point(px(610.), px(412.)));
        let saved = post_y(&mut vcx);
        assert!(saved < initial, "discussion itself must be scrollable");
        let page_y = page.read_with(&vcx, |p, _| {
            assert!(p.scroll_handle().max_offset().y > px(0.));
            p.current_scroll_y()
        });
        let open = vcx.debug_bounds("lp-disc-open-detail").unwrap().center();
        vcx.simulate_mouse_down(open, MouseButton::Left, Modifiers::none());
        let discussion_trigger = vcx.update(|w, cx| w.focused(cx).unwrap());
        vcx.simulate_mouse_up(open, MouseButton::Left, Modifiers::none());
        draw(&mut vcx);
        assert_eq!(painted_layers(&mut vcx), 1, "detail replaces discussion");
        let modal = detail(&vcx);
        modal.update(&mut vcx, |m, cx| {
            assert_eq!(m.current_app_id(), id);
            let mut app = make_detail(id, false, None);
            app.readme_markdown = "An application detail paragraph.\n\n".repeat(100);
            m.apply_loaded_detail(m.req_seq(), app, cx);
        });
        draw(&mut vcx);
        let body = modal.read_with(&vcx, |m, _| m.scroll_handle().clone());
        scroll(&mut vcx, body.bounds().center());
        assert!(body.offset().y < px(0.), "detail must consume wheel");
        body.scroll_to_bottom();
        modal.update(&mut vcx, |_, cx| cx.notify());
        draw(&mut vcx);
        scroll(&mut vcx, body.bounds().center());
        scroll(&mut vcx, point(px(55.), px(500.)));
        assert_eq!(painted_layers(&mut vcx), 1);
        assert_eq!(page.read_with(&vcx, |p, _| p.current_scroll_y()), page_y);
        let before = body.offset().y;
        let owner = vcx.debug_bounds("detail-owner-link").unwrap().center();
        vcx.simulate_mouse_down(owner, MouseButton::Left, Modifiers::none());
        let trigger = vcx.update(|w, cx| w.focused(cx).unwrap());
        vcx.simulate_mouse_up(owner, MouseButton::Left, Modifiers::none());
        draw(&mut vcx);
        assert_eq!(host.read_with(&vcx, |h, _| h.stack().len()), 3);
        assert_eq!(painted_layers(&mut vcx), 2, "only detail and author");
        vcx.simulate_mouse_down(
            point(px(530.), px(321.)),
            MouseButton::Navigate(NavigationDirection::Back),
            Modifiers::none(),
        );
        draw(&mut vcx);
        assert_eq!(detail(&vcx), modal);
        assert_eq!(body.offset().y, before);
        vcx.update(|w, _| assert!(trigger.is_focused(w), "Back must restore the owner link"));
        click(&mut vcx, "detail-owner-link");
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        assert_eq!(detail(&vcx), modal);
        assert_eq!(body.offset().y, before);
        vcx.update(|w, _| assert!(trigger.is_focused(w), "Esc must restore the owner link"));
        click(&mut vcx, "detail-action-close");
        assert_eq!(painted_layers(&mut vcx), 1);
        assert_eq!(
            post_y(&mut vcx),
            saved,
            "wheel must not leak into discussion"
        );
        vcx.update(|w, _| assert!(discussion_trigger.is_focused(w)));
        host.read_with(&vcx, |h, _| {
            assert!(matches!(
                &h.stack().top().unwrap().view,
                ModalViewInstance::LaunchpadDiscussion(m) if m == &discussion
            ));
        });
        click(&mut vcx, "lp-disc-open-detail");
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        assert_eq!(post_y(&mut vcx), saved);
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        assert!(!host.read_with(&vcx, |h, _| h.is_open()));
    }

    fn draw_detail(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn portable_detail(cx: &mut TestAppContext) -> (VisualTestContext, Entity<AppDetailModal>) {
        let (vcx, modal, _) = portable_detail_with_host(cx);
        (vcx, modal)
    }

    fn portable_detail_with_host(
        cx: &mut TestAppContext,
    ) -> (
        VisualTestContext,
        Entity<AppDetailModal>,
        Entity<crate::modals::modal_host::ModalHost>,
    ) {
        use crate::modals::modal_host::{ModalHost, ModalViewInstance};
        use crate::stores::OpenModal;
        use gpui::size;
        use yezi_core::models::ReleaseAsset;

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            AppStore::capture_install_attempts(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut host_entity = None;
        let st = store.clone();
        let handle = cx.open_window(size(px(1000.0), px(700.0)), |window, cx| {
            let host = cx.new(|cx| ModalHost::new(st, window, cx));
            host_entity = Some(host.clone());

            Root::new(host, window, cx)
        });
        let host = host_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/scrollable".into(),
                    force_refresh: false,
                },
                cx,
            );
        });
        vcx.update(|window, cx| host.update(cx, |h, cx| h.sync_stack(window, cx)));

        let modal = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::AppDetail(e) => e.clone(),
            _ => panic!("expected AppDetail modal"),
        });

        let mut detail = make_detail("acme/scrollable", false, None);
        detail.readme_markdown = (0..80)
            .map(|i| format!("Paragraph {i}: long README body line to force vertical overflow."))
            .collect::<Vec<_>>()
            .join("\n\n");
        detail.releases = (0..8)
            .map(|i| ReleaseAsset {
                upstream_id: None,
                name: format!("scrollable-v1.0.0-asset-{i}.zip"),
                download_url: format!("https://example.com/asset-{i}.zip"),
                size_bytes: 1024 * 1024 * (i as u64 + 1),
                sha256: None,
                os: crate::utils::app_helper::host_os().to_string(),
                arch: "x86_64".to_string(),
                kind: "portable_zip".to_string(),
                recommended: i == 0,
                actions: None,
            })
            .collect();

        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(seq, detail, cx));
        });
        draw_detail(&mut vcx);
        (vcx, modal, host)
    }

    #[cfg(debug_assertions)]
    fn finish_previews(
        vcx: &mut VisualTestContext,
        host: &Entity<crate::modals::modal_host::ModalHost>,
    ) {
        use crate::modals::modal_host::ModalViewInstance;
        let dialog = host.read_with(vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::InstallLocation(dialog) => dialog.clone(),
            _ => panic!("expected install location"),
        });
        dialog.update(vcx, |dialog, cx| dialog.finish_test_previews(cx));
        draw_detail(vcx);
    }

    #[cfg(debug_assertions)]
    fn click_detail(vcx: &mut VisualTestContext, selector: &'static str) {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
        draw_detail(vcx);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn split_retry_and_empty_release_do_not_reactivate_old_assets(cx: &mut TestAppContext) {
        let (mut vcx, modal) = portable_detail(cx);
        let id = "acme/scrollable";
        let detail = |status: &str| {
            let mut row = make_detail(id, false, None);
            row.core.latest_version = if status == "no_match" {
                "latest".into()
            } else {
                String::new()
            };
            row.release = Some(
                serde_json::from_value(serde_json::json!({
                    "repo": "other/builds", "status": status,
                    "page": "https://github.com/other/builds/releases/tag/latest"
                }))
                .unwrap(),
            );
            row
        };
        let first = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(first, detail("unavailable"), cx));
            assert!(m.install_choice(cx).is_none());
        });
        draw_detail(&mut vcx);
        click_detail(&mut vcx, "detail-retry-release");
        let retry = modal.read_with(&vcx, |m, _| m.req_seq());
        assert!(retry > first);
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(retry, detail("empty"), cx));
            assert!(!m.apply_loaded_detail(first, detail("no_match"), cx));
            assert!(m.snapshot(cx).latest_version.is_empty());
            assert!(m.install_choice(cx).is_none());
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-retry-release").is_none());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(retry, detail("no_match"), cx));
            assert_eq!(m.snapshot(cx).latest_version, "latest");
            assert!(m.install_choice(cx).is_none());
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-header-version").is_some());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn projected_assets_keep_service_order_without_sorting_real_modal_draws(
        cx: &mut TestAppContext,
    ) {
        use crate::utils::app_helper::DETAIL_SORT_CALLS;
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let (mut vcx, modal) = portable_detail(cx);
        modal.update(&mut vcx, |m, cx| {
            let mut detail = m.detail().unwrap().clone();
            detail.releases.reverse();
            for asset in &mut detail.releases {
                asset.actions = Some(ReleaseActions {
                    observed_package_choice: None,
                    default_selected: None,
                    install: A::Available,
                    update: A::Available,
                    download: A::Available,
                    uninstall: A::Available,
                });
            }
            assert!(m.apply_loaded_detail(m.req_seq(), detail, cx));
        });
        DETAIL_SORT_CALLS.with(|calls| calls.set(0));
        for _ in 0..6 {
            modal.update(&mut vcx, |_, cx| cx.notify());
            draw_detail(&mut vcx);
        }
        let sorts = DETAIL_SORT_CALLS.with(|calls| calls.get());
        eprintln!("YEZI27_GPUI_MODAL_SORTS draws=6 sorts={sorts}");
        assert_eq!(
            sorts, 0,
            "a native projection should not be re-sorted in the modal"
        );
        let manual = modal.read_with(&vcx, |m, _| {
            let releases = &m.detail.as_ref().unwrap().releases;
            let shown = &m.asset_projection.as_ref().unwrap().1;
            assert_eq!(shown.all_sorted, *releases);
            assert_ne!(shown.primary.as_ref().unwrap().name, releases[0].name);
            releases[0].name.clone()
        });
        modal.update(&mut vcx, |m, cx| m.select_asset(manual.clone(), cx));
        draw_detail(&mut vcx);
        modal.read_with(&vcx, |m, _| {
            let shown = &m.asset_projection.as_ref().unwrap().1;
            assert_eq!(shown.all_sorted, m.detail().unwrap().releases);
            assert_eq!(shown.primary.as_ref().unwrap().name, manual);
        });
        assert_eq!(DETAIL_SORT_CALLS.with(|calls| calls.get()), 0);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn portable_install_has_one_button_and_preserves_directory_choices(cx: &mut TestAppContext) {
        let (mut vcx, modal, host) = portable_detail_with_host(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        let row = vcx.debug_bounds("detail-install-actions").unwrap();
        let assets = vcx.debug_bounds("detail-toggle-all-assets").unwrap();
        let install = vcx.debug_bounds("detail-primary-action-btn").unwrap();
        modal.read_with(&vcx, |m, _| {
            let detail = m.detail.as_ref().unwrap();
            let shown = crate::modals::app_detail::asset_list::prepare_sorted_assets(
                &detail.releases,
                Some("scrollable"),
                m.selected_asset_name.as_deref(),
            );
            assert_eq!(shown.primary.unwrap().name, "scrollable-v1.0.0-asset-0.zip");
        });
        // The full row must fit exactly the two controls and their 6 px gap.
        assert!((row.size.width - assets.size.width - install.size.width - px(6.)).abs() <= px(1.));
        click_detail(&mut vcx, "detail-primary-action-btn");
        assert!(!vcx.did_prompt_for_paths());
        click_detail(&mut vcx, "install-location-submit");
        assert!(vcx.debug_bounds("install-location-submit").is_some());
        finish_previews(&mut vcx, &host);

        // 默认就是便携版；打开目录选择又取消，不影响安装，也不带目录
        click_detail(&mut vcx, "install-location-portable-change");
        assert!(vcx.did_prompt_for_paths());
        click_detail(&mut vcx, "install-location-submit");
        store.read_with(&vcx, |s, _| {
            assert!(s.downloads.get("acme/scrollable").is_none())
        });
        vcx.simulate_path_prompt_response(|_| None);
        draw_detail(&mut vcx);
        click_detail(&mut vcx, "install-location-submit");
        assert!(vcx.debug_bounds("install-location-submit").is_none());
        store.read_with(&vcx, |s, _| {
            let task = s.downloads.get("acme/scrollable").unwrap();
            // The managed default still displays the recommendation but does
            // not pin it across the live release fetch.
            assert_eq!(task.requested_asset, None);
            assert!(task.custom_install_dir.is_none());
            assert_eq!(task.placement, InstallPlacement::Portable);
            assert_eq!(task.expected_install_dir.as_deref(), Some("Portable"));
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn default_location_installs_the_package_the_user_picked(cx: &mut TestAppContext) {
        let (mut vcx, modal, host) = portable_detail_with_host(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        let picked = modal.read_with(&vcx, |m, _| {
            m.detail().unwrap().releases.last().unwrap().name.clone()
        });
        modal.update(&mut vcx, |m, cx| m.select_asset(picked.clone(), cx));
        draw_detail(&mut vcx);
        click_detail(&mut vcx, "detail-primary-action-btn");
        finish_previews(&mut vcx, &host);
        click_detail(&mut vcx, "install-location-submit");
        store.read_with(&vcx, |s, _| {
            let task = s.downloads.get("acme/scrollable").unwrap();
            assert_eq!(task.requested_asset.as_deref(), Some(picked.as_str()));
            assert!(task.custom_install_dir.is_none());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn each_install_choice_submits_its_own_folder(cx: &mut TestAppContext) {
        for (change, placement) in [
            (
                "install-location-portable-change",
                InstallPlacement::Portable,
            ),
            ("install-location-shared-change", InstallPlacement::Shared),
        ] {
            let (mut vcx, modal, host) = portable_detail_with_host(cx);
            let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
            let folder = tempfile::tempdir().unwrap();
            click_detail(&mut vcx, "detail-primary-action-btn");
            finish_previews(&mut vcx, &host);
            // 点哪一项的「更改」就选中哪一项
            click_detail(&mut vcx, change);
            vcx.simulate_path_prompt_response(|_| Some(vec![folder.path().to_owned()]));
            draw_detail(&mut vcx);
            click_detail(&mut vcx, "install-location-submit");
            assert!(vcx.debug_bounds("install-location-submit").is_some());
            finish_previews(&mut vcx, &host);
            click_detail(&mut vcx, "install-location-submit");
            store.read_with(&vcx, |s, _| {
                let task = s.downloads.get("acme/scrollable").unwrap();
                assert_eq!(
                    task.requested_asset.as_deref(),
                    Some("scrollable-v1.0.0-asset-0.zip")
                );
                assert_eq!(task.placement, placement);
                assert_eq!(task.custom_install_dir.as_deref(), Some(folder.path()));
                assert_eq!(task.expected_install_dir.as_deref(), folder.path().to_str());
                assert!(matches!(
                    s.navigation.top_modal(),
                    Some(OpenModal::AppDetail { .. })
                ));
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn arrow_keys_move_between_install_choices(cx: &mut TestAppContext) {
        let (mut vcx, modal, host) = portable_detail_with_host(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        click_detail(&mut vcx, "detail-primary-action-btn");
        finish_previews(&mut vcx, &host);
        click_detail(&mut vcx, "install-location-shared");
        vcx.simulate_keystrokes("up");
        draw_detail(&mut vcx);
        vcx.simulate_keystrokes("down");
        draw_detail(&mut vcx);
        click_detail(&mut vcx, "install-location-submit");
        store.read_with(&vcx, |s, _| {
            let task = s.downloads.get("acme/scrollable").unwrap();
            assert_eq!(task.placement, InstallPlacement::Shared);
            assert_eq!(task.expected_install_dir.as_deref(), Some("Shared"));
            // 没改目录时由核心取设置里的共享目录
            assert!(task.custom_install_dir.is_none());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn a_refresh_that_changes_the_package_closes_the_location_dialog(cx: &mut TestAppContext) {
        let (mut vcx, modal) = portable_detail(cx);
        let reload = |vcx: &mut VisualTestContext, change: fn(&mut AppDetail)| {
            modal.update(vcx, |m, cx| {
                let mut detail = m.detail().unwrap().clone();
                change(&mut detail);
                let seq = m.req_seq();
                assert!(m.apply_loaded_detail(seq, detail, cx));
            });
            draw_detail(vcx);
        };
        let changes: [fn(&mut AppDetail); 2] = [
            |detail| detail.core.latest_version = "9.9.9".into(),
            |detail| {
                for asset in &mut detail.releases {
                    asset.download_url.push_str("?replaced");
                }
            },
        ];
        for change in changes {
            click_detail(&mut vcx, "detail-primary-action-btn");
            // 内容没变的刷新不打断用户
            reload(&mut vcx, |detail| detail.core.stars += 1);
            assert!(vcx.debug_bounds("install-location-submit").is_some());
            reload(&mut vcx, change);
            assert!(vcx.debug_bounds("install-location-submit").is_none());
            modal.read_with(&vcx, |m, cx| {
                assert!(matches!(
                    m.app_store().read(cx).navigation.top_modal(),
                    Some(OpenModal::AppDetail { .. })
                ))
            });
        }
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn a_folder_returned_after_dismissal_does_not_reach_the_next_dialog(cx: &mut TestAppContext) {
        let (mut vcx, modal, host) = portable_detail_with_host(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        let bin = tempfile::tempdir().unwrap();
        click_detail(&mut vcx, "detail-primary-action-btn");
        finish_previews(&mut vcx, &host);
        click_detail(&mut vcx, "install-location-shared-change");
        assert!(vcx.did_prompt_for_paths());
        vcx.simulate_keystrokes("escape");
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("install-location-submit").is_none());
        click_detail(&mut vcx, "detail-primary-action-btn");
        finish_previews(&mut vcx, &host);
        click_detail(&mut vcx, "install-location-shared");
        vcx.simulate_path_prompt_response(|_| Some(vec![bin.path().to_owned()]));
        draw_detail(&mut vcx);
        click_detail(&mut vcx, "install-location-submit");
        store.read_with(&vcx, |s, _| {
            let task = s.downloads.get("acme/scrollable").unwrap();
            assert!(task.custom_install_dir.is_none());
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn observed_package_update_reuses_launch_slot_and_requires_current_asset_click(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let (mut vcx, modal) = portable_detail(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        let id = "acme/scrollable";
        store.update(&mut vcx, |s, cx| {
            s.library
                .set_installed_apps(vec![yezi_core::models::InstalledApp {
                    app_id: id.into(),
                    app_name: "Tool".into(),
                    version: "2.0.0.0".into(),
                    version_source: yezi_core::models::VersionSource::Probed,
                    installed_at: 100,
                    install_method: "appx_observed".into(),
                    install_scope: None,
                    install_path: r"C:\WindowsApps\Tool.exe".into(),
                    asset_name: String::new(),
                    asset_sha256: String::new(),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                }]);
            cx.notify();
        });
        let choose = |m: &mut AppDetailModal, cx: &mut Context<AppDetailModal>, n| {
            let mut d = m.detail().unwrap().clone();
            d.releases.truncate(1);
            d.releases[0].name = "tool-x64.msixbundle".into();
            d.releases[0].actions = Some(ReleaseActions {
                observed_package_choice: Some([n; 32]),
                default_selected: None,
                install: A::RequiresInspection,
                update: A::RequiresInspection,
                download: A::Available,
                uninstall: A::RequiresWindowsAppInstaller,
            });
            assert!(m.apply_loaded_detail(m.req_seq(), d, cx));
        };
        modal.update(&mut vcx, |m, cx| choose(m, cx, 1));
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-play-glyph").is_some());
        click_detail(&mut vcx, "detail-toggle-all-assets");
        click_detail(&mut vcx, "detail-asset-action-0");
        assert!(vcx.debug_bounds("detail-play-glyph").is_none());
        modal.update(&mut vcx, |m, cx| choose(m, cx, 2));
        draw_detail(&mut vcx);
        assert!(
            vcx.debug_bounds("detail-play-glyph").is_some(),
            "same name but stale receipt cannot update"
        );
        click_detail(&mut vcx, "detail-asset-action-0");
        assert!(vcx.debug_bounds("detail-play-glyph").is_none());
        click_detail(&mut vcx, "detail-launch-btn");
        store.read_with(&vcx, |s, cx| {
            assert_eq!(
                AppStore::captured_observed_selection(cx),
                Some((
                    "tool-x64.msixbundle".into(),
                    format!("appx-choice:{}", "02".repeat(32))
                ))
            );
            assert_eq!(
                s.downloads.get(id).unwrap().mode,
                crate::stores::DownloadTaskMode::Update
            );
        });
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn installed_ordinary_app_explicit_asset_selection_switches_primary_action_to_update(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let (mut vcx, modal) = portable_detail(cx);
        let store = modal.read_with(&vcx, |m, _| m.app_store().clone());
        let id = "acme/scrollable";
        store.update(&mut vcx, |s, cx| {
            s.library
                .set_installed_apps(vec![yezi_core::models::InstalledApp {
                    app_id: id.into(),
                    app_name: "Tool".into(),
                    version: "1.0.0".into(),
                    version_source: yezi_core::models::VersionSource::Auto,
                    installed_at: 1,
                    install_method: "msi".into(),
                    install_scope: Some(yezi_core::models::InstallScope::SystemInstaller),
                    install_path: r"C:\Program Files\Tool\tool.exe".into(),
                    asset_name: "tool-1.0.msi".into(),
                    asset_sha256: "abc".into(),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                }]);
            cx.notify();
        });
        modal.update(&mut vcx, |m, cx| {
            let mut d = m.detail().unwrap().clone();
            let mut msi = d.releases[0].clone();
            msi.name = "tool-2.0.msi".into();
            msi.kind = "msi".into();
            msi.os = crate::utils::app_helper::host_os().into();
            msi.actions = Some(ReleaseActions {
                observed_package_choice: None,
                default_selected: Some(true),
                install: A::Available,
                update: A::RequiresInspection,
                download: A::Available,
                uninstall: A::RequiresInspection,
            });
            let mut setup = msi.clone();
            setup.name = "tool-2.0-setup.exe".into();
            setup.kind = "setup_exe".into();
            setup.actions.as_mut().unwrap().default_selected = Some(false);
            d.releases = vec![msi, setup];
            assert!(m.apply_loaded_detail(m.req_seq(), d, cx));
        });
        draw_detail(&mut vcx);
        // Default state with no explicit click shows Launch (play glyph).
        assert!(vcx.debug_bounds("detail-play-glyph").is_some());
        // Open drawer and pick the second format (Setup EXE).
        click_detail(&mut vcx, "detail-toggle-all-assets");
        click_detail(&mut vcx, "detail-asset-action-1");
        assert!(
            vcx.debug_bounds("detail-play-glyph").is_none(),
            "selecting an ordinary compatible asset should switch primary button to update"
        );
        assert!(vcx.debug_bounds("detail-uninstall-btn").is_some());

        // A program that updates itself can only be started from here.
        store.update(&mut vcx, |s, cx| {
            let mut app = s.library.installed_apps[0].clone();
            app.install_scope = Some(yezi_core::models::InstallScope::SelfManaged);
            s.library.set_installed_apps(vec![app]);
            cx.notify();
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-play-glyph").is_some());
        assert!(vcx.debug_bounds("detail-uninstall-btn").is_none());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn asset_drawer_projects_local_block_only_on_affected_rows(cx: &mut TestAppContext) {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let (mut vcx, modal) = portable_detail(cx);
        modal.update(&mut vcx, |m, cx| {
            let mut d = m.detail().unwrap().clone();
            d.releases.truncate(1);
            d.releases[0].actions = Some(ReleaseActions {
                observed_package_choice: None,
                default_selected: None,
                install: A::MissingPackageTool,
                update: A::MissingPackageTool,
                download: A::Available,
                uninstall: A::MissingRemovalHelper,
            });
            assert!(m.apply_loaded_detail(m.req_seq(), d, cx));
            m.toggle_show_all_assets(cx);
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-asset-host-reason").is_some());
        modal.update(&mut vcx, |m, cx| {
            let mut d = m.detail().unwrap().clone();
            d.releases[0].actions = None;
            assert!(m.apply_loaded_detail(m.req_seq(), d, cx));
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-asset-host-reason").is_none());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn asset_capability_refresh_and_switch_keep_only_the_current_host_decision(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let (mut vcx, modal) = portable_detail(cx);
        let actions = |install| ReleaseActions {
            observed_package_choice: None,
            default_selected: None,
            install,
            update: install,
            download: A::Available,
            uninstall: A::RequiresInspection,
        };
        let (old, mut ready) = modal.update(&mut vcx, |m, cx| {
            let mut detail = m.detail().unwrap().clone();
            detail.releases.truncate(1);
            detail.releases[0].actions = Some(actions(A::MissingPackageTool));
            let old = m.req_seq();
            assert!(m.apply_loaded_detail(old, detail.clone(), cx));
            m.toggle_show_all_assets(cx);
            (old, detail)
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-asset-host-reason").is_some());
        ready.releases[0].actions = Some(actions(A::Available));
        modal.update(&mut vcx, |m, cx| {
            let blocked = m.detail().unwrap().clone();
            m.force_refresh(cx);
            assert_ne!(m.req_seq(), old);
            assert!(m.apply_loaded_detail(m.req_seq(), ready.clone(), cx));
            assert!(!m.apply_loaded_detail(old, blocked.clone(), cx));

            let last_app = m.req_seq();
            m.reset_for_app("acme/next-host-decision".into(), false, cx);
            ready.core.id = "acme/next-host-decision".into();
            assert!(m.apply_loaded_detail(m.req_seq(), ready, cx));
            assert!(!m.apply_loaded_detail(last_app, blocked, cx));
            assert_eq!(m.detail().unwrap().core.id, "acme/next-host-decision");
            m.toggle_show_all_assets(cx);
        });
        draw_detail(&mut vcx);
        assert!(vcx.debug_bounds("detail-primary-action-btn").is_some());
        assert!(vcx.debug_bounds("detail-asset-host-reason").is_none());
    }

    #[gpui::test]
    fn detail_modal_body_and_asset_drawer_scroll_with_wheel(cx: &mut TestAppContext) {
        use gpui::{ScrollDelta, ScrollEvent};
        let (mut vcx, modal) = portable_detail(cx);
        modal.update(&mut vcx, |m, cx| m.toggle_show_all_assets(cx));
        draw_detail(&mut vcx);

        let (body_bounds, body_max_y, asset_bounds, asset_max_y) = modal.read_with(&vcx, |m, _| {
            (
                m.scroll_handle().bounds(),
                m.scroll_handle().max_offset().y,
                m.asset_scroll_handle().bounds(),
                m.asset_scroll_handle().max_offset().y,
            )
        });
        assert!(
            body_max_y > px(0.0),
            "detail modal body must have positive vertical overflow, got {body_max_y:?}"
        );
        assert!(
            asset_max_y > px(0.0),
            "asset drawer must have positive vertical overflow, got {asset_max_y:?}"
        );

        // 1. 滚轮滚动资产抽屉区域
        vcx.simulate_event(ScrollEvent {
            position: asset_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
            ..Default::default()
        });
        draw_detail(&mut vcx);
        let asset_offset_y = modal.read_with(&vcx, |m, _| m.asset_scroll_handle().offset().y);
        assert!(
            asset_offset_y < px(0.0),
            "asset drawer should scroll down on wheel event, got {asset_offset_y:?}"
        );

        // 2. 滚轮滚动主内容区（README 区域，位于资产抽屉下方）
        let readme_pos = point(
            body_bounds.center().x,
            (asset_bounds.bottom() + px(40.0)).min(body_bounds.bottom() - px(10.0)),
        );
        vcx.simulate_event(ScrollEvent {
            position: readme_pos,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            ..Default::default()
        });
        draw_detail(&mut vcx);
        let body_offset_y = modal.read_with(&vcx, |m, _| m.scroll_handle().offset().y);
        assert!(
            body_offset_y < px(0.0),
            "detail modal body should scroll down on wheel event, got {body_offset_y:?}"
        );

        // 3. 原地切换应用时重置两个滚动句柄偏移
        modal.update(&mut vcx, |m, cx| {
            m.reset_for_app("acme/next".into(), false, cx);
        });
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.scroll_handle().offset().y, px(0.0));
            assert_eq!(m.asset_scroll_handle().offset().y, px(0.0));
        });
    }

    #[gpui::test]
    fn detail_modal_rendered_bounds_match_expected_viewport_proportions(cx: &mut TestAppContext) {
        use crate::modals::modal_host::{ModalHost, ModalViewInstance};
        use crate::stores::OpenModal;
        use gpui::size;

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut host_entity = None;
        let st = store.clone();
        let handle = cx.open_window(size(px(1280.0), px(860.0)), |window, cx| {
            let host = cx.new(|cx| ModalHost::new(st, window, cx));
            host_entity = Some(host.clone());

            Root::new(host, window, cx)
        });
        let host = host_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                _ = window.draw(cx);
            });
        };

        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/proportioned".into(),
                    force_refresh: false,
                },
                cx,
            );
        });
        vcx.update(|window, cx| host.update(cx, |h, cx| h.sync_stack(window, cx)));

        let modal = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::AppDetail(e) => e.clone(),
            _ => panic!("expected AppDetail modal"),
        });

        store.update(&mut vcx, |s, cx| {
            s.library
                .set_installed_apps(vec![yezi_core::models::InstalledApp {
                    app_id: "acme/proportioned".into(),
                    app_name: "Tool".into(),
                    version: "1.0".into(),
                    version_source: yezi_core::models::VersionSource::Auto,
                    installed_at: 100,
                    install_method: "portable".into(),
                    install_scope: None,
                    install_path: "/opt/tool".into(),
                    asset_name: "tool.zip".into(),
                    asset_sha256: String::new(),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                }]);
            cx.notify();
        });
        let mut detail = make_detail("acme/proportioned", false, None);
        detail.readme_markdown = (0..80)
            .map(|i| format!("Paragraph {i}: long README body line to fill modal max height."))
            .collect::<Vec<_>>()
            .join("\n\n");

        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(seq, detail, cx));
        });

        use theme::UiScale::*;
        for (vw, vh, scale, target_w) in [
            (1280., 860., Scale100, 800.),
            (1920., 1080., Scale100, 800.),
            (1280., 860., Scale110, 880.),
            (1280., 860., Scale125, 1000.),
            (1120., 820., Scale150, 1060.),
            (1920., 1080., Scale150, 1200.),
        ] {
            vcx.update(|window, cx| theme::set_ui_scale(scale, Some(window), cx));
            vcx.simulate_resize(size(px(vw), px(vh)));
            draw(&mut vcx);
            let target_h = (vh - 40. * scale.factor()) * 0.88;
            let body_bounds = modal.read_with(&vcx, |m, _| m.scroll_handle().bounds());
            #[cfg(debug_assertions)]
            {
                let launch = vcx
                    .debug_bounds("detail-play-glyph")
                    .expect("installed launch icon");
                assert!(vcx.debug_bounds("detail-tools-btn").is_none());
                let uninstall = vcx.debug_bounds("detail-uninstall-btn").expect("uninstall");
                assert!(body_bounds.contains(&uninstall.center()));
                assert!(uninstall.right() <= launch.left());
                let close = vcx.debug_bounds("detail-action-close").unwrap();
                assert!((f32::from(launch.size.width) - 18. * scale.factor()).abs() <= 1.);
                assert!(body_bounds.contains(&launch.center()));
                assert!(
                    (f32::from(body_bounds.right() - close.right()) - 20. * scale.factor()).abs()
                        <= 1.
                );
            }
            let actual_w = f32::from(body_bounds.size.width);
            let implied_modal_h = (f32::from(body_bounds.bottom()) - vh * 0.5) * 2.0;

            assert!(
                (actual_w - (target_w - 2.0)).abs() <= 3.0,
                "at {vw}x{vh}: expected inner width ~{}, got {actual_w}",
                target_w - 2.0
            );
            assert!(
                (implied_modal_h - target_h).abs() <= 4.0,
                "at {vw}x{vh}: expected modal height ~{target_h}, got {implied_modal_h}"
            );
        }

        // 窄小窗口下由 ModalShell 安全夹紧到可视区域内
        vcx.simulate_resize(size(px(720.0), px(520.0)));
        draw(&mut vcx);
        let narrow_bounds = modal.read_with(&vcx, |m, _| m.scroll_handle().bounds());
        assert!(
            f32::from(narrow_bounds.size.width) <= 720.0 - 40.0,
            "narrow window width must be clamped by ModalShell, got {:?}",
            narrow_bounds.size.width
        );
        assert!(
            f32::from(narrow_bounds.bottom()) <= 520.0,
            "narrow window bottom must stay inside viewport, got {:?}",
            narrow_bounds.bottom()
        );
    }

    #[cfg(debug_assertions)]
    fn init_detail_test_store(cx: &mut TestAppContext) -> Entity<AppStore> {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::modals::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        })
    }

    #[cfg(debug_assertions)]
    fn draw_window(v: &mut VisualTestContext) {
        v.run_until_parked();
        v.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        v.run_until_parked();
    }

    #[cfg(debug_assertions)]
    fn copy_selection(v: &mut VisualTestContext) -> String {
        draw_window(v);
        let key = v.update(|_, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            }
        });
        v.simulate_keystrokes(key);
        v.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        })
    }

    #[cfg(debug_assertions)]
    fn copy_drag(
        v: &mut VisualTestContext,
        start: gpui::Point<gpui::Pixels>,
        end: gpui::Point<gpui::Pixels>,
    ) -> String {
        use gpui::{Modifiers, MouseButton};
        v.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        v.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
        v.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        copy_selection(v)
    }

    #[cfg(debug_assertions)]
    fn drag_and_copy(v: &mut VisualTestContext, selector: &'static str) -> String {
        let bounds = v
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing debug bounds for {selector}"));
        let y = bounds.center().y;
        copy_drag(
            v,
            point(bounds.left() + px(1.0), y),
            point(bounds.right() - px(1.0), y),
        )
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn detail_modal_text_is_mouse_selectable_and_copyable_across_sections(cx: &mut TestAppContext) {
        use gpui::{size, Modifiers, MouseButton};

        let store = init_detail_test_store(cx);
        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/alpha".into(), false, cx));
            modal_entity = Some(m.clone());
            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1200.0), px(900.0)));

        let full_sha = "de".repeat(32);
        let mut detail = make_detail("acme/alpha", false, None);
        detail.core.name = "Alpha_Tool <Beta>".to_string();
        detail.core.description_en = Some("Copyable   description  line".to_string());
        detail.core.latest_version = "v2.5.1".to_string();
        detail.releases = vec![yezi_core::models::ReleaseAsset {
            upstream_id: None,
            name: "alpha-tool-2.5.1-windows-x64.msi".to_string(),
            download_url: "https://example.com/alpha.msi".to_string(),
            size_bytes: 12_345_678,
            sha256: Some(full_sha.clone()),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "msi".to_string(),
            recommended: true,
            actions: None,
        }];
        detail.readme_markdown = concat!(
            "Before the hero.\n\n",
            "<p align=\"center\">Centered hero tagline</p>\n\n",
            "Readme body paragraph for drag copy."
        )
        .to_string();

        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(seq, detail.clone(), cx));
        });

        draw_window(&mut vcx);
        draw_window(&mut vcx);

        // 1. 标题（含下划线与尖括号，确认按纯文本保留而非被 Markdown/HTML 误解析）
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-header-title"),
            "Alpha_Tool <Beta>"
        );
        // 2. 作者名可拖选复制，且拖选不误打开开发者资料弹窗
        assert_eq!(drag_and_copy(&mut vcx, "detail-header-owner"), "acme");
        assert!(
            store.read_with(&vcx, |s, _| s.navigation.modal_stack.is_empty()),
            "dragging over detail-header-owner must not open DeveloperProfile"
        );
        let owner = vcx.debug_bounds("detail-header-owner").unwrap();
        let title = vcx.debug_bounds("detail-header-title").unwrap();
        vcx.simulate_click(title.center(), Modifiers::none());
        vcx.simulate_click(
            owner.center(),
            Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert!(store.read_with(&vcx, |s, _| s.navigation.modal_stack.is_empty()));
        assert!(!copy_selection(&mut vcx).is_empty());

        // 3. 应用简介保留连续空格（不被 HTML 压缩器折叠）
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-header-desc"),
            "Copyable   description  line"
        );
        // 4. 主安装资产文件名
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-install-asset-name"),
            "alpha-tool-2.5.1-windows-x64.msi"
        );

        // 5. README 居中 HTML 块与正文均支持拖选复制
        let readme_bounds = vcx
            .debug_bounds("detail-readme-body")
            .expect("detail-readme-body bounds");
        let middle = readme_bounds.center().y;
        assert_eq!(
            copy_drag(
                &mut vcx,
                point(readme_bounds.left() + px(1.0), middle),
                point(readme_bounds.right() - px(1.0), middle),
            )
            .trim(),
            "Centered hero tagline"
        );
        let readme_y = readme_bounds.bottom() - px(8.0);
        let end = point(readme_bounds.right() - px(1.0), readme_y);
        let start = point(
            readme_bounds.left() + px(1.0),
            readme_bounds.top() + px(8.0),
        );
        let copied = copy_drag(&mut vcx, start, end);
        assert_eq!(
            copied
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>(),
            [
                "Before the hero.",
                "Centered hero tagline",
                "Readme body paragraph for drag copy."
            ]
        );

        // 6. 展开构建资产抽屉后，抽屉匹配头、资产文件名与完整 SHA-256 均可复制
        modal.update(&mut vcx, |m, cx| m.toggle_show_all_assets(cx));
        draw_window(&mut vcx);
        draw_window(&mut vcx);
        assert!(
            !drag_and_copy(&mut vcx, "detail-assets-host-match").is_empty(),
            "asset drawer host match header must be selectable and copyable"
        );
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-asset-name-0"),
            "alpha-tool-2.5.1-windows-x64.msi"
        );
        let sha_bounds = vcx
            .debug_bounds("detail-asset-sha-0")
            .expect("detail-asset-sha-0 bounds");
        let sha_click_pt = point(sha_bounds.right() - px(10.0), sha_bounds.center().y);
        vcx.simulate_event(gpui::MouseDownEvent {
            position: sha_click_pt,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        vcx.simulate_event(gpui::MouseUpEvent {
            position: sha_click_pt,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
        });
        assert_eq!(copy_selection(&mut vcx), full_sha);

        // 7. 原地切换应用后，划选复制内容同步更新为新应用
        let mut next_detail = make_detail("acme/beta", false, None);
        next_detail.core.name = "Beta Utility".to_string();
        modal.update(&mut vcx, |m, cx| {
            m.reset_for_app("acme/beta".into(), false, cx);
            let next_seq = m.req_seq();
            assert!(m.apply_loaded_detail(next_seq, next_detail, cx));
        });
        draw_window(&mut vcx);
        draw_window(&mut vcx);
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-header-title"),
            "Beta Utility"
        );

        modal.update(&mut vcx, |m, cx| m.force_refresh(cx));
        draw_window(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            assert!(!m.apply_loaded_detail(seq, detail, cx));
            let mut refreshed = make_detail("acme/beta", false, None);
            refreshed.core.name = "Refreshed Beta".into();
            assert!(m.apply_loaded_detail(m.req_seq(), refreshed, cx));
        });
        draw_window(&mut vcx);
        assert_eq!(
            drag_and_copy(&mut vcx, "detail-header-title"),
            "Refreshed Beta"
        );
        modal.update(&mut vcx, |m, cx| {
            m.load_error = Some("offline fixture".into());
            cx.notify();
        });
        draw_window(&mut vcx);
        assert!(drag_and_copy(&mut vcx, "detail-readme-error").contains("offline fixture"));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn modal_host_allows_detail_drag_selection_and_keeps_backdrop_dismiss(cx: &mut TestAppContext) {
        use crate::modals::{ModalHost, ModalViewInstance};
        use crate::stores::OpenModal;
        use gpui::{size, Modifiers, MouseButton};

        let store = init_detail_test_store(cx);
        let st = store.clone();
        let mut host_entity = None;
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let host = cx.new(|cx| ModalHost::new(st, window, cx));
            host_entity = Some(host.clone());
            Root::new(host, window, cx)
        });
        let host = host_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1200.0), px(900.0)));

        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/hosted".into(),
                    force_refresh: false,
                },
                cx,
            );
        });
        vcx.update(|window, cx| host.update(cx, |h, cx| h.sync_stack(window, cx)));
        let modal = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::AppDetail(e) => e.clone(),
            _ => panic!("expected AppDetail modal"),
        });
        let mut detail = make_detail("acme/hosted", false, None);
        detail.core.name = "Hosted Tool".to_string();
        let seq = modal.read_with(&vcx, |m, _| m.req_seq());
        modal.update(&mut vcx, |m, cx| {
            assert!(m.apply_loaded_detail(seq, detail, cx));
        });

        draw_window(&mut vcx);
        draw_window(&mut vcx);

        // 在弹窗内标题处按下并拖至遮罩外侧松手：不关闭弹窗，且可复制标题
        let title_bounds = vcx
            .debug_bounds("detail-header-title")
            .expect("detail-header-title bounds");
        let drag_start = point(title_bounds.left() + px(1.0), title_bounds.center().y);
        let backdrop_point = point(px(10.0), px(10.0));
        vcx.simulate_mouse_down(drag_start, MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_move(
            point(title_bounds.right() + px(10.0), title_bounds.center().y),
            Some(MouseButton::Left),
            Modifiers::none(),
        );
        vcx.simulate_mouse_up(backdrop_point, MouseButton::Left, Modifiers::none());
        draw_window(&mut vcx);
        assert!(
            host.read_with(&vcx, |h, _| h.is_open()),
            "releasing a text-selection drag over backdrop must not dismiss the modal"
        );

        assert_eq!(copy_selection(&mut vcx), "Hosted Tool");

        // 直接在遮罩上按下并松手：正常关闭弹窗
        vcx.simulate_click(backdrop_point, Modifiers::none());
        draw_window(&mut vcx);
        assert!(
            !host.read_with(&vcx, |h, _| h.is_open()),
            "direct click on backdrop must dismiss the modal"
        );
    }
}

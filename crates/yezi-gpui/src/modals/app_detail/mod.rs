//! 应用详情弹窗（`AppDetailModal`）：
//! 顶栏操作与 L1–L5 图标轮换、OS/Arch 资产排序与三态安装/便携/仅下载、多语言 README Markdown（零直连图片缓存）
//! 以及底部零网络相似开源项目原地对比跳转。

pub mod asset_list;
pub mod header;
pub mod install_actions;
pub mod readme_section;
pub mod similar_apps;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::i18n::{t_args, Locale};
use crate::modals::app_detail::asset_list::{prepare_sorted_assets, render_asset_list};
use crate::modals::app_detail::header::render_detail_header;
use crate::modals::app_detail::install_actions::render_install_actions;
use crate::modals::app_detail::readme_section::{render_readme_section, ReadmeLang};
use crate::modals::app_detail::similar_apps::render_similar_apps;
use crate::modals::ModalShell;
use crate::stores::{AppEvent, AppStore, AssetImageCache};
use crate::theme::NoticeTone;
use gpui::{
    div, point, px, App, AsyncApp, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::v_flex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconCycleResult;
use yezi_core::models::{AppCore, AppDetail, AppSummary, ReadmeVariant};
use yezi_core::services::{SimilarAppItem, SimilarAppsQuery};

/// 从 `AppDetail` 或 `AppStore` 骨架投影出的详情视图快照。
#[derive(Clone)]
pub struct DetailSnapshot {
    pub app_store: Entity<AppStore>,
    pub summary: AppSummary,
    pub id: String,
    pub name: String,
    pub owner: String,
    pub repo: String,
    pub icon: String,
    pub icon_bg: String,
    pub description: String,
    pub description_en: Option<String>,
    pub stars: u64,
    pub forks: u64,
    pub license: String,
    pub latest_version: String,
    pub is_verified: bool,
    pub category: String,
    pub category_name: String,
    pub forge: Option<String>,
    pub forge_host: Option<String>,
    pub homepage: Option<String>,
    pub platforms: Vec<String>,
    pub is_cataloged: Option<bool>,
    pub source: Option<String>,
    pub status: Option<String>,
    pub alternatives: Vec<String>,
    pub cached_at: Option<i64>,
    pub is_stale: Option<bool>,
}

impl DetailSnapshot {
    fn from_parts(
        app_store: Entity<AppStore>,
        app_id: &str,
        detail: Option<&AppDetail>,
        cx: &App,
    ) -> Self {
        let store_summary = app_store.read(cx).catalog.find_by_id(app_id).cloned();
        let (owner_fb, repo_fb) = app_id
            .split_once('/')
            .map(|(o, r)| (o.to_string(), r.to_string()))
            .unwrap_or_else(|| (String::new(), app_id.to_string()));

        let core = detail
            .map(|d| d.core.clone())
            .or_else(|| store_summary.as_ref().map(|s| s.core.clone()))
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
                alternatives: Vec::new(),
            });

        let summary = AppSummary { core: core.clone() };
        Self {
            app_store,
            summary,
            id: core.id,
            name: core.name,
            owner: core.owner,
            repo: core.repo,
            icon: core.icon,
            icon_bg: core.icon_bg,
            description: core.description,
            description_en: core.description_en,
            stars: core.stars,
            forks: core.forks,
            license: core.license,
            latest_version: core.latest_version,
            is_verified: core.is_verified,
            category: core.category,
            category_name: core.category_name,
            forge: core.forge,
            forge_host: core.forge_host,
            homepage: core.homepage,
            platforms: core.platforms,
            is_cataloged: core.is_cataloged,
            source: core.source,
            status: core.status,
            alternatives: core.alternatives,
            cached_at: detail.and_then(|d| d.cached_at),
            is_stale: detail.and_then(|d| d.is_stale),
        }
    }
}

/// 应用详情弹窗 GPUI 实体视图。
pub struct AppDetailModal {
    app_store: Entity<AppStore>,
    app_id: String,
    req_seq: u64,
    detail: Option<AppDetail>,
    is_loading: bool,
    is_refreshing: bool,
    load_error: Option<String>,
    selected_asset_name: Option<String>,
    show_all_assets: bool,
    portable_dir: Option<PathBuf>,
    icon_cycle: Option<IconCycleResult>,
    is_cycling_icon: bool,
    is_starred: bool,
    is_starring: bool,
    readme_variants: Vec<ReadmeVariant>,
    readme_lang: ReadmeLang,
    similar_items: Vec<SimilarAppItem>,
    target_alternatives: Vec<String>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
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
        let sub_store = cx.observe(&app_store, |_, _, cx| {
            cx.notify();
        });
        let sub_events = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| {
            if let AppEvent::DetailCacheInvalidate { app_id } = event {
                if canonical_lookup_id(app_id) == canonical_lookup_id(&this.app_id) {
                    this.load_detail(false, cx);
                }
            }
        });
        let mut subs = vec![sub_store, sub_events];
        if let Some(cache) = &asset_cache {
            subs.push(cx.observe(cache, |_, _, cx| cx.notify()));
        }
        if let Some(icon_store) = app_store.read(cx).icon_store() {
            subs.push(cx.observe(&icon_store, |_, _, cx| cx.notify()));
        }

        let mut modal = Self {
            app_store,
            app_id: app_id.clone(),
            req_seq: 0,
            detail: None,
            is_loading: true,
            is_refreshing: force_refresh,
            load_error: None,
            selected_asset_name: None,
            show_all_assets: false,
            portable_dir: None,
            icon_cycle: None,
            is_cycling_icon: false,
            is_starred: false,
            is_starring: false,
            readme_variants: Vec::new(),
            readme_lang: ReadmeLang::from_locale(Locale::current(cx)),
            similar_items: Vec::new(),
            target_alternatives: Vec::new(),
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            asset_cache,
            _subscriptions: subs,
        };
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

    pub fn similar_items(&self) -> &[SimilarAppItem] {
        &self.similar_items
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
        self.app_id = next_app_id;
        self.detail = None;
        self.load_error = None;
        self.selected_asset_name = None;
        self.show_all_assets = false;
        self.portable_dir = None;
        self.icon_cycle = None;
        self.is_cycling_icon = false;
        self.is_starred = false;
        self.is_starring = false;
        self.readme_variants.clear();
        self.readme_lang = ReadmeLang::from_locale(Locale::current(cx));
        self.similar_items.clear();
        self.target_alternatives.clear();
        self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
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
        if seq != self.req_seq {
            return false;
        }
        self.is_loading = false;
        self.is_refreshing = false;
        self.load_error = None;
        if let Some(vars) = detail.readme_variants.clone() {
            if !vars.is_empty() {
                self.readme_variants = vars;
            }
        }
        self.detail = Some(detail.clone());
        self.app_store.update(cx, |store, cx| {
            store.apply_detail_write_through(&detail, cx);
        });
        cx.notify();
        true
    }

    pub fn select_asset(&mut self, name: String, cx: &mut Context<Self>) {
        self.selected_asset_name = Some(name);
        cx.notify();
    }

    pub fn toggle_show_all_assets(&mut self, cx: &mut Context<Self>) {
        self.show_all_assets = !self.show_all_assets;
        cx.notify();
    }

    pub fn set_readme_lang(&mut self, lang: ReadmeLang, cx: &mut Context<Self>) {
        if self.readme_lang != lang {
            self.readme_lang = lang;
            cx.notify();
        }
    }

    pub fn force_refresh(&mut self, cx: &mut Context<Self>) {
        self.begin_load_for_current(true, cx);
    }

    pub fn open_external(url: &str, cx: &App) {
        let url_owned = url.to_string();
        if let Some(global) = YeziGlobal::try_global(cx) {
            let core = Arc::clone(&global.core);
            global.tokio.spawn(async move {
                let _ = core.system().open_url(&url_owned);
            });
        } else {
            std::thread::spawn(move || {
                let _ = yezi_core::services::system::open_external_url(&url_owned);
            });
        }
    }

    pub fn pick_portable_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    let _ = this.update(cx, |modal, cx| {
                        modal.portable_dir = Some(dir);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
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
                if let Some(icon_store) = self.app_store.read(cx).icon_store() {
                    let id_for_store = self.app_id.clone();
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_cycle_result(&id_for_store, &cycle, cx);
                    });
                }
                if let Some(path) = cycle.path.as_ref() {
                    let path_str = path.to_string_lossy().to_string();
                    let id_for_cat = self.app_id.clone();
                    self.app_store.update(cx, |s, cx| {
                        s.catalog.patch_icons(&id_for_cat, &path_str);
                        cx.notify();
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
        if self.is_starring {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let was_starred = self.is_starred;
        let seq = self.req_seq;
        self.is_starring = true;
        cx.notify();

        spawn_core(
            cx,
            async move {
                if was_starred {
                    core.oauth().unstar_app(&id_owned).await.map(|_| None)
                } else {
                    core.oauth()
                        .star_app(&id_owned)
                        .await
                        .map(|out| out.warning)
                }
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                this.is_starring = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(warn_opt) => {
                        this.is_starred = !was_starred;
                        if let Some(warn) = warn_opt {
                            this.app_store.update(cx, |s, cx| {
                                s.emit_toast(warn, NoticeTone::Warning, cx);
                            });
                        }
                    }
                    Err(err) => {
                        this.app_store.update(cx, |s, cx| {
                            s.emit_toast(
                                t_args(
                                    locale,
                                    "detail.star.failed",
                                    &[("error", err.to_string().as_str())],
                                ),
                                NoticeTone::Error,
                                cx,
                            );
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn begin_load_for_current(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.req_seq = self.req_seq.wrapping_add(1);
        self.is_loading = self.detail.is_none();
        self.is_refreshing = force_refresh;
        self.load_error = None;

        let id_for_unmask = self.app_id.clone();
        self.app_store.update(cx, |s, cx| {
            s.unmask_recent_view(&id_for_unmask, cx);
        });

        self.load_detail(force_refresh, cx);
        self.load_similar_apps(cx);
        self.load_readme_variants(cx);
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

        spawn_core(
            cx,
            async move {
                let _ = core.social().record_app_view(&id_owned);
                let detail = core
                    .detail()
                    .get_app_details(&id_owned, force_refresh)
                    .await?;
                Ok::<_, yezi_core::AppError>(detail)
            },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                match res {
                    Ok(detail) => {
                        this.apply_loaded_detail(seq, detail, cx);
                        this.load_similar_apps(cx);
                        if this.readme_variants.is_empty() {
                            this.load_readme_variants(cx);
                        }
                    }
                    Err(err) => {
                        this.is_loading = false;
                        this.is_refreshing = false;
                        this.load_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn load_readme_variants(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;

        spawn_core(
            cx,
            async move { core.detail().get_readme_variants(&id_owned).await },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                if let Ok(resp) = res {
                    if !resp.variants.is_empty() {
                        this.readme_variants = resp.variants;
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn load_similar_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let snap = DetailSnapshot::from_parts(
            self.app_store.clone(),
            &self.app_id,
            self.detail.as_ref(),
            cx,
        );
        let core = Arc::clone(&global.core);
        let seq = self.req_seq;
        let query = SimilarAppsQuery {
            app_id: snap.id.clone(),
            name: (!snap.name.is_empty()).then_some(snap.name),
            owner: (!snap.owner.is_empty()).then_some(snap.owner),
            category: (!snap.category.is_empty()).then_some(snap.category),
            description: (!snap.description.is_empty()).then_some(snap.description),
            description_en: snap.description_en,
            limit: Some(4),
        };

        spawn_core(
            cx,
            async move { core.detail().get_similar_apps(query).await },
            move |this, res, cx| {
                if this.req_seq != seq {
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
        )
        .detach();
    }

    fn load_star_and_icon_state(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = self.app_id.clone();
        let seq = self.req_seq;
        let is_logged_in = self.app_store.read(cx).library.oauth_user.is_some();

        if is_logged_in {
            let core_star = Arc::clone(&core);
            let id_star = id_owned.clone();
            spawn_core(
                cx,
                async move { core_star.oauth().fetch_starred_status(&id_star).await },
                move |this, res, cx| {
                    if this.req_seq != seq {
                        return;
                    }
                    if let Ok(starred) = res {
                        this.is_starred = starred;
                        cx.notify();
                    }
                },
            )
            .detach();
        }

        spawn_core(
            cx,
            async move { core.icons().restore_or_fetch_icon_cycle(&id_owned).await },
            move |this, res, cx| {
                if this.req_seq != seq {
                    return;
                }
                if let Ok(cycle) = res {
                    if let Some(icon_store) = this.app_store.read(cx).icon_store() {
                        let id_for_store = this.app_id.clone();
                        icon_store.update(cx, |s, cx| {
                            s.admit_icon_cycle_result(&id_for_store, &cycle, cx);
                        });
                    }
                    this.icon_cycle = Some(cycle);
                    cx.notify();
                }
            },
        )
        .detach();
    }
}

impl Render for AppDetailModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = DetailSnapshot::from_parts(
            self.app_store.clone(),
            &self.app_id,
            self.detail.as_ref(),
            cx,
        );

        let releases = self
            .detail
            .as_ref()
            .map(|d| d.releases.as_slice())
            .unwrap_or(&[]);
        let sorted_assets = prepare_sorted_assets(
            releases,
            (!snap.repo.is_empty()).then_some(snap.repo.as_str()),
            self.selected_asset_name.as_deref(),
            self.show_all_assets,
        );

        let header = render_detail_header(
            &snap,
            self.icon_cycle.as_ref(),
            self.is_cycling_icon,
            self.is_starred,
            self.is_starring,
            self.is_loading,
            self.is_refreshing,
            self.load_error.as_deref(),
            &self.target_alternatives,
            cx,
        );

        let install_bar = render_install_actions(
            &snap,
            sorted_assets.primary.as_ref(),
            self.selected_asset_name.as_deref(),
            self.portable_dir.as_ref(),
            self.is_loading,
            cx,
        );

        let asset_section = render_asset_list(&snap.id, &sorted_assets, self.show_all_assets, cx);

        let readme_md = self
            .detail
            .as_ref()
            .map(|d| d.readme_markdown.as_str())
            .unwrap_or("");
        let readme_section = render_readme_section(
            &snap,
            readme_md,
            &self.readme_variants,
            self.readme_lang,
            self.is_loading,
            self.load_error.as_deref(),
            self.asset_cache.clone(),
            cx,
        );

        let similar_section = render_similar_apps(&self.similar_items, &self.app_store, cx);

        let body = div()
            .id("detail-modal-scroll-body")
            .track_scroll(&self.scroll_handle)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p(px(20.0))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(16.0))
                    .child(install_bar)
                    .child(asset_section)
                    .child(readme_section)
                    .child(similar_section),
            );

        ModalShell::new("yezi-app-detail-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(820.0))
            .max_height(Some(px(740.0)))
            .padding(px(0.0))
            .scrollable_body(false)
            .custom_header(header)
            .body(body)
    }
}

#[allow(dead_code)]
fn _keep_hashmap_import(_: HashMap<String, String>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;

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
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| AppDetailModal::new(st, "acme/alpha".into(), false, cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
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
}

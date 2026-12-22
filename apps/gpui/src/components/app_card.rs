//! 应用卡片（紧凑行式与精选卡片双变体）、主操作按钮 [`InstallActionButton`]、
//! 虚拟化单列列表 [`AppRowList`] 与响应式精选卡片栅格 [`FeaturedCardGrid`]。

use crate::assets::YeziIcon;
use crate::components::{
    resolve_verified_badge_variant, skeleton_box, status_icon, AppIconFrame, AppIconFrameSize,
    StarTag, StatusTag, VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{get_app_description, t, t_args, Locale};
use crate::stores::{AppStore, OpenModal, PlatformId};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    canvas, div, prelude::FluentBuilder as _, px, relative, uniform_list, AnyElement, App,
    ElementId, Entity, InteractiveElement as _, IntoElement, ListSizingBehavior,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, UniformListScrollHandle, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon};
use std::path::PathBuf;
use std::rc::Rc;
use yezi_core::models::AppSummary;

/// 精选与分类四列栅格的共享内容区最小宽度断点。
pub const FOUR_COLUMN_CONTENT_WIDTH: f32 = 800.0;
/// 精选与分类两列栅格的最小内容区宽度断点（`440..799px` -> 2 列，`< 440px` -> 1 列）。
pub const TWO_COLUMN_MIN_WIDTH: f32 = 440.0;
/// 主列表与视图内容区的最大宽度（`min(100%, 1600px)`）。
pub const APP_ROW_LIST_MAX_WIDTH: f32 = 1600.0;
/// 紧凑行列表行间距（4px）。
pub const APP_ROW_GAP_PX: f32 = 2.0;
/// 应用行的行高加行距（48 + 2px），供虚拟列表预估尚未测量的行。
pub const APP_ROW_PITCH_PX: f32 = 50.0;

/// 卡片和内部控件各自参与 Tab 顺序。GPUI 只把当前焦点的 Enter/Space 转为
/// 一次 on_click；内描边不改变布局，也不会被父容器的裁剪区截掉。
pub(crate) trait CardFocus: gpui::StatefulInteractiveElement {
    fn card_focus(self, color: gpui::Hsla, label: impl Into<SharedString>) -> Self {
        self.role(gpui::Role::Button)
            .aria_label(label)
            .tab_index(0)
            .focus_visible(|s| {
                s.opacity(1.0)
                    .border_color(color)
                    .shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), color)
                        .spread_radius(px(2.))
                        .inset()])
            })
    }
}

impl CardFocus for gpui::Stateful<gpui::Div> {}

/// 应用主操作按钮状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallActionKind {
    /// 已安装但纳管列表尚未加载：中性骨架占位，不可交互。
    Unknown,
    /// 未安装且平台列表为空（加载中或已确认 Other）：降级为「查看详情」。
    Detail,
    /// 正在安装或下载中：不可交互。
    Installing,
    /// 正在卸载中：不可交互。
    Uninstalling,
    /// 已纳管（可显示「启动」或「已装」）：点击打开详情或启动。
    Managed,
    /// 可获取 / 快速安装（含已安装但未纳管）。
    Get,
}

/// 卡片与主操作按钮之间的安装状态快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InstallStatus {
    pub(crate) task_phase: Option<crate::stores::download_store::CardTaskPhase>,
    pub is_installed: bool,
    pub is_managed: Option<bool>,
    pub is_installing: bool,
    pub is_uninstalling: bool,
    pub download_progress_pct: Option<u8>,
    pub can_launch: bool,
}

impl InstallStatus {
    pub fn new(is_installed: bool, is_managed: Option<bool>, is_installing: bool) -> Self {
        Self {
            task_phase: None,
            is_installed,
            is_managed,
            is_installing,
            is_uninstalling: false,
            download_progress_pct: None,
            can_launch: false,
        }
    }

    pub fn uninstalling(mut self, is_uninstalling: bool) -> Self {
        self.is_uninstalling = is_uninstalling;
        self
    }

    pub fn progress_pct(mut self, pct: Option<u8>) -> Self {
        self.download_progress_pct = pct.map(|p| p.min(100));
        self
    }

    pub(crate) fn task_label(&self, locale: Locale) -> Option<String> {
        use crate::stores::download_store::CardTaskPhase::*;
        match (self.task_phase?, self.download_progress_pct) {
            (Busy("detail.install.downloading"), Some(p)) => Some(format!("{p}%")),
            (Busy(key) | Inspect(key), _) => Some(t(locale, key).to_string()),
        }
    }

    pub fn can_launch(mut self, can_launch: bool) -> Self {
        self.can_launch = can_launch;
        self
    }
}

/// 应用主操作的唯一判定（行卡片、货架卡片与精选顶部大卡共用）。
pub fn resolve_install_action(platforms: &[String], status: InstallStatus) -> InstallActionKind {
    use crate::stores::download_store::CardTaskPhase::*;
    if !status.is_uninstalling {
        match status.task_phase {
            Some(Busy(_)) => return InstallActionKind::Installing,
            Some(Inspect(_)) => return InstallActionKind::Detail,
            None => {}
        }
    }
    if status.is_installed && status.is_managed.is_none() {
        return InstallActionKind::Unknown;
    }
    if status.is_uninstalling {
        return InstallActionKind::Uninstalling;
    }
    if !status.is_installed && platforms.is_empty() {
        return InstallActionKind::Detail;
    }
    if status.is_installing {
        return InstallActionKind::Installing;
    }
    if status.is_managed == Some(true) {
        return InstallActionKind::Managed;
    }
    InstallActionKind::Get
}

pub(crate) fn projected_install_action(
    platforms: &[String],
    status: InstallStatus,
    available: Option<bool>,
) -> InstallActionKind {
    match resolve_install_action(platforms, status) {
        InstallActionKind::Get if available == Some(false) => InstallActionKind::Detail,
        other => other,
    }
}

pub fn is_install_action_disabled(kind: InstallActionKind) -> bool {
    matches!(
        kind,
        InstallActionKind::Unknown
            | InstallActionKind::Installing
            | InstallActionKind::Uninstalling
    )
}

type AppIdCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type MoveInCallback = Rc<dyn Fn(&AppSummary, &mut Window, &mut App)>;

/// 紧凑主操作按钮（获取 / 查看详情 / 已装 / 下载中进度百分比 / 卸载中 / 未纳管骨架占位）；点击阻止事件冒泡至卡片。
#[derive(IntoElement)]
pub struct InstallActionButton {
    id: ElementId,
    app_id: String,
    app_name: String,
    platforms: Vec<String>,
    status: InstallStatus,
    tab_stop: bool,
    on_open_detail: Option<AppIdCallback>,
    on_quick_install: Option<AppIdCallback>,
    on_launch: Option<AppIdCallback>,
}

impl InstallActionButton {
    pub fn new(
        id: impl Into<ElementId>,
        app_id: impl Into<String>,
        app_name: impl Into<String>,
        platforms: Vec<String>,
        status: InstallStatus,
    ) -> Self {
        Self {
            id: id.into(),
            app_id: app_id.into(),
            app_name: app_name.into(),
            platforms,
            status,
            tab_stop: true,
            on_open_detail: None,
            on_quick_install: None,
            on_launch: None,
        }
    }

    pub(crate) fn tab_stop(mut self, enabled: bool) -> Self {
        self.tab_stop = enabled;
        self
    }

    pub fn on_open_detail(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_detail = Some(Rc::new(handler));
        self
    }

    pub fn on_quick_install(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_quick_install = Some(Rc::new(handler));
        self
    }

    pub fn on_launch(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_launch = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for InstallActionButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let capability = super::card_capability::available(&self.app_id, cx);
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let kind = projected_install_action(&self.platforms, self.status, capability);
        let is_en = locale == Locale::EnUs;
        let btn_min_w = px((40.0 + 24.0 * theme.font_scale.factor()) * theme.ui_scale.factor());
        let btn_px = px(if is_en { 5.0 } else { 8.0 });

        if kind == InstallActionKind::Unknown {
            return div()
                .id(self.id)
                .h(theme.space(28.0))
                .min_w(btn_min_w)
                .px(btn_px)
                .rounded(theme.radii.sm)
                .border_1()
                .border_color(palette.btn_secondary_border)
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.65)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .tooltip(move |window, cx| {
                    Tooltip::new(t(locale, "app.loading").to_string()).build(window, cx)
                })
                .child(skeleton_box(px(32.0).into(), px(10.0).into(), cx))
                .into_any_element();
        }

        let (icon, label_text, tooltip_text, is_muted_managed, hide_icon) = match kind {
            InstallActionKind::Detail => {
                let lbl = self
                    .status
                    .task_label(locale)
                    .unwrap_or_else(|| t(locale, "app.view_details").to_string());
                (YeziIcon::Eye, lbl.clone(), lbl, false, false)
            }
            InstallActionKind::Installing => {
                let lbl = self
                    .status
                    .task_label(locale)
                    .unwrap_or_else(|| t(locale, "app.installing").to_string());
                let tip = self.status.task_label(locale).unwrap_or_else(|| {
                    t_args(
                        locale,
                        "app.installing_app",
                        &[("name", self.app_name.as_str())],
                    )
                });
                (YeziIcon::LoaderCircle, lbl, tip, false, false)
            }
            InstallActionKind::Uninstalling => {
                let lbl = t(locale, "installed.uninstalling").to_string();
                (YeziIcon::LoaderCircle, lbl.clone(), lbl, true, false)
            }
            InstallActionKind::Managed => {
                let lbl = t(locale, "app.installed").to_string();
                let tip = t_args(
                    locale,
                    "app.installed_details",
                    &[("name", self.app_name.as_str())],
                );
                (YeziIcon::Check, lbl, tip, true, is_en)
            }
            InstallActionKind::Get => {
                let lbl = t(locale, "app.get").to_string();
                let tip = t_args(locale, "app.get_app", &[("name", self.app_name.as_str())]);
                (YeziIcon::Download, lbl, tip, false, false)
            }
            InstallActionKind::Unknown => unreachable!(),
        };

        let disabled = is_install_action_disabled(kind);
        let app_id = self.app_id;
        let on_open_detail = self.on_open_detail;
        let on_quick_install = self.on_quick_install;
        let _on_launch = self.on_launch;
        let _can_launch = self.status.can_launch;

        let (bg, border, fg, hover_bg, hover_border, hover_fg) = if is_muted_managed {
            (
                gpui::transparent_black(),
                palette.border_subtle,
                palette.text_tertiary,
                palette.btn_secondary_hover,
                palette.btn_secondary_border,
                palette.text_secondary,
            )
        } else {
            (
                palette.btn_secondary_bg,
                palette.btn_secondary_border,
                palette.btn_secondary_text,
                palette.btn_secondary_hover,
                palette.btn_secondary_hover_border,
                palette.btn_secondary_hover_text,
            )
        };

        h_flex()
            .id(self.id)
            .when(self.tab_stop, |d| {
                d.card_focus(palette.brand_primary, tooltip_text.clone())
                    .tab_stop(!disabled)
            })
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .h(theme.space(28.0))
            .flex_shrink_0()
            .min_w(btn_min_w)
            .px(btn_px)
            .gap(px(4.0))
            .items_center()
            .justify_center()
            .rounded(theme.radii.sm)
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(theme.typography.sm)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .line_height(relative(1.0))
            .whitespace_nowrap()
            .when(disabled && kind != InstallActionKind::Installing, |this| {
                this.opacity(0.65).cursor_default()
            })
            .when(kind == InstallActionKind::Installing, |this| {
                this.cursor_default()
            })
            .when(!disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| {
                        s.bg(hover_bg)
                            .border_color(hover_border)
                            .text_color(hover_fg)
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        match kind {
                            InstallActionKind::Detail | InstallActionKind::Managed => {
                                if let Some(cb) = &on_open_detail {
                                    cb(&app_id, window, cx);
                                }
                            }
                            InstallActionKind::Get => {
                                if let Some(cb) = &on_quick_install {
                                    cb(&app_id, window, cx);
                                } else if let Some(cb) = &on_open_detail {
                                    cb(&app_id, window, cx);
                                }
                            }
                            InstallActionKind::Unknown
                            | InstallActionKind::Installing
                            | InstallActionKind::Uninstalling => {}
                        }
                    })
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .when(!hide_icon, |this| {
                this.child(status_icon(icon, theme.space(13.0), None))
            })
            .child(div().child(label_text))
            .into_any_element()
    }
}

/// 判断描述字符串是否为空或占位文案。
pub fn is_placeholder_description(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(trimmed, "..." | "-" | "暂无简介" | "暂无描述")
        || lower.contains("no description available")
        || lower == "no description"
}

/// 卡片展示简介：当前语言描述 -> `description_en` -> `description`，跳过占位文案，全无效时回退 `fallback`。
pub fn card_description(app: &AppSummary, locale: Locale, fallback: &str) -> String {
    let lang_desc = get_app_description(app, locale);
    if !is_placeholder_description(lang_desc) {
        return lang_desc.trim().to_string();
    }
    if let Some(desc_en) = app.core.description_en.as_deref() {
        if !is_placeholder_description(desc_en) {
            return desc_en.trim().to_string();
        }
    }
    if !is_placeholder_description(&app.core.description) {
        return app.core.description.trim().to_string();
    }
    fallback.to_string()
}

/// 翻译分类名（匹配 `categories.cat_{category}_name`，未命中回退 `default_name`）。
pub fn localized_category_label(category: &str, default_name: &str, locale: Locale) -> String {
    let norm = category.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return default_name.to_string();
    }
    let key = format!("categories.cat_{norm}_name");
    let translated = t(locale, &key);
    if translated == key || translated.trim().is_empty() {
        default_name.to_string()
    } else {
        translated.to_string()
    }
}

/// 卡片层收录态判定（显式 `is_cataloged` 优先，缺席按 `category != "external"` 兜底）。
pub fn is_app_cataloged(app: &AppSummary) -> bool {
    if let Some(flag) = app.core.is_cataloged {
        return flag;
    }
    let cat = app.core.category.trim().to_ascii_lowercase();
    !cat.is_empty() && cat != "external"
}

/// 移入收录入口三态判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveInState {
    Official,
    MovedIn,
    Available,
}

pub fn resolve_move_in_state(app: &AppSummary, is_custom_existing: bool) -> MoveInState {
    let variant = resolve_verified_badge_variant(
        app.core.is_verified,
        app.core.source.as_deref(),
        app.core.status.as_deref(),
    );
    if variant == Some(crate::components::VerifiedBadgeVariant::Verified) {
        return MoveInState::Official;
    }
    let is_custom_row = app.core.source.as_deref() == Some("custom");
    if variant != Some(crate::components::VerifiedBadgeVariant::Local)
        && !is_custom_row
        && is_app_cataloged(app)
    {
        return MoveInState::Official;
    }
    if variant == Some(crate::components::VerifiedBadgeVariant::Local)
        || is_custom_row
        || is_custom_existing
    {
        return MoveInState::MovedIn;
    }
    MoveInState::Available
}

/// `AppCard` 渲染变体：紧凑行式或精选卡片。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppCardVariant {
    #[default]
    CompactRow,
    FeaturedCard,
}

/// 统一应用卡片（支持 `CompactRow` 紧凑列表行与 `FeaturedCard` 精选网格卡）。
#[derive(IntoElement)]
pub struct AppCard {
    id: ElementId,
    app: AppSummary,
    variant: AppCardVariant,
    install_status: InstallStatus,
    is_favorite: bool,
    is_watched: bool,
    platform_loading: bool,
    is_moving_in: bool,
    is_custom_existing: bool,
    trend_gain_text: Option<SharedString>,
    released_text: Option<SharedString>,
    alternative_hint: Option<SharedString>,
    local_icon_path: Option<PathBuf>,
    on_open_detail: Option<AppIdCallback>,
    on_open_developer: Option<AppIdCallback>,
    on_quick_install: Option<AppIdCallback>,
    on_launch: Option<AppIdCallback>,
    on_toggle_favorite: Option<AppIdCallback>,
    on_toggle_watch: Option<AppIdCallback>,
    on_move_in: Option<MoveInCallback>,
    app_store: Option<Entity<AppStore>>,
}

impl AppCard {
    pub fn new(id: impl Into<ElementId>, app: AppSummary) -> Self {
        crate::frame_trace::count("build.card");
        Self {
            id: id.into(),
            app,
            variant: AppCardVariant::CompactRow,
            install_status: InstallStatus::default(),
            is_favorite: false,
            is_watched: false,
            platform_loading: false,
            is_moving_in: false,
            is_custom_existing: false,
            trend_gain_text: None,
            released_text: None,
            alternative_hint: None,
            local_icon_path: None,
            on_open_detail: None,
            on_open_developer: None,
            on_quick_install: None,
            on_launch: None,
            on_toggle_favorite: None,
            on_toggle_watch: None,
            on_move_in: None,
            app_store: None,
        }
    }

    pub fn variant(mut self, variant: AppCardVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn install_status(mut self, status: InstallStatus) -> Self {
        self.install_status = status;
        self
    }

    pub fn is_favorite(mut self, favorite: bool) -> Self {
        self.is_favorite = favorite;
        self
    }

    pub fn is_watched(mut self, watched: bool) -> Self {
        self.is_watched = watched;
        self
    }

    pub fn platform_loading(mut self, loading: bool) -> Self {
        self.platform_loading = loading;
        self
    }

    pub fn is_moving_in(mut self, moving: bool) -> Self {
        self.is_moving_in = moving;
        self
    }

    pub fn is_custom_existing(mut self, existing: bool) -> Self {
        self.is_custom_existing = existing;
        self
    }

    pub fn trend_gain_text(mut self, text: impl Into<SharedString>) -> Self {
        self.trend_gain_text = Some(text.into());
        self
    }

    /// 已格式化的发版时间文案，如“3 天前更新”。
    pub fn released_text(mut self, text: Option<SharedString>) -> Self {
        self.released_text = text;
        self
    }

    pub fn alternative_hint(mut self, target: impl Into<SharedString>) -> Self {
        self.alternative_hint = Some(target.into());
        self
    }

    pub fn local_icon_path(mut self, path: Option<PathBuf>) -> Self {
        self.local_icon_path = path;
        self
    }

    /// 绑定 `AppStore`：自动读取已装/纳管/收藏/关注/下载进度与平台加载态，并自动派发弹窗与收藏操作。
    pub fn bind_app_store(mut self, store: Entity<AppStore>, cx: &App) -> Self {
        let state = store.read(cx).app_card_state(&self.app);
        self.install_status = state.install_status;
        self.is_favorite = state.is_favorite;
        self.is_watched = state.is_watched;
        self.platform_loading = state.platform_loading;
        self.is_custom_existing = state.is_custom_existing;
        self.is_moving_in = state.is_moving_in;
        if self.on_move_in.is_none() {
            let store_for_move_in = store.clone();
            self.on_move_in = Some(Rc::new(move |app, _, cx| {
                store_for_move_in.update(cx, |s, cx| s.move_in_to_draft(app.clone(), cx));
            }));
        }
        self.app_store = Some(store);
        self
    }

    pub fn on_open_detail(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_detail = Some(Rc::new(handler));
        self
    }

    pub fn on_open_developer(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_developer = Some(Rc::new(handler));
        self
    }

    pub fn on_quick_install(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_quick_install = Some(Rc::new(handler));
        self
    }

    pub fn on_launch(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_launch = Some(Rc::new(handler));
        self
    }

    pub fn on_toggle_favorite(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_favorite = Some(Rc::new(handler));
        self
    }

    pub fn on_toggle_watch(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_watch = Some(Rc::new(handler));
        self
    }

    pub fn on_move_in(
        mut self,
        handler: impl Fn(&AppSummary, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_move_in = Some(Rc::new(handler));
        self
    }
}

impl AppCard {
    fn build_icon(&self) -> AppIconFrame {
        let mut frame = AppIconFrame::new(self.app.core.name.clone())
            .app_id(self.app.core.id.clone())
            .size(AppIconFrameSize::Md)
            .icon_bg(self.app.core.icon_bg.clone())
            .local_path(self.local_icon_path.clone());
        frame = frame.icon_source(&self.app.core.icon);
        frame
    }

    fn build_platform_badge(&self, locale: Locale, cx: &App) -> AnyElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let has_platforms = !self.app.core.platforms.is_empty();

        if !has_platforms && self.platform_loading {
            return h_flex()
                .min_w(theme.space(52.0))
                .px(px(6.0))
                .py(px(2.0))
                .items_center()
                .justify_center()
                .rounded(theme.radii.xs)
                .border_1()
                .border_color(gpui::transparent_black())
                .bg(palette.bg_fill_control)
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(10.0))
                        .rounded(px(3.0))
                        .bg(palette.border_subtle)
                        .opacity(0.55),
                )
                .into_any_element();
        }

        let supported_label = t(locale, "app.supported_devices");
        let other_label = t(locale, "nav.platforms_other");
        let tip: SharedString = if has_platforms {
            let names: Vec<String> = self
                .app
                .core
                .platforms
                .iter()
                .map(|p| {
                    PlatformId::parse(p)
                        .map(|pid| {
                            if pid == PlatformId::Other {
                                other_label.to_string()
                            } else {
                                pid.default_label().to_string()
                            }
                        })
                        .unwrap_or_else(|| p.clone())
                })
                .collect();
            format!("{supported_label}: {}", names.join(", ")).into()
        } else {
            format!("{supported_label}: {other_label}").into()
        };

        h_flex()
            .id(SharedString::from(format!(
                "card-plat-{}",
                self.app.core.id
            )))
            .min_w(theme.space(52.0))
            .px(px(6.0))
            .py(px(2.0))
            .gap(px(4.0))
            .items_center()
            .justify_center()
            .rounded(theme.radii.xs)
            .border_1()
            .border_color(gpui::transparent_black())
            .bg(palette.bg_fill_control)
            .text_color(palette.text_secondary)
            .text_size(theme.typography.xs)
            .line_height(relative(1.2))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .when(has_platforms, |this| {
                this.children(self.app.core.platforms.iter().map(|p| {
                    Icon::new(YeziIcon::for_platform(p))
                        .size(theme.space(11.0))
                        .text_color(palette.text_secondary)
                }))
            })
            .when(!has_platforms, |this| {
                this.child(
                    Icon::new(YeziIcon::PlatformOther)
                        .size(theme.space(11.0))
                        .text_color(palette.text_secondary),
                )
                .child(div().child(other_label.to_string()))
            })
            .into_any_element()
    }
}

impl RenderOnce for AppCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(store) = &self.app_store {
            store.read(cx).track_task(&self.app.core.id, window);
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let display_name: SharedString = self.app.core.name.clone().into();
        let display_desc: SharedString =
            card_description(&self.app, locale, t(locale, "trends.no_desc")).into();
        let display_category = localized_category_label(
            &self.app.core.category,
            &self.app.core.category_name,
            locale,
        );
        let badge = VerifiedBadge::from_app(
            self.app.core.is_verified,
            self.app.core.source.as_deref(),
            self.app.core.status.as_deref(),
        )
        .map(|b| {
            b.id(SharedString::from(format!(
                "card-vbadge-{}",
                self.app.core.id
            )))
            .size(VerifiedBadgeSize::Sm)
        });

        let is_custom_row = self.app.core.source.as_deref() == Some("custom");
        let show_move_in = self.on_move_in.is_some()
            && resolve_move_in_state(&self.app, self.is_custom_existing) == MoveInState::Available;

        let app_id = self.app.core.id.clone();
        let owner = self.app.core.owner.clone();

        let can_open_detail = self.app_store.is_some() || self.on_open_detail.is_some();
        let can_open_owner = self.app_store.is_some() || self.on_open_developer.is_some();
        let store_for_detail = self.app_store.clone();
        let on_open_detail = self.on_open_detail.clone();
        let detail_handler: AppIdCallback = Rc::new(move |id, window, cx| {
            if let Some(cb) = &on_open_detail {
                cb(id, window, cx);
            } else if let Some(store) = &store_for_detail {
                store.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::AppDetail {
                            app_id: id.to_string(),
                            force_refresh: false,
                        },
                        cx,
                    );
                });
            }
        });

        let store_for_dev = self.app_store.clone();
        let on_open_dev = self.on_open_developer.clone();
        let dev_handler: AppIdCallback = Rc::new(move |login, window, cx| {
            if let Some(cb) = &on_open_dev {
                cb(login, window, cx);
            } else if let Some(store) = &store_for_dev {
                store.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::DeveloperProfile {
                            login: login.to_string(),
                        },
                        cx,
                    );
                });
            }
        });

        let store_for_fav = self.app_store.clone();
        let on_toggle_fav = self.on_toggle_favorite.clone();
        let fav_handler: Option<AppIdCallback> =
            if on_toggle_fav.is_some() || store_for_fav.is_some() {
                Some(Rc::new(move |id, window, cx| {
                    if let Some(cb) = &on_toggle_fav {
                        cb(id, window, cx);
                    } else if let Some(store) = &store_for_fav {
                        store.update(cx, |s, cx| {
                            s.toggle_favorite(id, false, cx);
                        });
                    }
                }))
            } else {
                None
            };

        let store_for_watch = self.app_store.clone();
        let on_toggle_watch = self.on_toggle_watch.clone();
        let watch_handler: Option<AppIdCallback> =
            if on_toggle_watch.is_some() || store_for_watch.is_some() {
                Some(Rc::new(move |id, window, cx| {
                    if let Some(cb) = &on_toggle_watch {
                        cb(id, window, cx);
                    } else if let Some(store) = &store_for_watch {
                        store.update(cx, |s, cx| {
                            s.toggle_watch(id, cx);
                        });
                    }
                }))
            } else {
                None
            };

        let icon_el = self.build_icon();
        let platform_badge = self.build_platform_badge(locale, cx);
        let row_group: SharedString = format!("app-row-{}", app_id).into();

        // 对齐 Tauri `AppCard.tsx`：副标题仅显示 `{owner} · {displayCategory}`（不含版本号/协议）
        let trailing_meta = if display_category.trim().is_empty() {
            String::new()
        } else {
            format!(" · {}", display_category.trim())
        };

        let owner_btn = (!owner.trim().is_empty()).then(|| {
            let owner_click = owner.clone();
            let dev_cb = Rc::clone(&dev_handler);
            div()
                .id(SharedString::from(format!("card-owner-{}", app_id)))
                .when(can_open_owner, |d| {
                    d.role(gpui::Role::Button)
                        .aria_label(owner.clone())
                        .tab_index(0)
                        .focus_visible(|s| s.text_color(palette.brand_primary).underline())
                })
                .text_color(palette.text_tertiary)
                .text_size(theme.typography.xs)
                .cursor_pointer()
                .hover(|s| s.text_color(palette.text_primary).underline())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    dev_cb(&owner_click, window, cx);
                })
                .child(owner.clone())
        });

        let watch_slot: AnyElement = if let Some(cb) = watch_handler {
            let id_for_watch = app_id.clone();
            let is_watched = self.is_watched;
            let tip: SharedString = if is_watched {
                t(locale, "app.watch_active").into()
            } else {
                t(locale, "app.watch_inactive").into()
            };
            let icon = if is_watched {
                YeziIcon::WatchEyeActive
            } else {
                YeziIcon::Eye
            };
            let color = if is_watched {
                palette.brand_primary
            } else {
                palette.text_tertiary
            };
            div()
                .id(SharedString::from(format!("card-watch-{}", app_id)))
                .card_focus(palette.brand_primary, tip.clone())
                .debug_selector(|| format!("watch-{app_id}"))
                .size(theme.space(24.0))
                .ml(px(2.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radii.xs)
                .text_color(color)
                .cursor_pointer()
                .when(!is_watched, |d| {
                    d.opacity(0.0)
                        .group_hover(row_group.clone(), |s| s.opacity(1.0))
                })
                .hover(|s| {
                    s.bg(palette.bg_hover)
                        .text_color(if is_watched {
                            palette.brand_primary
                        } else {
                            palette.accent_star
                        })
                        .opacity(1.0)
                })
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(&id_for_watch, window, cx);
                })
                .child(Icon::new(icon).size(theme.space(14.0)))
                .into_any_element()
        } else {
            div()
                .size(theme.space(24.0))
                .ml(px(2.0))
                .flex_shrink_0()
                .into_any_element()
        };

        let fav_slot: AnyElement = if let Some(cb) = fav_handler {
            let id_for_fav = app_id.clone();
            let is_fav = self.is_favorite;
            let tip: SharedString = if is_fav {
                t(locale, "app.fav_active").into()
            } else {
                t(locale, "app.fav_inactive").into()
            };
            let icon = if is_fav {
                YeziIcon::BookmarkFill
            } else {
                YeziIcon::Bookmark
            };
            let color = if is_fav {
                palette.accent_star
            } else {
                palette.text_tertiary
            };
            div()
                .id(SharedString::from(format!("card-fav-{}", app_id)))
                .card_focus(palette.brand_primary, tip.clone())
                .size(theme.space(24.0))
                .ml(px(2.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radii.xs)
                .text_color(color)
                .cursor_pointer()
                .when(!is_fav, |d| {
                    d.opacity(0.0)
                        .group_hover(row_group.clone(), |s| s.opacity(1.0))
                })
                .hover(|s| {
                    s.bg(palette.bg_hover)
                        .text_color(palette.accent_star)
                        .opacity(1.0)
                })
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(&id_for_fav, window, cx);
                })
                .child(Icon::new(icon).size(theme.space(14.0)))
                .into_any_element()
        } else {
            div()
                .size(theme.space(24.0))
                .ml(px(2.0))
                .flex_shrink_0()
                .into_any_element()
        };

        let detail_for_install = Rc::clone(&detail_handler);
        let mut install_btn = InstallActionButton::new(
            SharedString::from(format!("card-install-{}", app_id)),
            app_id.clone(),
            self.app.core.name.clone(),
            self.app.core.platforms.clone(),
            self.install_status,
        )
        .tab_stop(can_open_detail || self.on_quick_install.is_some())
        .on_open_detail(move |id, window, cx| detail_for_install(id, window, cx));
        if let Some(cb) = self.on_quick_install.clone() {
            install_btn = install_btn.on_quick_install(move |id, window, cx| cb(id, window, cx));
        } else if let Some(store) = self.app_store.clone() {
            install_btn = install_btn.on_quick_install(move |id, _, cx| {
                store.update(cx, |s, cx| s.quick_install(id, cx));
            });
        }
        if let Some(cb) = self.on_launch.clone() {
            install_btn = install_btn.on_launch(move |id, window, cx| cb(id, window, cx));
        } else if let Some(store) = self.app_store.clone() {
            install_btn = install_btn.on_launch(move |id, _, cx| {
                store.update(cx, |s, cx| s.launch_app(id, cx));
            });
        }

        let move_in_btn = show_move_in.then(|| {
            let app_clone = self.app.clone();
            let cb = self.on_move_in.clone().unwrap();
            let label = if self.is_moving_in {
                t(locale, "custom.moving_in")
            } else {
                t(locale, "custom.move_in")
            };
            Button::new(SharedString::from(format!("card-movein-{}", app_id)))
                .secondary()
                .h(theme.space(28.0))
                .px(px(8.0))
                .text_size(theme.typography.sm)
                .icon(Icon::new(YeziIcon::Inbox).size(theme.space(13.0)))
                .label(label.to_string())
                .disabled(self.is_moving_in)
                .tooltip(t(locale, "custom.move_in_hint").to_string())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    cb(&app_clone, window, cx);
                })
        });

        let custom_tag = is_custom_row.then(|| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(theme.radii.xs)
                .border_1()
                .border_dashed()
                .border_color(palette.border_nav_active)
                .bg(palette.bg_fill_control)
                .text_color(palette.brand_primary)
                .text_size(theme.typography.xs)
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .line_height(relative(1.2))
                .whitespace_nowrap()
                .child(t(locale, "app.custom_badge").to_string())
        });
        let text_tag = |text: SharedString, color, weight| {
            h_flex()
                .flex_shrink_0()
                .items_center()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(theme.radii.xs)
                .border_1()
                .border_color(gpui::transparent_black())
                .bg(palette.bg_fill_control)
                .text_color(color)
                .text_size(theme.typography.xs)
                .font_weight(weight)
                .font_features(crate::components::count_badge::tabular_nums())
                .line_height(relative(1.2))
                .whitespace_nowrap()
                .child(text)
        };
        let trend_tag = self
            .trend_gain_text
            .map(|text| text_tag(text, palette.text_primary, FONT_WEIGHT_SEMIBOLD));
        let released_tag = self
            .released_text
            .map(|text| text_tag(text, palette.text_secondary, FONT_WEIGHT_MEDIUM));
        let alt_tag = self.alternative_hint.map(|target| {
            let text = t_args(
                locale,
                "search.alternative_to",
                &[("target", target.as_ref())],
            );
            StatusTag::new(text)
        });
        let forge_tag = self
            .app
            .core
            .forge
            .as_deref()
            .filter(|f| !f.trim().is_empty() && !f.eq_ignore_ascii_case("github"))
            .map(|forge| {
                let host = self
                    .app
                    .core
                    .forge_host
                    .as_deref()
                    .filter(|h| !h.trim().is_empty())
                    .unwrap_or(forge);
                let forge_tip: SharedString =
                    format!("{}: {host}", t(locale, "app.code_source")).into();
                h_flex()
                    .id(SharedString::from(format!("card-forge-{app_id}")))
                    .px(px(6.0))
                    .py(px(2.0))
                    .gap(px(4.0))
                    .items_center()
                    .rounded(theme.radii.xs)
                    .border_1()
                    .border_color(palette.border_nav_active)
                    .bg(palette.brand_subtle)
                    .text_color(palette.brand_primary)
                    .text_size(theme.typography.xs)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .line_height(relative(1.2))
                    .tooltip(move |window, cx| Tooltip::new(forge_tip.clone()).build(window, cx))
                    .child(
                        Icon::new(YeziIcon::for_forge(forge))
                            .size(theme.space(12.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(div().child(host.to_string()))
            });

        let click_app_id = app_id.clone();
        let card_detail_cb = Rc::clone(&detail_handler);
        let viewport_w = f32::from(window.viewport_size().width) / theme.ui_scale.factor();
        let hide_desc_narrow = viewport_w <= 720.0;
        let header_w = if viewport_w <= 1024.0 {
            theme.space(172.0)
        } else {
            theme.space(232.0)
        };

        match self.variant {
            AppCardVariant::CompactRow => h_flex()
                .id(self.id)
                .debug_selector(|| format!("compact-row-{app_id}"))
                .group(row_group)
                .when(can_open_detail, |d| {
                    d.card_focus(palette.brand_primary, display_name.clone())
                })
                .w_full()
                .min_w_0()
                .min_h(theme.space(36.0))
                // 平铺在页面底色上，悬停才填充；透明边框留给键盘焦点描边
                .px(px(7.0))
                .py(px(5.0))
                .gap(px(10.0))
                .items_center()
                .justify_between()
                .rounded(theme.radii.xl)
                .border_1()
                .border_color(gpui::transparent_black())
                .cursor_pointer()
                .hover(|s| s.bg(palette.bg_hover))
                .on_click(move |_, window, cx| {
                    card_detail_cb(&click_app_id, window, cx);
                })
                .child(
                    h_flex()
                        .when(hide_desc_narrow, |d| d.flex_1())
                        .when(!hide_desc_narrow, |d| {
                            d.w(header_w).flex_shrink_0().max_w(relative(0.6))
                        })
                        .min_w_0()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon_el)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(palette.text_primary)
                                                .text_size(theme.typography.base)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(display_name),
                                        )
                                        .when_some(badge, |this, b| this.child(b)),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(palette.text_tertiary)
                                        .text_size(theme.typography.xs)
                                        .when_some(owner_btn, |this, ob| this.child(ob))
                                        .when(!trailing_meta.is_empty(), |this| {
                                            this.child(div().truncate().child(trailing_meta))
                                        }),
                                ),
                        )
                        .child(watch_slot)
                        .child(fav_slot),
                )
                .when(!hide_desc_narrow, |this| {
                    this.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.sm)
                            .child(display_desc),
                    )
                })
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap(px(4.0))
                                .overflow_hidden()
                                .child(StarTag::new(self.app.core.stars))
                                .when_some(custom_tag, |this, tag| this.child(tag))
                                .when_some(trend_tag, |this, tag| this.child(tag))
                                .when_some(released_tag, |this, tag| this.child(tag))
                                .when_some(alt_tag, |this, tag| this.child(tag))
                                .child(platform_badge)
                                .when_some(forge_tag, |this, tag| this.child(tag)),
                        )
                        .when_some(move_in_btn, |this, btn| this.child(btn))
                        .child(install_btn),
                )
                .into_any_element(),

            AppCardVariant::FeaturedCard => v_flex()
                .debug_selector(|| format!("featured-{app_id}"))
                .id(self.id)
                .group(row_group)
                .when(can_open_detail, |d| {
                    d.card_focus(palette.brand_primary, display_name.clone())
                })
                .w_full()
                .h_full()
                .min_w_0()
                .p(px(16.0))
                .gap(px(8.0))
                .rounded(theme.radii.xl)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .cursor_pointer()
                .hover(|s| {
                    s.bg(palette.bg_card_hover)
                        .border_color(palette.border_highlight)
                })
                .on_click(move |_, window, cx| {
                    card_detail_cb(&click_app_id, window, cx);
                })
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(10.0))
                        .min_w_0()
                        .flex_wrap()
                        .child(icon_el)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(theme.control(40.))
                                .gap(px(2.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .debug_selector(|| {
                                                    format!("featured-name-{app_id}")
                                                })
                                                .min_w_0()
                                                .truncate()
                                                .text_color(palette.text_primary)
                                                .text_size(theme.typography.base)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(display_name),
                                        )
                                        .when_some(badge, |this, b| this.child(b)),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(palette.text_tertiary)
                                        .text_size(theme.typography.xs)
                                        .when_some(owner_btn, |this, ob| this.child(ob))
                                        .when(!trailing_meta.is_empty(), |this| {
                                            this.child(div().truncate().child(trailing_meta))
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .ml_auto()
                                .child(watch_slot)
                                .child(fav_slot),
                        ),
                )
                .child(
                    div()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.sm)
                        .line_height(relative(1.4))
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(display_desc),
                )
                .child(
                    h_flex()
                        .mt_auto()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .pt(px(4.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(4.0))
                                .min_w_0()
                                .overflow_hidden()
                                .child(StarTag::new(self.app.core.stars))
                                .when_some(custom_tag, |this, tag| this.child(tag))
                                .when_some(trend_tag, |this, tag| this.child(tag))
                                .when_some(released_tag, |this, tag| this.child(tag))
                                .when_some(alt_tag, |this, tag| this.child(tag))
                                .child(platform_badge)
                                .when_some(forge_tag, |this, tag| this.child(tag)),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(px(6.0))
                                .when_some(move_in_btn, |this, btn| this.child(btn))
                                .child(install_btn),
                        ),
                )
                .into_any_element(),
        }
    }
}

type RowRenderFn = Rc<dyn Fn(usize, &mut Window, &mut App) -> AppCard>;
type ColumnsMeasuredFn = Rc<dyn Fn(usize, f32, &mut App)>;

/// 固定视口使用 uniform_list，随内容撑高的列表使用 ViewShell 的裁剪区。
#[derive(IntoElement)]
pub struct AppRowList {
    id: ElementId,
    item_count: usize,
    scroll_handle: Option<UniformListScrollHandle>,
    sizing_behavior: ListSizingBehavior,
    render_row: RowRenderFn,
    row_key: Option<Box<dyn Fn(usize) -> String>>,
}

impl AppRowList {
    pub fn new(
        id: impl Into<ElementId>,
        item_count: usize,
        render_row: impl Fn(usize, &mut Window, &mut App) -> AppCard + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            item_count,
            scroll_handle: None,
            sizing_behavior: ListSizingBehavior::Auto,
            render_row: Rc::new(render_row),
            row_key: None,
        }
    }

    /// 从 [`AppSummary`] 切片构建标准行列表（自动绑定 `AppStore`）。
    pub fn from_apps(
        id: impl Into<ElementId>,
        apps: Rc<Vec<AppSummary>>,
        app_store: Option<Entity<AppStore>>,
    ) -> Self {
        let count = apps.len();
        Self::new(id, count, move |ix, _window, cx| {
            let app = apps[ix].clone();
            let mut card =
                AppCard::new(SharedString::from(format!("row-{ix}-{}", app.core.id)), app);
            if let Some(store) = &app_store {
                card = card.bind_app_store(store.clone(), cx);
            }
            card
        })
    }

    pub fn scroll_handle(mut self, handle: UniformListScrollHandle) -> Self {
        self.scroll_handle = Some(handle);
        self
    }

    pub fn row_key(mut self, key: impl Fn(usize) -> String + 'static) -> Self {
        self.row_key = Some(Box::new(key));
        self
    }

    pub fn sizing_behavior(mut self, behavior: ListSizingBehavior) -> Self {
        self.sizing_behavior = behavior;
        self
    }
}

impl RenderOnce for AppRowList {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let count = self.item_count;
        let render_row = self.render_row;

        if self.sizing_behavior == ListSizingBehavior::Infer && self.scroll_handle.is_none() {
            let theme = YeziTheme::global(_cx);
            let pitch = theme.space(APP_ROW_PITCH_PX);
            let gap = theme.space(APP_ROW_GAP_PX);
            let list = crate::views::viewport::Viewport::new(
                self.id,
                count,
                pitch,
                move |ix, _, window, cx| {
                    crate::frame_trace::count("build.row");
                    div()
                        .w_full()
                        .pb(gap)
                        .child(render_row(ix, window, cx))
                        .into_any_element()
                },
            );
            return match self.row_key {
                Some(key) => list.keyed(key),
                None => list,
            }
            .into_any_element();
        }

        let mut list = uniform_list(self.id, count, move |range, window, cx| {
            let mut rows = Vec::with_capacity(range.len());
            for ix in range {
                let is_last = ix + 1 == count;
                crate::frame_trace::count("build.row");
                let card = render_row(ix, window, cx);
                rows.push(
                    div()
                        .w_full()
                        .when(!is_last, |this| this.pb(px(APP_ROW_GAP_PX)))
                        .child(card),
                );
            }
            rows
        })
        .w_full()
        .max_w(px(APP_ROW_LIST_MAX_WIDTH))
        .mx_auto()
        .h_full()
        .with_sizing_behavior(self.sizing_behavior);

        if let Some(handle) = self.scroll_handle {
            list = list.track_scroll(&handle);
        }

        list.into_any_element()
    }
}

/// 精选卡片栅格变体：`Standard`（`>=800`: 4 列, `440..799`: 2 列, `<440`: 1 列）或 `Pair`（`>=440`: 2 列, `<440`: 1 列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeaturedGridVariant {
    #[default]
    Standard,
    Pair,
}

/// 按内容区容器宽度计算精选卡片栅格列数。
pub fn featured_grid_columns(content_width_px: f32, variant: FeaturedGridVariant) -> usize {
    if content_width_px < TWO_COLUMN_MIN_WIDTH {
        1
    } else if variant == FeaturedGridVariant::Pair || content_width_px < FOUR_COLUMN_CONTENT_WIDTH {
        2
    } else {
        4
    }
}

/// 响应式精选卡片栅格（4 / 2 / 1 列与 Pair 2 / 1 列，按内容区容器宽度自动切列）。
#[derive(IntoElement)]
pub struct FeaturedCardGrid {
    id: ElementId,
    items: Vec<AnyElement>,
    variant: FeaturedGridVariant,
    gap: Pixels,
    width_override: Option<f32>,
    on_columns_measured: Option<ColumnsMeasuredFn>,
}

impl FeaturedCardGrid {
    pub fn new(id: impl Into<ElementId>, items: Vec<AnyElement>) -> Self {
        Self {
            id: id.into(),
            items,
            variant: FeaturedGridVariant::Standard,
            gap: px(16.0),
            width_override: None,
            on_columns_measured: None,
        }
    }

    pub fn variant(mut self, variant: FeaturedGridVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    /// 显式指定容器宽度（px），跳过自适应测量直接按该宽度切列。
    pub fn width_override(mut self, width_px: f32) -> Self {
        self.width_override = Some(width_px);
        self
    }

    /// 容器宽度测量回调：每帧测量后报告实际 `(columns, measured_width_px)`。
    pub fn on_columns_measured(mut self, handler: impl Fn(usize, f32, &mut App) + 'static) -> Self {
        self.on_columns_measured = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for FeaturedCardGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let variant = self.variant;
        let initial_width = self
            .width_override
            .unwrap_or_else(|| f32::from(window.viewport_size().width));
        let initial_cols = featured_grid_columns(initial_width, variant);

        let measure_state = window.use_keyed_state(self.id.clone(), cx, |_, _| initial_cols);

        #[cfg(test)]
        crate::render_regressions::observe_grid_entity(&measure_state, cx);

        let cols = if let Some(override_w) = self.width_override {
            featured_grid_columns(override_w, variant)
        } else {
            *measure_state.read(cx)
        };

        let on_measured = self.on_columns_measured;
        let state_for_canvas = measure_state.clone();
        let override_w = self.width_override;
        let probe = canvas(
            move |bounds, _window, cx| {
                let width_px = override_w.unwrap_or_else(|| f32::from(bounds.size.width));
                let next_cols = featured_grid_columns(width_px, variant);
                if let Some(cb) = &on_measured {
                    cb(next_cols, width_px, cx);
                }
                if *state_for_canvas.read(cx) != next_cols {
                    let st = state_for_canvas.clone();
                    cx.defer(move |cx| {
                        st.update(cx, |s, cx| {
                            if *s != next_cols {
                                *s = next_cols;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        // 脱离文档流，否则会占掉首行之前的一个行距
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(0.0));

        let mut rows: Vec<Vec<AnyElement>> = Vec::new();
        let mut current_row: Vec<AnyElement> = Vec::with_capacity(cols);
        for item in self.items {
            current_row.push(item);
            if current_row.len() == cols {
                rows.push(current_row);
                current_row = Vec::with_capacity(cols);
            }
        }
        if !current_row.is_empty() {
            rows.push(current_row);
        }

        let gap = self.gap;
        v_flex()
            .id(self.id)
            .relative()
            .w_full()
            .max_w(px(APP_ROW_LIST_MAX_WIDTH))
            .mx_auto()
            .gap(gap)
            .child(probe)
            .children(rows.into_iter().map(|row| {
                h_flex().w_full().items_stretch().gap(gap).children(
                    row.into_iter()
                        .map(|el| div().flex_1().min_w_0().child(el).into_any_element()),
                )
            }))
    }
}

/// GPUI 在 KeyUp 时派发键盘点击；simulate_keystrokes 只发送 KeyDown。
#[cfg(test)]
pub(crate) fn press_card_key(cx: &mut gpui::VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{AppContext as _, Bounds, Context, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use yezi_core::models::AppCore;

    fn sample_app(id: &str, owner: &str, name: &str, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: Some(format!("English desc for {name}")),
                owner: owner.to_string(),
                repo: name.to_lowercase(),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("{name} 中文简介"),
                stars: 1250,
                forks: 42,
                license: "MIT".to_string(),
                latest_version: "1.4.2".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn install_action_resolution_matches_five_states() {
        let with_plat = vec!["windows".to_string()];
        let empty_plat: Vec<String> = Vec::new();

        assert_eq!(
            resolve_install_action(&with_plat, InstallStatus::new(true, None, false)),
            InstallActionKind::Unknown
        );
        assert_eq!(
            resolve_install_action(&empty_plat, InstallStatus::new(false, None, false)),
            InstallActionKind::Detail
        );
        assert_eq!(
            resolve_install_action(&with_plat, InstallStatus::new(false, None, true)),
            InstallActionKind::Installing
        );
        assert_eq!(
            resolve_install_action(
                &with_plat,
                InstallStatus::new(true, Some(true), false).uninstalling(true)
            ),
            InstallActionKind::Uninstalling
        );
        assert_eq!(
            resolve_install_action(&with_plat, InstallStatus::new(true, Some(true), false)),
            InstallActionKind::Managed
        );
        assert_eq!(
            resolve_install_action(&with_plat, InstallStatus::new(false, Some(false), false)),
            InstallActionKind::Get
        );
        assert_eq!(
            resolve_install_action(&with_plat, InstallStatus::new(true, Some(false), false)),
            InstallActionKind::Get
        );
    }

    #[test]
    fn featured_grid_breakpoints_match_baseline_css() {
        assert_eq!(
            featured_grid_columns(1200.0, FeaturedGridVariant::Standard),
            4
        );
        assert_eq!(
            featured_grid_columns(800.0, FeaturedGridVariant::Standard),
            4
        );
        assert_eq!(
            featured_grid_columns(799.0, FeaturedGridVariant::Standard),
            2
        );
        assert_eq!(
            featured_grid_columns(440.0, FeaturedGridVariant::Standard),
            2
        );
        assert_eq!(
            featured_grid_columns(439.0, FeaturedGridVariant::Standard),
            1
        );

        assert_eq!(featured_grid_columns(1200.0, FeaturedGridVariant::Pair), 2);
        assert_eq!(featured_grid_columns(440.0, FeaturedGridVariant::Pair), 2);
        assert_eq!(featured_grid_columns(439.0, FeaturedGridVariant::Pair), 1);
    }

    #[test]
    fn card_description_and_category_label_skip_placeholders() {
        let mut app = sample_app("acme/tool", "acme", "Tool", vec!["windows"]);
        assert_eq!(
            card_description(&app, Locale::ZhCn, "fallback"),
            "Tool 中文简介"
        );
        assert_eq!(
            card_description(&app, Locale::EnUs, "fallback"),
            "English desc for Tool"
        );

        app.core.description = "No description available".to_string();
        app.core.description_en = Some("...".to_string());
        assert_eq!(card_description(&app, Locale::EnUs, "fallback"), "fallback");

        assert_eq!(
            localized_category_label("dev", "Dev", Locale::ZhCn),
            "开发工具"
        );
        assert_eq!(
            localized_category_label("dev", "Dev", Locale::EnUs),
            "Development"
        );
    }

    #[gpui::test]
    fn featured_card_grid_measures_1200_800_799_440_439_widths_in_headless_window(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
        });

        let measured_cols = Arc::new(AtomicUsize::new(0));
        let measured_w = Rc::new(RefCell::new(0.0f32));

        struct GridHarness {
            width: f32,
            measured_cols: Arc<AtomicUsize>,
            measured_w: Rc<RefCell<f32>>,
        }

        impl gpui::Render for GridHarness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let cols_out = Arc::clone(&self.measured_cols);
                let w_out = Rc::clone(&self.measured_w);
                let cards: Vec<AnyElement> = (0..5)
                    .map(|i| {
                        AppCard::new(
                            SharedString::from(format!("fc-{i}")),
                            sample_app(
                                &format!("acme/app-{i}"),
                                "acme",
                                &format!("App {i}"),
                                vec!["windows"],
                            ),
                        )
                        .variant(AppCardVariant::FeaturedCard)
                        .into_any_element()
                    })
                    .collect();

                div().w(px(self.width)).h(px(700.0)).child(
                    FeaturedCardGrid::new("test-featured-grid", cards).on_columns_measured(
                        move |cols, w, _| {
                            cols_out.store(cols, Ordering::SeqCst);
                            *w_out.borrow_mut() = w;
                        },
                    ),
                )
            }
        }

        let cols_ref = Arc::clone(&measured_cols);
        let w_ref = Rc::clone(&measured_w);
        let (harness, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                let v = cx.new(|_| GridHarness {
                    width: 1200.0,
                    measured_cols: Arc::clone(&cols_ref),
                    measured_w: Rc::clone(&w_ref),
                });

                (v.clone(), Root::new(v, window, cx))
            });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        for (width, expected_cols) in [
            (1200.0f32, 4usize),
            (800.0, 4),
            (799.0, 2),
            (440.0, 2),
            (439.0, 1),
        ] {
            harness.update(&mut vcx, |h, cx| {
                h.width = width;
                cx.notify();
            });
            vcx.simulate_resize(gpui::size(px(width.max(440.0) + 40.0), px(800.0)));
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });

            assert_eq!(
                measured_cols.load(Ordering::SeqCst),
                expected_cols,
                "width {width}px must produce {expected_cols} columns"
            );
            assert!((*measured_w.borrow() - width).abs() < 1.0);
        }
    }

    #[gpui::test]
    fn app_row_list_virtualizes_400_rows_and_only_renders_visible_subset(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
        });

        let rendered_indices = Rc::new(RefCell::new(Vec::<usize>::new()));
        let apps: Rc<Vec<AppSummary>> = Rc::new(
            (0..400)
                .map(|i| {
                    sample_app(
                        &format!("acme/row-{i}"),
                        "acme",
                        &format!("RowApp {i}"),
                        vec!["windows", "linux"],
                    )
                })
                .collect(),
        );

        struct ListHarness {
            apps: Rc<Vec<AppSummary>>,
            rendered: Rc<RefCell<Vec<usize>>>,
        }

        impl gpui::Render for ListHarness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let apps = Rc::clone(&self.apps);
                let rendered = Rc::clone(&self.rendered);
                div().w(px(960.0)).h(px(420.0)).child(AppRowList::new(
                    "virtual-400-list",
                    apps.len(),
                    move |ix, _, _| {
                        rendered.borrow_mut().push(ix);
                        AppCard::new(SharedString::from(format!("r-{ix}")), apps[ix].clone())
                    },
                ))
            }
        }

        let log_ref = Rc::clone(&rendered_indices);
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let view = cx.new(|_| ListHarness {
                apps,
                rendered: Rc::clone(&log_ref),
            });

            Root::new(view, window, cx)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(gpui::size(px(1000.0), px(500.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        let rendered = rendered_indices.borrow();
        assert!(
            !rendered.is_empty() && rendered.len() < 40,
            "expected only visible subset of 400 rows to render, got {} rows: {:?}",
            rendered.len(),
            *rendered
        );
    }

    #[gpui::test]
    fn card_keyboard_activates_only_the_focused_target(cx: &mut TestAppContext) {
        struct Cards(Rc<RefCell<Vec<&'static str>>>);

        impl gpui::Render for Cards {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let record = |action: &'static str| {
                    let events = self.0.clone();
                    move |_: &str, _: &mut Window, _: &mut App| events.borrow_mut().push(action)
                };
                let app = sample_app("acme/tool", "acme", "Tool", vec!["windows"]);
                v_flex()
                    .w(px(900.))
                    .child(AppCard::new("preview", app.clone()))
                    .child(
                        AppCard::new("row", app.clone())
                            .on_open_detail(record("row"))
                            .on_open_developer(record("author"))
                            .on_toggle_watch(record("watch"))
                            .on_toggle_favorite(record("favorite"))
                            .on_quick_install(record("install")),
                    )
                    .child(
                        div().h(px(220.)).child(
                            AppCard::new("featured", app)
                                .variant(AppCardVariant::FeaturedCard)
                                .on_open_detail(record("featured"))
                                .install_status(InstallStatus::new(false, None, true))
                                .on_quick_install(record("disabled")),
                        ),
                    )
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let view = cx.new(|_| Cards(events.clone()));

            Root::new(view, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Unbound previews and the busy install button must not create dead Tab stops.
        for (direction, expected) in [
            ("tab", "row"),
            ("tab", "author"),
            ("tab", "watch"),
            ("tab", "favorite"),
            ("tab", "install"),
            ("tab", "featured"),
            ("tab", "row"),
            ("shift-tab", "featured"),
        ] {
            press_card_key(&mut vcx, direction);
            for key in ["enter", "space"] {
                press_card_key(&mut vcx, key);
                assert_eq!(*events.borrow(), [expected], "{key} on {expected}");
                events.borrow_mut().clear();
            }
        }
    }

    #[gpui::test]
    fn app_card_clicks_dispatch_app_detail_and_developer_profile_modals(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        struct CardClickHarness {
            store: Entity<AppStore>,
            card_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
        }

        impl gpui::Render for CardClickHarness {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let app = sample_app("acme/rustdesk", "acme-owner", "RustDesk", vec!["windows"]);
                let card =
                    AppCard::new("clickable-card", app).bind_app_store(self.store.clone(), cx);

                let card_bounds = Rc::clone(&self.card_bounds);
                div()
                    .w(px(900.0))
                    .h(px(200.0))
                    .p(px(12.0))
                    .on_children_prepainted(move |children, _, _| {
                        if let Some(first) = children.first() {
                            *card_bounds.borrow_mut() = Some(*first);
                        }
                    })
                    .child(card)
            }
        }

        let card_bounds = Rc::new(RefCell::new(None));
        let store_for_win = store.clone();
        let cb_ref = Rc::clone(&card_bounds);
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let view = cx.new(|_| CardClickHarness {
                store: store_for_win,
                card_bounds: cb_ref,
            });

            Root::new(view, window, cx)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(gpui::size(px(960.0), px(300.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Click card body -> dispatches OpenModal::AppDetail
        let bounds = card_bounds.borrow().expect("card bounds captured");
        vcx.simulate_click(
            gpui::point(bounds.center().x, bounds.center().y),
            gpui::Modifiers::none(),
        );
        cx.read(|cx| {
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::AppDetail {
                    app_id: "acme/rustdesk".to_string(),
                    force_refresh: false,
                })
            );
        });

        // Click owner element directly by bounds lookup via mouse hit -> OpenModal::DeveloperProfile
        // Verify owner coordinates sit inside the left metadata column (approx x=80, y=38).
        let owner_pos = gpui::point(bounds.origin.x + px(70.0), bounds.origin.y + px(34.0));
        vcx.simulate_click(owner_pos, gpui::Modifiers::none());
        cx.read(|cx| {
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::DeveloperProfile {
                    login: "acme-owner".to_string(),
                })
            );
        });
    }
}

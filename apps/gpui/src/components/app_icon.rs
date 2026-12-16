//! 本地路径图标与头像原语（ADR-0015 & ADR-0025）：`AppIcon`、`AppIconFrame`、`CachedAvatar`。
//!
//! 严禁向 `gpui::img()` 传入 `http://` / `https://` / `data:` 链接；所有图像仅接受已落盘的
//! 本地 `PathBuf` 或内置 [`YeziIcon`]，缺失或解码失败时统一回退首字母圆角徽章。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::i18n::{t_args, Locale};
use crate::stores::{is_local_image_path, is_remote_http_url, AssetImageCache, IconStore};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, img, prelude::FluentBuilder as _, px, relative, AnyElement, App, ClickEvent, ElementId,
    Entity, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels,
    RenderOnce, Rgba, SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::Icon;
use std::path::PathBuf;
use std::rc::Rc;

/// 生成应用名称的首字母缩写徽章（如 `"RustDesk" -> "RD"`、`"Visual Studio Code" -> "VS"`）。
pub fn get_initials(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return "?".to_string();
    }

    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next();
        let b = words[1].chars().next();
        if let (Some(a), Some(b)) = (a, b) {
            return format!("{}{}", a, b).to_uppercase();
        }
    }

    // 驼峰拆分（仅 ASCII 大写边界）：如 RustDesk -> RD。
    let camel_initials: Vec<char> = extract_camel_initials(trimmed);
    if camel_initials.len() >= 2 {
        return format!("{}{}", camel_initials[0], camel_initials[1]).to_uppercase();
    }

    trimmed.chars().take(2).collect::<String>().to_uppercase()
}

fn extract_camel_initials(word: &str) -> Vec<char> {
    let mut initials = Vec::new();
    let mut in_segment = false;
    for ch in word.chars() {
        if ch.is_ascii_uppercase() {
            if !in_segment {
                initials.push(ch);
                in_segment = true;
            }
        } else {
            in_segment = false;
        }
    }
    initials
}

/// 按优先级解析有效本地图标路径：`explicit_override` > `store_path` > `prop_path`。
pub fn resolve_active_local_path(
    explicit_override: Option<&PathBuf>,
    store_path: Option<&PathBuf>,
    prop_path: Option<&PathBuf>,
) -> Option<PathBuf> {
    for candidate in [explicit_override, store_path, prop_path]
        .into_iter()
        .flatten()
    {
        if is_local_image_path(candidate) {
            return Some(candidate.clone());
        }
    }
    None
}

/// 解析目录 `icon_bg`（`linear-gradient(<angle>, <c1>, <c2>)` 或单个 `#rgb` / `#rrggbb`）为徽章渐变起止色。
///
/// 无法识别的取值返回 `None`，调用方回退主题默认徽章底色。
pub fn parse_icon_bg(raw: &str) -> Option<(Hsla, Hsla)> {
    let colors: Vec<Hsla> = raw
        .split(|c: char| c == ',' || c == '(' || c == ')' || c.is_whitespace())
        .filter_map(parse_hex_color)
        .collect();
    match colors.as_slice() {
        [single] => Some((*single, *single)),
        [start, .., end] => Some((*start, *end)),
        [] => None,
    }
}

fn parse_hex_color(token: &str) -> Option<Hsla> {
    let hex = token.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |s: &str| u8::from_str_radix(s, 16).ok().map(|v| f32::from(v) / 255.0);
    let (r, g, b) = match hex.len() {
        3 => {
            let expand = |i: usize| {
                let c = &hex[i..i + 1];
                channel(&format!("{c}{c}"))
            };
            (expand(0)?, expand(1)?, expand(2)?)
        }
        6 => (
            channel(&hex[0..2])?,
            channel(&hex[2..4])?,
            channel(&hex[4..6])?,
        ),
        _ => return None,
    };
    Some(Hsla::from(Rgba { r, g, b, a: 1.0 }))
}

fn render_initials_tile(
    initials: SharedString,
    bg: Hsla,
    text_color: Hsla,
    font_size: Pixels,
    radius: Pixels,
) -> AnyElement {
    let is_empty_symbol = initials.as_ref() == "?";
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius)
        .bg(bg)
        .text_color(text_color)
        .text_size(font_size)
        .font_weight(FONT_WEIGHT_SEMIBOLD)
        .line_height(relative(1.0))
        .when(is_empty_symbol, |this| {
            this.child(
                Icon::new(YeziIcon::Package)
                    .size(font_size * 1.1)
                    .text_color(text_color),
            )
        })
        .when(!is_empty_symbol, |this| this.child(initials))
        .into_any_element()
}

/// 应用图标原语：仅接受本地 `PathBuf` 或内置 [`YeziIcon`]，缺失或加载失败时回退首字母徽章。
#[derive(IntoElement)]
pub struct AppIcon {
    name: SharedString,
    app_id: Option<String>,
    local_path: Option<PathBuf>,
    override_path: Option<PathBuf>,
    force_badge: bool,
    builtin_icon: Option<YeziIcon>,
    remote_url_hint: Option<SharedString>,
    icon_store: Option<Entity<IconStore>>,
    size: Pixels,
    fit: ObjectFit,
    inset_padding: Option<Pixels>,
    radius: Option<Pixels>,
    badge_font_size: Option<Pixels>,
    bg_override: Option<Hsla>,
    icon_bg: Option<(Hsla, Hsla)>,
}

impl AppIcon {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            app_id: None,
            local_path: None,
            override_path: None,
            force_badge: false,
            builtin_icon: None,
            remote_url_hint: None,
            icon_store: None,
            size: px(36.0),
            fit: ObjectFit::Cover,
            inset_padding: None,
            radius: None,
            badge_font_size: None,
            bg_override: None,
            icon_bg: None,
        }
    }

    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    /// 指定本地磁盘图像路径（若传入非本地路径将被守卫拒绝并回退首字母徽章）。
    pub fn local_path(mut self, path: impl Into<PathBuf>) -> Self {
        let p = path.into();
        if is_local_image_path(&p) {
            self.local_path = Some(p);
        }
        self
    }

    pub fn maybe_local_path(mut self, path: Option<PathBuf>) -> Self {
        if let Some(p) = path.filter(|p| is_local_image_path(p)) {
            self.local_path = Some(p);
        }
        self
    }

    pub fn override_path(mut self, path: Option<PathBuf>) -> Self {
        if let Some(p) = path.filter(|p| is_local_image_path(p)) {
            self.override_path = Some(p);
        }
        self
    }

    /// 显式切为 L5 首字母徽章（忽略已有本地路径）。
    pub fn force_badge(mut self, force: bool) -> Self {
        self.force_badge = force;
        self
    }

    /// 使用编译期嵌入的单色 SVG 矢量图标。
    pub fn builtin_icon(mut self, icon: YeziIcon) -> Self {
        self.builtin_icon = Some(icon);
        self
    }

    /// 绑定 `IconStore` 与可选远端 URL 线索：若尚未落盘，后台由 `IconStore` 经 `yezi-core` 下载落盘，
    /// 绝不将远端 URL 直接传入 `gpui::img()`。
    pub fn icon_store(mut self, store: Entity<IconStore>) -> Self {
        self.icon_store = Some(store);
        self
    }

    pub fn remote_url_hint(mut self, url: impl Into<SharedString>) -> Self {
        let u: SharedString = url.into();
        if is_remote_http_url(&u) {
            self.remote_url_hint = Some(u);
        }
        self
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }

    pub fn inset_padding(mut self, padding: Pixels) -> Self {
        self.inset_padding = Some(padding);
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn badge_font_size(mut self, font_size: Pixels) -> Self {
        self.badge_font_size = Some(font_size);
        self
    }

    pub fn bg(mut self, bg: Hsla) -> Self {
        self.bg_override = Some(bg);
        self
    }

    /// 保留目录 `icon_bg` 解析入口以兼容调用方；渲染时按 D4 去彩规范忽略该值，首字母徽章统一使用中性底色（除非显式设置 [`Self::bg`]）。
    pub fn icon_bg(mut self, icon_bg: &str) -> Self {
        self.icon_bg = parse_icon_bg(icon_bg);
        self
    }
}

impl RenderOnce for AppIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let outer_radius = self.radius.unwrap_or(theme.radii.lg);
        let inner_radius = if self.inset_padding.is_some() {
            theme.radii.xs
        } else {
            outer_radius
        };
        let badge_font = self
            .badge_font_size
            .unwrap_or_else(|| px((f32::from(self.size) * 0.42).max(10.0)));
        // Tauri AppIcon.tsx D4 去彩规范：首字母徽章恒用中性 `--bg-fill-control` 与 `--text-secondary`
        let _ = self.icon_bg;
        let badge_bg = self.bg_override.unwrap_or(palette.bg_fill_control);
        let badge_text_color = palette.text_secondary;
        let icon_text_color = palette.text_secondary;
        let dark_plate = theme.is_dark().then(|| palette.text_primary.opacity(0.88));

        let store_ref = self
            .icon_store
            .clone()
            .or_else(|| IconStore::try_global(cx));

        let (store_explicit_badge, store_path) = match &store_ref {
            Some(store) => {
                let s = store.read(cx);
                s.track(
                    self.app_id.as_deref(),
                    self.remote_url_hint.as_deref(),
                    window,
                );
                let by_id = self
                    .app_id
                    .as_deref()
                    .and_then(|id| s.resolved_path(id).cloned());
                // `IconStore` 对已按 URL 落盘的图标拒绝重拉，因此需回读 URL 维度缓存。
                let by_url = self
                    .remote_url_hint
                    .as_deref()
                    .and_then(|url| s.cached_path_for_url(url).cloned());
                let explicit = self
                    .app_id
                    .as_deref()
                    .is_some_and(|id| s.is_explicit_badge(id));
                (explicit, by_id.or(by_url))
            }
            None => (false, None),
        };

        let is_badge_forced = self.force_badge || store_explicit_badge;
        let candidate_path = if is_badge_forced {
            None
        } else {
            resolve_active_local_path(
                self.override_path.as_ref(),
                store_path.as_ref(),
                self.local_path.as_ref(),
            )
        };

        let has_core = YeziGlobal::try_global(cx).is_some();
        let should_fetch_remote = match (&store_ref, &self.remote_url_hint) {
            (Some(store), Some(url)) if !is_badge_forced && has_core => store
                .read(cx)
                .should_request_remote_icon(self.app_id.as_deref(), url.as_ref()),
            _ => false,
        };

        let decoded = match candidate_path {
            Some(path) => crate::stores::local_image::local_image(&path, window, cx, |cx| {
                if let Some(store) = &store_ref {
                    store.update(cx, |s, cx| {
                        s.reject_path(
                            self.app_id.as_deref(),
                            self.remote_url_hint.as_deref(),
                            &path,
                            cx,
                        )
                    });
                }
            }),
            None => {
                if should_fetch_remote {
                    if let (Some(store), Some(url)) =
                        (store_ref.clone(), self.remote_url_hint.clone())
                    {
                        let app_id = self.app_id.clone();
                        cx.defer(move |cx| {
                            store.update(cx, |s, cx| {
                                s.ensure_remote_icon(app_id.as_deref(), url.as_ref(), cx);
                            });
                        });
                    }
                }
                None
            }
        };

        let initials: SharedString = get_initials(&self.name).into();

        let has_image = decoded.is_some();
        let plate =
            dark_plate.filter(|_| decoded.as_ref().is_some_and(|image| image.is_dark_icon()));
        let content: AnyElement = if let Some(decoded) = decoded {
            let fb_initials = initials.clone();
            let banner = decoded.svg_aspect_ratio.filter(|&ratio| {
                matches!(self.fit, ObjectFit::Contain | ObjectFit::Cover)
                    && (ratio >= 4.0 || ratio <= 0.25)
            });
            let image = img(decoded.image.clone());
            let image = if let Some(ratio) = banner {
                // 横幅按 SVG 视口居中，避免 cover 裁掉两端，或短边对齐设备像素后消失。
                let pixel = px(1.0 / window.scale_factor());
                image
                    .w(relative(ratio.min(1.0)))
                    .h(relative(ratio.recip().min(1.0)))
                    .min_w(pixel)
                    .min_h(pixel)
                    .object_fit(ObjectFit::Fill)
            } else {
                image.size_full().object_fit(self.fit)
            };
            image
                .rounded(inner_radius)
                .with_fallback(move || {
                    render_initials_tile(
                        fb_initials.clone(),
                        badge_bg,
                        badge_text_color,
                        badge_font,
                        inner_radius,
                    )
                })
                .into_any_element()
        } else if !is_badge_forced {
            if let Some(builtin) = self.builtin_icon {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(builtin)
                            .size(self.size * 0.56)
                            .text_color(icon_text_color),
                    )
                    .into_any_element()
            } else {
                render_initials_tile(
                    initials,
                    badge_bg,
                    badge_text_color,
                    badge_font,
                    inner_radius,
                )
            }
        } else {
            render_initials_tile(
                initials,
                badge_bg,
                badge_text_color,
                badge_font,
                inner_radius,
            )
        };

        div()
            .debug_selector(|| {
                let kind = if has_image { "image" } else { "fallback" };
                format!(
                    "app-icon-{kind}-{}",
                    self.app_id.as_deref().unwrap_or_default()
                )
            })
            .size(self.size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(outer_radius)
            .when_some(plate, |this, color| this.bg(color))
            .when_some(self.inset_padding, |this, pad| this.p(pad))
            .child(content)
    }
}

/// 统一应用图标外框尺寸档位（`Sm` 28px / `Md` 36px / `Lg` 48px）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppIconFrameSize {
    Sm,
    #[default]
    Md,
    Lg,
}

impl AppIconFrameSize {
    pub const fn frame_px(self) -> f32 {
        match self {
            Self::Sm => 28.0,
            Self::Md => 36.0,
            Self::Lg => 48.0,
        }
    }

    pub const fn inset_px(self) -> f32 {
        match self {
            Self::Sm => 2.0,
            Self::Md => 3.0,
            Self::Lg => 4.0,
        }
    }

    pub const fn badge_font_px(self) -> f32 {
        match self {
            Self::Sm => 11.0,
            Self::Md => 14.0,
            Self::Lg => 19.0,
        }
    }
}

type ClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 全站统一应用图标外框：中性底色与 1px 描边，内容通过光学安全留白内缩居中。
#[derive(IntoElement)]
pub struct AppIconFrame {
    id: Option<ElementId>,
    name: SharedString,
    app_id: Option<String>,
    local_path: Option<PathBuf>,
    override_path: Option<PathBuf>,
    force_badge: bool,
    remote_url_hint: Option<SharedString>,
    icon_store: Option<Entity<IconStore>>,
    icon_bg: Option<SharedString>,
    size: AppIconFrameSize,
    selected: bool,
    title: Option<SharedString>,
    on_click: Option<ClickCallback>,
}

impl AppIconFrame {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            name: name.into(),
            app_id: None,
            local_path: None,
            override_path: None,
            force_badge: false,
            remote_url_hint: None,
            icon_store: None,
            icon_bg: None,
            size: AppIconFrameSize::Md,
            selected: false,
            title: None,
            on_click: None,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    pub fn local_path(mut self, path: Option<PathBuf>) -> Self {
        self.local_path = path.filter(|p| is_local_image_path(p));
        self
    }

    /// 按图标字段原文接线：`http(s)` 链接作为远端提示，其余非空值作为本地路径候选（非法路径被丢弃）。
    pub fn icon_source(self, raw: &str) -> Self {
        let raw = raw.trim();
        if raw.is_empty() {
            self
        } else if is_remote_http_url(raw) {
            self.remote_url_hint(raw.to_string())
        } else {
            self.local_path(Some(PathBuf::from(raw)))
        }
    }

    pub fn override_path(mut self, path: Option<PathBuf>) -> Self {
        self.override_path = path.filter(|p| is_local_image_path(p));
        self
    }

    pub fn force_badge(mut self, force: bool) -> Self {
        self.force_badge = force;
        self
    }

    pub fn icon_store(mut self, store: Entity<IconStore>) -> Self {
        self.icon_store = Some(store);
        self
    }

    pub fn remote_url_hint(mut self, url: impl Into<SharedString>) -> Self {
        let u: SharedString = url.into();
        if is_remote_http_url(&u) {
            self.remote_url_hint = Some(u);
        }
        self
    }

    /// 透传目录 `icon_bg` 字段以保持调用接口兼容（渲染时遵循 D4 去彩规范使用中性底色）。
    pub fn icon_bg(mut self, icon_bg: impl Into<SharedString>) -> Self {
        let bg: SharedString = icon_bg.into();
        self.icon_bg = (!bg.trim().is_empty()).then_some(bg);
        self
    }

    pub fn size(mut self, size: AppIconFrameSize) -> Self {
        self.size = size;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for AppIconFrame {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let locale = Locale::current(cx);

        let frame_px = theme.space(self.size.frame_px());
        let radius = match self.size {
            AppIconFrameSize::Sm => theme.radii.sm,
            AppIconFrameSize::Md | AppIconFrameSize::Lg => theme.radii.lg,
        };
        let border_color = if self.selected {
            palette.border_highlight
        } else {
            palette.border_subtle
        };

        let mut icon = AppIcon::new(self.name.clone())
            .size(frame_px)
            .fit(ObjectFit::Contain)
            .inset_padding(theme.space(self.size.inset_px()))
            .radius(radius)
            .badge_font_size(px(self.size.badge_font_px()
                * theme.ui_scale.factor()
                * theme.font_scale.factor()))
            .force_badge(self.force_badge);
        if let Some(app_id) = self.app_id {
            icon = icon.app_id(app_id);
        }
        if let Some(p) = self.local_path {
            icon = icon.local_path(p);
        }
        if let Some(p) = self.override_path {
            icon = icon.override_path(Some(p));
        }
        if let Some(store) = self.icon_store {
            icon = icon.icon_store(store);
        }
        if let Some(url) = self.remote_url_hint {
            icon = icon.remote_url_hint(url);
        }
        if let Some(bg) = &self.icon_bg {
            icon = icon.icon_bg(bg);
        }

        let clickable = self.on_click.is_some();
        let tooltip_label: Option<SharedString> = self.title.map(|action| {
            t_args(
                locale,
                "app.icon_action_label",
                &[("name", self.name.as_ref()), ("action", action.as_ref())],
            )
            .into()
        });

        if clickable || tooltip_label.is_some() {
            let id = self
                .id
                .unwrap_or_else(|| ElementId::Name(format!("app-icon-frame-{}", self.name).into()));
            div()
                .id(id)
                .size(frame_px)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius)
                .bg(palette.bg_input)
                .border_1()
                .border_color(border_color)
                .overflow_hidden()
                .when(clickable, |this| {
                    this.cursor_pointer()
                        .hover(|s| s.border_color(palette.border_highlight))
                })
                .when_some(self.on_click, |this, handler| {
                    this.on_click(move |ev, window, cx| (handler)(ev, window, cx))
                })
                .when_some(tooltip_label, |this, tip| {
                    this.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .child(icon)
                .into_any_element()
        } else {
            div()
                .size(frame_px)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius)
                .bg(palette.bg_input)
                .border_1()
                .border_color(border_color)
                .overflow_hidden()
                .child(icon)
                .into_any_element()
        }
    }
}

/// 开发者头像原语：仅通过 [`AssetImageCache`] 本地路径渲染，缺失或失效时回退首字母圆形徽章。
#[derive(IntoElement)]
pub struct CachedAvatar {
    login: SharedString,
    src_url: Option<SharedString>,
    local_path: Option<PathBuf>,
    asset_cache: Option<Entity<AssetImageCache>>,
    app_id: Option<String>,
    size: Pixels,
    dimmed: bool,
}

impl CachedAvatar {
    pub fn new(login: impl Into<SharedString>, size: Pixels) -> Self {
        Self {
            login: login.into(),
            src_url: None,
            local_path: None,
            asset_cache: None,
            app_id: None,
            size,
            dimmed: false,
        }
    }

    pub fn src_url(mut self, url: impl Into<SharedString>) -> Self {
        let u: SharedString = url.into();
        if !u.trim().is_empty() {
            self.src_url = Some(u);
        }
        self
    }

    pub fn maybe_src_url(mut self, url: Option<&str>) -> Self {
        if let Some(u) = url.map(str::trim).filter(|u| !u.is_empty()) {
            self.src_url = Some(u.to_string().into());
        }
        self
    }

    pub fn local_path(mut self, path: Option<PathBuf>) -> Self {
        self.local_path = path.filter(|p| is_local_image_path(p));
        self
    }

    pub fn asset_cache(mut self, cache: Entity<AssetImageCache>) -> Self {
        self.asset_cache = Some(cache);
        self
    }

    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

fn render_avatar_fallback(
    letter: SharedString,
    size: Pixels,
    bg: Hsla,
    border: Hsla,
    text_color: Hsla,
) -> AnyElement {
    let font_px = px((f32::from(size) * 0.46).max(9.0));
    div()
        .size(size)
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(text_color)
        .text_size(font_px)
        .font_weight(FONT_WEIGHT_SEMIBOLD)
        .line_height(relative(1.0))
        .child(letter)
        .into_any_element()
}

impl RenderOnce for CachedAvatar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let bg = palette.bg_hover;
        let border = palette.border_subtle;
        let text_color = palette.text_secondary;

        let letter: SharedString = self
            .login
            .trim()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string())
            .into();

        let cache_ref = self
            .asset_cache
            .clone()
            .or_else(|| AssetImageCache::try_global(cx));

        let cached_path = self.local_path.clone().or_else(|| {
            let url = self.src_url.as_ref()?;
            if let Some(cache) = &cache_ref {
                let cache = cache.read(cx);
                cache.track(url.as_ref(), window);
                cache.peek_cached(url.as_ref())
            } else if !is_remote_http_url(url.as_ref()) {
                let p = PathBuf::from(url.as_ref());
                is_local_image_path(&p).then_some(p)
            } else {
                None
            }
        });

        let has_core = YeziGlobal::try_global(cx).is_some();
        let should_fetch_asset = match (&cache_ref, &self.src_url) {
            (Some(cache), Some(url)) if has_core => {
                cache.read(cx).should_request_cached(url.as_ref())
            }
            _ => false,
        };

        let valid_path = match cached_path {
            Some(path) => crate::stores::local_image::asset_image(
                &path,
                cache_ref.as_ref(),
                self.src_url.as_deref(),
                self.app_id.as_deref(),
                window,
                cx,
            ),
            None => {
                if should_fetch_asset {
                    if let (Some(cache), Some(url)) = (cache_ref.clone(), self.src_url.clone()) {
                        let app_id = self.app_id.clone();
                        cx.defer(move |cx| {
                            cache.update(cx, |c, cx| {
                                c.ensure_cached(url.as_ref(), app_id.as_deref(), cx);
                            });
                        });
                    }
                }
                None
            }
        };

        let inner = if let Some(path) = valid_path {
            let fb_letter = letter.clone();
            let size = self.size;
            img(path)
                .size(self.size)
                .flex_shrink_0()
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .when(self.dimmed, |this| this.grayscale(true))
                .with_fallback(move || {
                    render_avatar_fallback(fb_letter.clone(), size, bg, border, text_color)
                })
                .into_any_element()
        } else {
            render_avatar_fallback(letter, self.size, bg, border, text_color)
        };

        div()
            .size(self.size)
            .flex_shrink_0()
            .when(self.dimmed, |this| this.opacity(0.65))
            .child(inner)
    }
}

#[cfg(test)]
mod contrast_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, ThemePreference};
    use gpui::{size, AppContext as _, Context, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::fs;

    #[test]
    fn get_initials_handles_empty_words_camel_case_and_short_names() {
        assert_eq!(get_initials(""), "?");
        assert_eq!(get_initials("  --  "), "?");
        assert_eq!(get_initials("Visual Studio Code"), "VS");
        assert_eq!(get_initials("RustDesk"), "RD");
        assert_eq!(get_initials("LocalSend"), "LS");
        assert_eq!(get_initials("abc"), "AB");
        assert_eq!(get_initials("A"), "A");
    }

    #[test]
    fn parse_icon_bg_reads_gradient_stops_and_hex_and_rejects_garbage() {
        let (start, end) = parse_icon_bg("linear-gradient(135deg, #e11d48, #be123c)").unwrap();
        let rgba = Rgba::from(start);
        assert!((rgba.r - 225.0 / 255.0).abs() < 0.01);
        assert!((rgba.g - 29.0 / 255.0).abs() < 0.01);
        assert!((rgba.b - 72.0 / 255.0).abs() < 0.01);
        assert_ne!(start, end);
        let (a, b) = parse_icon_bg("#fff").unwrap();
        assert_eq!(a, b);
        assert!(a.l > 0.99);
        assert!(parse_icon_bg("g").is_none());
        assert!(parse_icon_bg("").is_none());
        assert!(parse_icon_bg("#12345").is_none());
    }

    #[test]
    fn resolve_active_local_path_prioritizes_override_then_store_then_prop_and_rejects_urls() {
        let url = PathBuf::from("https://example.com/bad.png");
        let ov = PathBuf::from("/tmp/override.png");
        let st = PathBuf::from("/tmp/store.png");
        let pr = PathBuf::from("/tmp/prop.png");

        assert_eq!(
            resolve_active_local_path(Some(&ov), Some(&st), Some(&pr)),
            Some(ov.clone())
        );
        assert_eq!(
            resolve_active_local_path(None, Some(&st), Some(&pr)),
            Some(st.clone())
        );
        assert_eq!(
            resolve_active_local_path(Some(&url), Some(&st), Some(&pr)),
            Some(st)
        );
        assert_eq!(
            resolve_active_local_path(Some(&url), None, Some(&url)),
            None
        );
    }

    #[gpui::test]
    fn app_icon_and_cached_avatar_render_local_paths_and_fallback_cleanly(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let png_path = dir.path().join("valid.png");
        // 1x1 transparent PNG
        let png_bytes: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        fs::write(&png_path, png_bytes).unwrap();

        let (store, cache) = cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            theme::set_theme_preference(ThemePreference::Light, None, cx);
            (
                cx.new(|_| IconStore::new()),
                cx.new(|_| AssetImageCache::new()),
            )
        });

        struct IconHarness {
            png_path: PathBuf,
            store: Entity<IconStore>,
            cache: Entity<AssetImageCache>,
        }
        impl Render for IconHarness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .flex()
                    .gap(px(8.0))
                    // Valid local file path
                    .child(
                        AppIconFrame::new("RustDesk")
                            .app_id("rustdesk/rustdesk")
                            .local_path(Some(self.png_path.clone()))
                            .icon_store(self.store.clone())
                            .size(AppIconFrameSize::Md),
                    )
                    // Missing/remote-only falls back to initials badge cleanly
                    .child(
                        AppIcon::new("LocalSend")
                            .app_id("localsend/localsend")
                            .remote_url_hint("https://example.com/icon.png")
                            .icon_store(self.store.clone())
                            .size(px(36.0)),
                    )
                    // Builtin SVG icon
                    .child(
                        AppIcon::new("Package")
                            .builtin_icon(YeziIcon::Package)
                            .size(px(28.0)),
                    )
                    // CachedAvatar local & fallback & dimmed
                    .child(
                        CachedAvatar::new("octocat", px(28.0))
                            .local_path(Some(self.png_path.clone()))
                            .asset_cache(self.cache.clone()),
                    )
                    .child(
                        CachedAvatar::new("zeta", px(28.0))
                            .src_url("https://avatars.githubusercontent.com/u/1")
                            .asset_cache(self.cache.clone())
                            .dimmed(true),
                    )
            }
        }

        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), move |window, cx| {
                let view = cx.new(|_| IconHarness {
                    png_path,
                    store,
                    cache,
                });
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap()
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(320.0), px(240.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        crate::frame_trace::enable_for_test();
        for _ in 0..10 {
            vcx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            });
            vcx.run_until_parked();
        }
        assert_eq!(crate::frame_trace::value("image.background_read"), 0);
    }
}

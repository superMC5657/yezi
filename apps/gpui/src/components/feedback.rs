//! 五态通知与操作反馈原语（规范：`docs/guides/notifications.md`）。
//!
//! 统一覆盖：
//! - 全局 Toast：`ToastStore` + `ToastLayer`（3800/3800/4500/5000ms、手动关闭、同类去重）
//! - 行内反馈：`FeedbackState` + `InlineNotice`（`success`/`info` 自动消失，`warning`/`error` 持久保留）
//! - 状态横幅：`StatusBanner`（持久降级/离线/限流提示 + 右侧操作按钮）
//! - 控件自身态：`InlineConfirmButton`（原地二次确认，超时或失焦/外部点击自动复位）

use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::theme::motion::{self, EnterExt as _, ENTER_LAYER};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, percentage, prelude::FluentBuilder as _, px, relative, AnimationExt as _, AnyElement, App,
    AsyncApp, ClickEvent, Context, ElementId, Entity, Global, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _, Task,
    Transformation, WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::spinner::Spinner;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// The existing error label is a focus stop and the scope of the platform's
/// Copy command; the rest of the row/modal retains its normal shortcuts.
pub(crate) fn copyable_diagnostic(
    label: gpui::Stateful<gpui::Div>,
    text: String,
) -> gpui::Stateful<gpui::Div> {
    use gpui::StatefulInteractiveElement as _;
    label
        .key_context("YeziInstallerDiagnostic")
        .debug_selector(|| "installer-focused-diagnostic".into())
        .role(gpui::Role::Alert)
        .aria_label(text.clone())
        .tab_index(0)
        .focus_visible(|s| s.underline())
        .on_action(move |_: &gpui_component::input::Copy, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
            cx.stop_propagation();
        })
}

/// `Toast` 四档自动消失时长（毫秒，对应 `docs/guides/notifications.md`）。
pub const TOAST_DURATION_INFO_MS: u64 = 3800;
pub const TOAST_DURATION_SUCCESS_MS: u64 = 3800;
pub const TOAST_DURATION_WARNING_MS: u64 = 4500;
pub const TOAST_DURATION_ERROR_MS: u64 = 5000;
/// 队列最多保留最近 3 条（界面仅展示最新一条）。
pub const TOAST_MAX_QUEUE: usize = 3;

/// 行内反馈 `success`/`info` 默认自动清空毫秒数（`warning`/`error` 持久保留）。
pub const INLINE_SUCCESS_DURATION_MS: u64 = 4000;
pub const INLINE_INFO_DURATION_MS: u64 = 4000;

/// 原地二次确认按钮默认超时复位毫秒数。
pub const INLINE_CONFIRM_TIMEOUT_MS: u64 = 4000;

/// 返回各 `NoticeTone` 对应的 Toast 自动消失时长。
pub const fn toast_duration(tone: NoticeTone) -> Duration {
    let ms = match tone {
        NoticeTone::Info => TOAST_DURATION_INFO_MS,
        NoticeTone::Success => TOAST_DURATION_SUCCESS_MS,
        NoticeTone::Warning => TOAST_DURATION_WARNING_MS,
        NoticeTone::Error => TOAST_DURATION_ERROR_MS,
    };
    Duration::from_millis(ms)
}

/// 根据 `NoticeTone` 返回对应的标准语义图标。
pub const fn notice_icon_for_tone(tone: NoticeTone) -> YeziIcon {
    match tone {
        NoticeTone::Info => YeziIcon::Info,
        NoticeTone::Success => YeziIcon::CheckCircle2,
        NoticeTone::Warning => YeziIcon::AlertTriangle,
        NoticeTone::Error => YeziIcon::AlertCircle,
    }
}

/// 语义通知图标元素。
#[derive(IntoElement)]
pub struct NoticeIcon {
    tone: NoticeTone,
    size: f32,
}

impl NoticeIcon {
    pub fn new(tone: NoticeTone) -> Self {
        Self { tone, size: 13.0 }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for NoticeIcon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = &YeziTheme::global(cx).palette;
        let colors = self.tone.colors(palette);
        Icon::new(notice_icon_for_tone(self.tone))
            .size(px(self.size))
            .text_color(colors.icon)
    }
}

/// 单条全局 Toast 消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastMessage {
    pub id: u64,
    pub text: SharedString,
    pub tone: NoticeTone,
}

#[derive(Clone)]
struct GlobalToastStore(Entity<ToastStore>);

impl Global for GlobalToastStore {}

/// 全局 Toast 队列状态管理（GPUI `Entity`）：
/// 严格执行 3800/3800/4500/5000ms 自动消失、同类消息去重与手动关闭。
pub struct ToastStore {
    next_id: u64,
    toasts: Vec<ToastMessage>,
    timers: HashMap<u64, Task<()>>,
}

impl Default for ToastStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastStore {
    pub fn new() -> Self {
        Self {
            next_id: 0,
            toasts: Vec::new(),
            timers: HashMap::new(),
        }
    }

    pub fn install_global(cx: &mut App, store: Entity<Self>) {
        cx.set_global(GlobalToastStore(store));
    }

    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalToastStore>().map(|g| g.0.clone())
    }

    /// 当前队列中的全部 Toast（按时间从旧到新）。
    pub fn toasts(&self) -> &[ToastMessage] {
        &self.toasts
    }

    /// 右下角最多同时展示最新一条 Toast。
    pub fn current(&self) -> Option<&ToastMessage> {
        self.toasts.last()
    }

    /// 投递一条 Toast；若存在同 `tone` 同 `text` 的未关闭通知则去重刷新计时器，防止刷屏。
    pub fn show(
        &mut self,
        text: impl Into<SharedString>,
        tone: NoticeTone,
        cx: &mut Context<Self>,
    ) -> u64 {
        let text: SharedString = text.into();

        // 同类去重：移除旧记录并撤销旧计时器，重新入队到最新槽位并重置超时。
        let mut duplicate_ids = Vec::new();
        self.toasts.retain(|t| {
            let is_dup = t.tone == tone && t.text == text;
            if is_dup {
                duplicate_ids.push(t.id);
            }
            !is_dup
        });
        for old_id in duplicate_ids {
            self.timers.remove(&old_id);
        }

        while self.toasts.len() >= TOAST_MAX_QUEUE {
            let evicted = self.toasts.remove(0);
            self.timers.remove(&evicted.id);
        }

        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        self.toasts.push(ToastMessage { id, text, tone });

        let duration = toast_duration(tone);
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(duration).await;
            crate::frame_trace::count("wake.toast");
            let _ = this.update(cx, |store, cx| {
                store.dismiss(id, cx);
            });
        });
        self.timers.insert(id, task);
        cx.notify();
        id
    }

    pub fn show_info(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) -> u64 {
        self.show(text, NoticeTone::Info, cx)
    }

    pub fn show_success(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) -> u64 {
        self.show(text, NoticeTone::Success, cx)
    }

    pub fn show_warning(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) -> u64 {
        self.show(text, NoticeTone::Warning, cx)
    }

    pub fn show_error(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) -> u64 {
        self.show(text, NoticeTone::Error, cx)
    }

    /// 手动或超时关闭指定 Toast 并清理对应定时器。
    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        self.timers.remove(&id);
        let before = self.toasts.len();
        self.toasts.retain(|t| t.id != id);
        let removed = self.toasts.len() != before;
        if removed {
            cx.notify();
        }
        removed
    }

    /// 清空全部 Toast。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.toasts.is_empty() && self.timers.is_empty() {
            return;
        }
        self.timers.clear();
        self.toasts.clear();
        cx.notify();
    }
}

/// 右下角全局 Toast 浮层（正文恒用 `text_primary`，左侧 20px 语义图标徽章着色，右侧支持手动关闭）。
pub struct ToastLayer {
    store: Entity<ToastStore>,
    _subscription: gpui::Subscription,
    pressed: Option<u64>,
}

impl ToastLayer {
    pub fn new(store: Entity<ToastStore>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&store, |_, _, cx| {
            crate::frame_trace::count("observe.toast");
            cx.notify();
        });
        Self {
            store,
            _subscription: subscription,
            pressed: None,
        }
    }
}

impl gpui::Render for ToastLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.toast");
        let Some(toast) = self.store.read(cx).current().cloned() else {
            return div().into_any_element();
        };

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let colors = toast.tone.colors(palette);
        let locale = Locale::current(cx);
        let close_label: SharedString = t(locale, "common.close_notice").into();
        let store = self.store.clone();
        let toast_id = toast.id;

        div()
            .absolute()
            .bottom(px(24.0))
            .right(px(24.0))
            .max_w(px(420.0))
            .min_w(px(280.0))
            .child(
                h_flex()
                    .id(("yezi-toast", toast_id))
                    .occlude()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(palette.bg_card)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .rounded(theme.radii.lg)
                    .shadow_lg()
                    .child(
                        div()
                            .size(px(20.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .bg(colors.background)
                            .child(NoticeIcon::new(toast.tone).size(12.0)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(palette.text_primary)
                            .text_size(px(12.5
                                * theme.ui_scale.factor()
                                * theme.font_scale.factor()))
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .line_height(relative(1.45))
                            .child(toast.text),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::new(("yezi-toast-close", toast_id))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .p(px(2.0))
                                    .rounded(theme.radii.xs)
                                    .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                                    .tooltip(close_label)
                                    .on_click(move |_, _, cx| {
                                        store.update(cx, |s, cx| {
                                            s.dismiss(toast_id, cx);
                                        });
                                    }),
                            )
                            // GPUI 的 on_click 在按下和抬起时都刷新整个窗口。鼠标只更新本层，
                            // 保留 Button 的键盘激活、提示和悬停样式。
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            window.prevent_default();
                                            cx.stop_propagation();
                                            this.pressed = Some(toast_id);
                                        }),
                                    )
                                    .on_mouse_up_out(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, _| {
                                            this.pressed = None;
                                        }),
                                    )
                                    .on_mouse_up(
                                        gpui::MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if this.pressed.take() == Some(toast_id) {
                                                this.store.update(cx, |store, cx| {
                                                    store.dismiss(toast_id, cx)
                                                });
                                            }
                                        }),
                                    ),
                            ),
                    )
                    .slide_in(("yezi-toast-enter", toast_id), ENTER_LAYER, px(8.0)),
            )
            .into_any_element()
    }
}

/// 单条行内反馈条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackEntry {
    pub text: SharedString,
    pub tone: NoticeTone,
}

/// 行内反馈状态机（GPUI `Entity`）：`success`/`info` 到期自动清空，`warning`/`error` 持久保留。
pub struct FeedbackState {
    feedback: Option<FeedbackEntry>,
    success_duration: Duration,
    info_duration: Duration,
    timer: Option<Task<()>>,
}

impl Default for FeedbackState {
    fn default() -> Self {
        Self::new()
    }
}

impl FeedbackState {
    pub fn new() -> Self {
        Self::with_durations(
            Duration::from_millis(INLINE_SUCCESS_DURATION_MS),
            Duration::from_millis(INLINE_INFO_DURATION_MS),
        )
    }

    pub fn with_durations(success_duration: Duration, info_duration: Duration) -> Self {
        Self {
            feedback: None,
            success_duration,
            info_duration,
            timer: None,
        }
    }

    pub fn feedback(&self) -> Option<&FeedbackEntry> {
        self.feedback.as_ref()
    }

    pub fn text(&self) -> Option<&SharedString> {
        self.feedback.as_ref().map(|e| &e.text)
    }

    pub fn tone(&self) -> NoticeTone {
        self.feedback
            .as_ref()
            .map(|e| e.tone)
            .unwrap_or(NoticeTone::Info)
    }

    pub fn is_error(&self) -> bool {
        self.feedback
            .as_ref()
            .is_some_and(|e| e.tone == NoticeTone::Error)
    }

    /// 显示一条行内反馈；`Warning`/`Error` 持久保留，仅 `Success`/`Info` 启动自动消失定时器。
    pub fn show(
        &mut self,
        text: impl Into<SharedString>,
        tone: NoticeTone,
        cx: &mut Context<Self>,
    ) {
        self.timer = None;
        self.feedback = Some(FeedbackEntry {
            text: text.into(),
            tone,
        });
        cx.notify();

        let duration = match tone {
            NoticeTone::Success => self.success_duration,
            NoticeTone::Info => self.info_duration,
            NoticeTone::Warning | NoticeTone::Error => return,
        };
        if duration.is_zero() {
            return;
        }
        self.timer = Some(
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(duration).await;
                let _ = this.update(cx, |state, cx| {
                    state.clear(cx);
                });
            }),
        );
    }

    pub fn show_success(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(text, NoticeTone::Success, cx);
    }

    pub fn show_info(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(text, NoticeTone::Info, cx);
    }

    pub fn show_warning(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(text, NoticeTone::Warning, cx);
    }

    pub fn show_error(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(text, NoticeTone::Error, cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        if self.feedback.take().is_some() {
            cx.notify();
        }
    }
}

/// `InlineNotice` 外观变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineNoticeVariant {
    #[default]
    Text,
    Badge,
}

/// `InlineNotice` 字号档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineNoticeSize {
    #[default]
    Sm,
    Xs,
}

/// 行内状态与结果反馈原语（支持右侧附带 action 控件）。
#[derive(IntoElement)]
pub struct InlineNotice {
    tone: NoticeTone,
    text: SharedString,
    variant: InlineNoticeVariant,
    size: InlineNoticeSize,
    show_icon: bool,
    custom_icon: Option<YeziIcon>,
    action: Option<AnyElement>,
}

impl InlineNotice {
    pub fn new(tone: NoticeTone, text: impl Into<SharedString>) -> Self {
        Self {
            tone,
            text: text.into(),
            variant: InlineNoticeVariant::Text,
            size: InlineNoticeSize::Sm,
            show_icon: true,
            custom_icon: None,
            action: None,
        }
    }

    pub fn variant(mut self, variant: InlineNoticeVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: InlineNoticeSize) -> Self {
        self.size = size;
        self
    }

    pub fn show_icon(mut self, show: bool) -> Self {
        self.show_icon = show;
        self
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.custom_icon = Some(icon);
        self.show_icon = true;
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for InlineNotice {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let colors = self.tone.colors(palette);
        let icon_size = match self.size {
            InlineNoticeSize::Xs => 12.0,
            InlineNoticeSize::Sm => 13.0,
        };
        let font_size = match self.size {
            InlineNoticeSize::Xs => theme.typography.xs,
            InlineNoticeSize::Sm => theme.typography.sm,
        };

        h_flex()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .text_size(font_size)
            .line_height(relative(1.4))
            .text_color(colors.text)
            .when(self.variant == InlineNoticeVariant::Badge, |this| {
                this.px(px(8.0))
                    .py(px(2.0))
                    .rounded(theme.radii.xs)
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .text_size(theme.typography.xs)
                    .whitespace_nowrap()
                    .font_weight(FONT_WEIGHT_MEDIUM)
            })
            .when(self.show_icon, |this| {
                let icon = match self.custom_icon {
                    Some(custom) => Icon::new(custom)
                        .size(px(icon_size))
                        .text_color(colors.icon)
                        .into_any_element(),
                    None => NoticeIcon::new(self.tone)
                        .size(icon_size)
                        .into_any_element(),
                };
                this.child(div().flex_shrink_0().flex().items_center().child(icon))
            })
            .child(div().min_w_0().child(self.text))
            .when_some(self.action, |this, action| {
                this.child(div().flex_shrink_0().child(action))
            })
    }
}

/// 页面或卡片内持久状态横幅原语（语义底色 + 细描边 + 右侧操作区）。
#[derive(IntoElement)]
pub struct StatusBanner {
    tone: NoticeTone,
    text: SharedString,
    show_icon: bool,
    custom_icon: Option<YeziIcon>,
    actions: Vec<AnyElement>,
}

impl StatusBanner {
    pub fn new(tone: NoticeTone, text: impl Into<SharedString>) -> Self {
        Self {
            tone,
            text: text.into(),
            show_icon: true,
            custom_icon: None,
            actions: Vec::new(),
        }
    }

    pub fn show_icon(mut self, show: bool) -> Self {
        self.show_icon = show;
        self
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.custom_icon = Some(icon);
        self.show_icon = true;
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }

    pub fn actions<I>(mut self, actions: impl IntoIterator<Item = I>) -> Self
    where
        I: IntoElement,
    {
        for action in actions {
            self.actions.push(action.into_any_element());
        }
        self
    }
}

impl RenderOnce for StatusBanner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let colors = self.tone.banner_colors(palette);

        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(theme.radii.md)
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .text_size(theme.typography.sm)
            .line_height(relative(1.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.show_icon, |this| {
                        let icon = match self.custom_icon {
                            Some(custom) => Icon::new(custom)
                                .size(px(14.0))
                                .text_color(colors.icon)
                                .into_any_element(),
                            None => NoticeIcon::new(self.tone).size(14.0).into_any_element(),
                        };
                        this.child(div().flex_shrink_0().flex().items_center().child(icon))
                    })
                    .child(div().min_w_0().text_color(colors.text).child(self.text)),
            )
            .when(!self.actions.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .children(self.actions),
                )
            })
    }
}

/// 原地二次确认按钮状态（支持超时与失焦/外部点击自动复位）。
pub struct InlineConfirmState {
    confirming: bool,
    timeout: Duration,
    timer: Option<Task<()>>,
}

impl Default for InlineConfirmState {
    fn default() -> Self {
        Self::new(Duration::from_millis(INLINE_CONFIRM_TIMEOUT_MS))
    }
}

impl InlineConfirmState {
    pub fn new(timeout: Duration) -> Self {
        Self {
            confirming: false,
            timeout,
            timer: None,
        }
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// 首次点击进入确认态并启动超时自动复位定时器。
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        self.confirming = true;
        cx.notify();

        if self.timeout.is_zero() {
            return;
        }
        let delay = self.timeout;
        self.timer = Some(
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |state, cx| {
                    state.reset(cx);
                });
            }),
        );
    }

    /// 取消、失焦或确认完成后复位到初始态。
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        if self.confirming {
            self.confirming = false;
            cx.notify();
        }
    }
}

/// 二次确认按钮样式变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineConfirmVariant {
    Primary,
    #[default]
    Secondary,
    Warning,
    Danger,
}

fn apply_confirm_variant(button: Button, variant: InlineConfirmVariant) -> Button {
    match variant {
        InlineConfirmVariant::Primary => button.primary(),
        InlineConfirmVariant::Secondary => button.secondary(),
        InlineConfirmVariant::Warning => button.warning(),
        InlineConfirmVariant::Danger => button.danger(),
    }
}

type ConfirmCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 二次确认原地切换态按钮：首次点击切为确认态，超时或点击外部自动复位，避免普通删除弹阻塞弹窗。
#[derive(IntoElement)]
pub struct InlineConfirmButton {
    id: ElementId,
    label: SharedString,
    confirm_text: SharedString,
    icon: Option<YeziIcon>,
    title: Option<SharedString>,
    cancel_title: Option<SharedString>,
    variant: InlineConfirmVariant,
    confirm_variant: InlineConfirmVariant,
    disabled: bool,
    compact: bool,
    outline: bool,
    timeout: Duration,
    on_confirm: ConfirmCallback,
}

impl InlineConfirmButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        confirm_text: impl Into<SharedString>,
        on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            confirm_text: confirm_text.into(),
            icon: None,
            title: None,
            cancel_title: None,
            variant: InlineConfirmVariant::Secondary,
            confirm_variant: InlineConfirmVariant::Danger,
            disabled: false,
            compact: false,
            outline: false,
            timeout: Duration::from_millis(INLINE_CONFIRM_TIMEOUT_MS),
            on_confirm: Rc::new(on_confirm),
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn cancel_title(mut self, title: impl Into<SharedString>) -> Self {
        self.cancel_title = Some(title.into());
        self
    }

    pub fn variant(mut self, variant: InlineConfirmVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn confirm_variant(mut self, variant: InlineConfirmVariant) -> Self {
        self.confirm_variant = variant;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn outline(mut self, outline: bool) -> Self {
        self.outline = outline;
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl RenderOnce for InlineConfirmButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let timeout = self.timeout;
        let state =
            window.use_keyed_state(self.id.clone(), cx, |_, _| InlineConfirmState::new(timeout));
        state.update(cx, |s, _| s.set_timeout(timeout));
        let is_confirming = state.read(cx).is_confirming();

        if is_confirming {
            let locale = Locale::current(cx);
            let cancel_tip: SharedString = self
                .cancel_title
                .unwrap_or_else(|| t(locale, "common.cancel").into());
            let on_confirm = self.on_confirm;
            let state_confirm = state.clone();
            let state_cancel = state.clone();
            let state_outside = state.clone();

            let mut confirm_btn = Button::new(SharedString::from(format!("{}-confirm", self.id)))
                .label(self.confirm_text)
                .small()
                .disabled(self.disabled);
            if self.compact {
                confirm_btn = confirm_btn.compact();
            }
            confirm_btn = apply_confirm_variant(confirm_btn, self.confirm_variant).on_click(
                move |ev, window, cx| {
                    cx.stop_propagation();
                    state_confirm.update(cx, |s, cx| s.reset(cx));
                    on_confirm(ev, window, cx);
                },
            );

            let mut cancel_btn = Button::new(SharedString::from(format!("{}-cancel", self.id)))
                .ghost()
                .small()
                .compact()
                .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                .tooltip(cancel_tip)
                .disabled(self.disabled)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    state_cancel.update(cx, |s, cx| s.reset(cx));
                });
            if self.compact {
                cancel_btn = cancel_btn.compact();
            }

            return h_flex()
                .id(SharedString::from(format!("{}-group", self.id)))
                .items_center()
                .gap(px(4.0))
                .on_mouse_down_out(move |_, _, cx| {
                    state_outside.update(cx, |s, cx| s.reset(cx));
                })
                .child(confirm_btn)
                .child(cancel_btn)
                .into_any_element();
        }

        let state_trigger = state.clone();
        let mut trigger_btn = Button::new(self.id)
            .label(self.label)
            .small()
            .disabled(self.disabled);
        if let Some(icon) = self.icon {
            trigger_btn = trigger_btn.icon(Icon::new(icon).size(px(13.0)));
        }
        if let Some(title) = self.title {
            trigger_btn = trigger_btn.tooltip(title);
        }
        if self.compact {
            trigger_btn = trigger_btn.compact();
        }
        let mut trigger_btn = apply_confirm_variant(trigger_btn, self.variant);
        if self.outline {
            trigger_btn = trigger_btn.outline();
        }
        trigger_btn
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                state_trigger.update(cx, |s, cx| s.begin(cx));
            })
            .into_any_element()
    }
}

/// 辅助占位骨架条（沿用 `bg_hover` 与 `radius_xs`，零硬编码色），整页同步明暗呼吸。
pub fn skeleton_box(width: gpui::Length, height: gpui::Length, cx: &App) -> impl IntoElement {
    let theme = YeziTheme::global(cx);
    v_flex()
        .w(width)
        .h(height)
        .rounded(theme.radii.xs)
        .bg(theme.palette.bg_hover)
        .with_animation("skeleton-pulse", motion::pulse(), |bar, t| {
            bar.opacity(motion::pulse_opacity(t))
        })
}

/// `Button` 图标位使用的加载图标；它只接受 `Icon` 或 `Spinner`，放不下 [`status_icon`]。
pub fn loading_button_icon(size: Pixels) -> Spinner {
    Spinner::new()
        .icon(Icon::new(YeziIcon::LoaderCircle))
        .ease(gpui::linear)
        .with_size(size)
}

/// 状态图标：`LoaderCircle` 持续旋转，其余静止。不指定颜色时继承文字颜色。
pub fn status_icon(icon: YeziIcon, size: Pixels, color: Option<Hsla>) -> AnyElement {
    let glyph = Icon::new(icon)
        .size(size)
        .when_some(color, |glyph, color| glyph.text_color(color));
    if icon != YeziIcon::LoaderCircle {
        return glyph.into_any_element();
    }
    glyph
        .with_animation("status-icon-spin", motion::spin(), |glyph, t| {
            glyph.transform(Transformation::rotate(percentage(t)))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme::{self, ThemePreference};
    use gpui::{size, AppContext as _, Context, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[test]
    fn toast_durations_match_notifications_contract() {
        assert_eq!(
            toast_duration(NoticeTone::Info),
            Duration::from_millis(3800)
        );
        assert_eq!(
            toast_duration(NoticeTone::Success),
            Duration::from_millis(3800)
        );
        assert_eq!(
            toast_duration(NoticeTone::Warning),
            Duration::from_millis(4500)
        );
        assert_eq!(
            toast_duration(NoticeTone::Error),
            Duration::from_millis(5000)
        );
    }

    #[gpui::test]
    fn toast_store_enforces_timeouts_dedupe_and_manual_dismiss(cx: &mut TestAppContext) {
        let store = cx.new(|_| ToastStore::new());

        // Success & Info: 3800ms
        store.update(cx, |s, cx| {
            s.show_success("Saved", cx);
        });
        cx.executor().advance_clock(Duration::from_millis(3799));
        cx.read(|cx| assert_eq!(store.read(cx).toasts().len(), 1));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(store.read(cx).toasts().is_empty()));

        store.update(cx, |s, cx| {
            s.show_info("Synced", cx);
        });
        cx.executor().advance_clock(Duration::from_millis(3799));
        cx.read(|cx| assert_eq!(store.read(cx).toasts().len(), 1));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(store.read(cx).toasts().is_empty()));

        // Warning: 4500ms
        store.update(cx, |s, cx| {
            s.show_warning("High latency", cx);
        });
        cx.executor().advance_clock(Duration::from_millis(4499));
        cx.read(|cx| assert_eq!(store.read(cx).toasts().len(), 1));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(store.read(cx).toasts().is_empty()));

        // Error: 5000ms
        store.update(cx, |s, cx| {
            s.show_error("Network timeout", cx);
        });
        cx.executor().advance_clock(Duration::from_millis(4999));
        cx.read(|cx| assert_eq!(store.read(cx).toasts().len(), 1));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(store.read(cx).toasts().is_empty()));

        // Dedupe same (tone, text) refreshes timer instead of duplicating, and manual dismiss works.
        let id1 = store.update(cx, |s, cx| s.show_info("Duplicate test", cx));
        cx.executor().advance_clock(Duration::from_millis(2000));
        let id2 = store.update(cx, |s, cx| s.show_info("Duplicate test", cx));
        assert_ne!(id1, id2);
        cx.read(|cx| {
            assert_eq!(store.read(cx).toasts().len(), 1);
            assert_eq!(store.read(cx).current().unwrap().id, id2);
        });
        // Original 3800ms mark has passed, but refreshed timer still keeps id2 alive.
        cx.executor().advance_clock(Duration::from_millis(2000));
        cx.read(|cx| assert_eq!(store.read(cx).toasts().len(), 1));

        store.update(cx, |s, cx| {
            assert!(s.dismiss(id2, cx));
        });
        cx.read(|cx| assert!(store.read(cx).toasts().is_empty()));
    }

    #[gpui::test]
    fn feedback_state_auto_clears_success_info_and_persists_warning_error(cx: &mut TestAppContext) {
        let state = cx.new(|_| {
            FeedbackState::with_durations(Duration::from_millis(3000), Duration::from_millis(2500))
        });

        state.update(cx, |s, cx| s.show_success("Saved", cx));
        cx.executor().advance_clock(Duration::from_millis(2999));
        cx.read(|cx| {
            assert_eq!(state.read(cx).text().map(|t| t.as_ref()), Some("Saved"));
        });
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(state.read(cx).feedback().is_none()));

        state.update(cx, |s, cx| s.show_info("Synced", cx));
        cx.executor().advance_clock(Duration::from_millis(2500));
        cx.read(|cx| assert!(state.read(cx).feedback().is_none()));

        // Warning and Error must persist indefinitely until explicitly cleared.
        state.update(cx, |s, cx| s.show_warning("High latency", cx));
        cx.executor().advance_clock(Duration::from_secs(3600));
        cx.read(|cx| {
            let fb = state.read(cx).feedback().expect("warning must persist");
            assert_eq!(fb.tone, NoticeTone::Warning);
            assert_eq!(fb.text.as_ref(), "High latency");
        });

        state.update(cx, |s, cx| s.show_error("Request failed", cx));
        cx.executor().advance_clock(Duration::from_secs(3600));
        cx.read(|cx| {
            let s = state.read(cx);
            assert!(s.is_error());
            assert_eq!(s.text().map(|t| t.as_ref()), Some("Request failed"));
        });

        state.update(cx, |s, cx| s.clear(cx));
        cx.read(|cx| {
            let s = state.read(cx);
            assert!(s.feedback().is_none());
            assert!(!s.is_error());
        });
    }

    #[gpui::test]
    fn inline_confirm_state_resets_on_timeout_and_manual_reset(cx: &mut TestAppContext) {
        let state = cx.new(|_| InlineConfirmState::new(Duration::from_millis(4000)));
        cx.read(|cx| assert!(!state.read(cx).is_confirming()));

        state.update(cx, |s, cx| s.begin(cx));
        cx.read(|cx| assert!(state.read(cx).is_confirming()));
        cx.executor().advance_clock(Duration::from_millis(3999));
        cx.read(|cx| assert!(state.read(cx).is_confirming()));
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.read(|cx| assert!(!state.read(cx).is_confirming()));

        state.update(cx, |s, cx| s.begin(cx));
        cx.read(|cx| assert!(state.read(cx).is_confirming()));
        state.update(cx, |s, cx| s.reset(cx));
        cx.read(|cx| assert!(!state.read(cx).is_confirming()));
    }

    #[gpui::test]
    fn feedback_primitives_render_in_headless_window(cx: &mut TestAppContext) {
        let toast_store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            theme::set_theme_preference(ThemePreference::Dark, None, cx);
            let store = cx.new(|_| ToastStore::new());
            store.update(cx, |s, cx| {
                s.show_success("操作成功", cx);
            });
            store
        });

        struct FeedbackHarness(Entity<ToastLayer>);
        impl Render for FeedbackHarness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .w(px(800.0))
                    .h(px(600.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        InlineNotice::new(NoticeTone::Info, "Info text")
                            .variant(InlineNoticeVariant::Text)
                            .action(Button::new("inline-act").label("Action").xsmall()),
                    )
                    .child(
                        InlineNotice::new(NoticeTone::Error, "Error badge")
                            .variant(InlineNoticeVariant::Badge)
                            .size(InlineNoticeSize::Xs),
                    )
                    .child(
                        StatusBanner::new(NoticeTone::Warning, "Offline mode")
                            .action(Button::new("retry-btn").label("Retry").small()),
                    )
                    .child(InlineConfirmButton::new(
                        "del-confirm",
                        "Delete",
                        "Confirm?",
                        |_, _, _| {},
                    ))
                    .child(self.0.clone())
            }
        }

        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let store = toast_store.clone();
            let layer = cx.new(|cx| ToastLayer::new(store, cx));
            let view = cx.new(|_| FeedbackHarness(layer));

            Root::new(view, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(800.0), px(600.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}

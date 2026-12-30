//! 分段选择器原语（`SegmentedControl`）：支持标准 34px / 紧凑 30px 与 Default / Inset 外观。

use crate::assets::YeziIcon;
use crate::components::{CountLabel, RevealOnFocus as _};
use crate::theme::motion::slide_to;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, AnimationExt as _, App, Bounds, Div,
    ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon};
use std::rc::Rc;

/// 分段控件尺寸档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedSize {
    /// 34px 轨道高度（标准页面切换）。
    #[default]
    Default,
    /// 30px 轨道高度（对齐 30px 搜索框）。
    Compact,
}

/// 分段控件外观变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedVariant {
    /// 描边轨道 + 浮起的选中项。
    #[default]
    Default,
    /// 无描边浅色轨道 + 卡片底色选中项（设置页行内选择）。
    Inset,
}

/// 分段控件选项。
#[derive(Clone)]
pub struct SegmentedOption<T> {
    pub value: T,
    pub label: SharedString,
    pub icon: Option<YeziIcon>,
    pub count: Option<usize>,
    pub title: Option<SharedString>,
    /// 文字后的圆点说明有新内容，名称给悬停提示与读屏软件。
    pub dot: Option<SharedString>,
    pub disabled: bool,
}

impl<T> SegmentedOption<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
            count: None,
            title: None,
            dot: None,
            disabled: false,
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn dot(mut self, meaning: impl Into<Option<SharedString>>) -> Self {
        self.dot = meaning.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// 选中滑块的跨帧记录。滑块要在布局前就知道目标位置，因此用上一帧量到的各项位置。
#[derive(Default)]
struct SegmentTrack {
    /// 各项相对首项左沿的偏移与宽度；首帧绘制前为空。
    spans: Vec<(Pixels, Pixels)>,
    /// 上一帧的选中项，滑块首次出现时从这里出发。
    active: Option<usize>,
}

impl SegmentTrack {
    /// 记录量到的各项位置；返回是否替换了旧值（忽略不足 1px 的取整误差）。
    fn measure(&mut self, items: &[Bounds<Pixels>]) -> bool {
        let Some(first) = items.first().map(|item| item.left()) else {
            return false;
        };
        let spans: Vec<_> = items
            .iter()
            .map(|item| (item.left() - first, item.size.width))
            .collect();
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.0);
        if self.spans.len() == spans.len()
            && self
                .spans
                .iter()
                .zip(&spans)
                .all(|(old, new)| near(old.0, new.0) && near(old.1, new.1))
        {
            return false;
        }
        let replaced = !self.spans.is_empty();
        self.spans = spans;
        replaced
    }
}

type SegmentedChangeCallback<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// 分段切换控件。
#[derive(IntoElement)]
pub struct SegmentedControl<T: PartialEq + Clone + 'static> {
    id: ElementId,
    value: T,
    options: Vec<SegmentedOption<T>>,
    size: SegmentedSize,
    variant: SegmentedVariant,
    on_change: SegmentedChangeCallback<T>,
}

impl<T: PartialEq + Clone + 'static> SegmentedControl<T> {
    pub fn new(
        id: impl Into<ElementId>,
        value: T,
        options: Vec<SegmentedOption<T>>,
        on_change: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            value,
            options,
            size: SegmentedSize::Default,
            variant: SegmentedVariant::Default,
            on_change: Rc::new(on_change),
        }
    }

    pub fn size(mut self, size: SegmentedSize) -> Self {
        self.size = size;
        self
    }

    pub fn variant(mut self, variant: SegmentedVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl<T: PartialEq + Clone + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let active_ix = self.options.iter().position(|opt| opt.value == self.value);
        let track = window.use_keyed_state(
            SharedString::from(format!("{}-track", self.id)),
            cx,
            |_, _| SegmentTrack::default(),
        );
        // 滑块的目标与出发位置；尚未量到各项位置时为空，由选中项自己画底色。
        let thumb = track.update(cx, |track, _| {
            let previous = std::mem::replace(&mut track.active, active_ix);
            if track.spans.len() != self.options.len() {
                return None;
            }
            let target = track.spans[active_ix?];
            let from = previous.and_then(|ix| track.spans.get(ix).copied());
            Some((target, from.unwrap_or(target)))
        });
        let has_thumb = thumb.is_some();

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let is_inset = self.variant == SegmentedVariant::Inset;
        let track_pad = if is_inset {
            px(4.0)
        } else {
            match self.size {
                SegmentedSize::Default => px(3.0),
                SegmentedSize::Compact => px(2.0),
            }
        };
        let (item_h, item_px) = match self.size {
            SegmentedSize::Default => (theme.space(28.0), px(12.0)),
            SegmentedSize::Compact => (theme.space(26.0), px(8.0)),
        };

        // 深色下填充差已足够区分选中项，不加描边与阴影
        let (active_bg, active_border) = if !theme.is_dark() {
            (palette.bg_card, palette.border_subtle)
        } else if is_inset {
            (palette.bg_card, transparent_black())
        } else {
            (palette.bg_fill_control_hover, transparent_black())
        };
        let radius = theme.radii.sm;
        let raised = !theme.is_dark();
        let paint_active = move |surface: Div| {
            surface
                .bg(active_bg)
                .border_color(active_border)
                .when(raised, |surface| surface.shadow_2xs())
        };

        let on_change = self.on_change;
        let current_value = self.value;

        h_flex()
            .on_children_prepainted(move |children, _, cx| {
                let items = &children[usize::from(has_thumb)..];
                track.update(cx, |track, cx| {
                    if track.measure(items) {
                        cx.notify();
                    }
                });
            })
            .id(self.id.clone())
            .items_center()
            .flex_shrink_0()
            .p(track_pad)
            .gap(px(if is_inset { 0.0 } else { 2.0 }))
            .rounded(theme.radii.lg)
            .bg(palette.bg_fill_control)
            .when_some(thumb, |this, ((x, width), (from_x, from_width))| {
                this.child(
                    paint_active(div())
                        .debug_selector(|| "segment-thumb".into())
                        // 不设上下偏移，与各项一样由轨道垂直居中
                        .absolute()
                        .h(item_h)
                        .rounded(radius)
                        .border_1()
                        .with_spring(
                            "segment-thumb-x",
                            slide_to(track_pad + x).from(track_pad + from_x),
                            |thumb, left| thumb.left(left),
                        )
                        .with_spring(
                            "segment-thumb-width",
                            slide_to(width).from(from_width),
                            |thumb, width| thumb.map_element(|thumb| thumb.w(width)),
                        ),
                )
            })
            .children(self.options.into_iter().enumerate().map(|(idx, opt)| {
                let is_active = opt.value == current_value;
                let disabled = opt.disabled;
                let accessible_label = match &opt.dot {
                    Some(meaning) => format!("{} · {meaning}", opt.label).into(),
                    None => opt.label.clone(),
                };
                let title = opt.title.or_else(|| opt.dot.clone());
                let value_for_click = opt.value.clone();
                let on_change = Rc::clone(&on_change);

                let item_text = if is_active {
                    palette.text_primary
                } else {
                    palette.text_secondary
                };
                let hover_bg = if is_active && !has_thumb {
                    active_bg
                } else if is_active || is_inset {
                    transparent_black()
                } else {
                    palette.bg_hover
                };

                let content = if let Some(count) = opt.count {
                    let mut label = CountLabel::new(opt.label, count).active(is_active);
                    if let Some(icon) = opt.icon {
                        label = label.icon(icon);
                    }
                    label.into_any_element()
                } else {
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(opt.icon, |this, icon| {
                            this.child(Icon::new(icon).size(px(13.0)))
                        })
                        .child(div().child(opt.label))
                        .into_any_element()
                };

                h_flex()
                    .border_color(transparent_black())
                    .when(is_active && !has_thumb, paint_active)
                    .id((SharedString::from(format!("{}-item", self.id)), idx))
                    .debug_selector(|| format!("segment-item-{idx}"))
                    .role(gpui::Role::Tab)
                    .aria_selected(is_active)
                    .aria_label(accessible_label)
                    .items_center()
                    .justify_center()
                    .h(item_h)
                    .px(item_px)
                    .rounded(radius)
                    .border_1()
                    .text_color(item_text)
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .whitespace_nowrap()
                    .when(disabled, |this| this.opacity(0.45))
                    .when(!disabled, |this| {
                        this.tab_index(0)
                            .focus_visible(|style| style.border_color(palette.focus_ring))
                            .cursor_pointer()
                            .hover(|style| style.bg(hover_bg).text_color(palette.text_primary))
                            .on_click(move |_, window, cx| {
                                (on_change)(&value_for_click, window, cx);
                            })
                    })
                    .when_some(title, |this, title| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(title.clone()).build(window, cx)
                        })
                    })
                    .child(content)
                    .when(opt.dot.is_some(), |this| {
                        this.gap(px(6.0)).child(
                            div()
                                .debug_selector(move || format!("segment-dot-{idx}"))
                                .size(px(6.0))
                                .rounded_full()
                                .bg(palette.brand_primary),
                        )
                    })
                    .reveal_on_focus()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::app_card::press_card_key;
    use gpui::{AppContext as _, Context, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::RefCell;

    #[gpui::test]
    fn round_two_segmented_controls_skip_disabled_options_and_activate_once(
        cx: &mut TestAppContext,
    ) {
        struct TestOptions(Rc<RefCell<Vec<&'static str>>>);
        impl Render for TestOptions {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let events = self.0.clone();
                SegmentedControl::new(
                    "settings-style-test",
                    "system",
                    vec![
                        SegmentedOption::new("system", "System"),
                        SegmentedOption::new("disabled", "Disabled").disabled(true),
                        SegmentedOption::new("dark", "Dark"),
                    ],
                    move |value, _, _| events.borrow_mut().push(*value),
                )
                .variant(SegmentedVariant::Inset)
            }
        }
        let events = Rc::new(RefCell::new(Vec::new()));
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            let v = cx.new(|_| TestOptions(events.clone()));

            Root::new(v, window, cx)
        });
        let mut window = VisualTestContext::from_window(handle.into(), cx);
        window.update(|window, cx| window.draw(cx).clear(cx));
        for (navigation, key) in [("tab", "enter"), ("tab", "space"), ("shift-tab", "space")] {
            press_card_key(&mut window, navigation);
            press_card_key(&mut window, key);
        }
        assert_eq!(*events.borrow(), ["system", "dark", "system"]);
    }

    struct Tabs(usize);

    impl Render for Tabs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let options = ["All", "Updates available", "Ignored"];
            SegmentedControl::new(
                "thumb-test",
                self.0,
                (0..3)
                    .map(|ix| SegmentedOption::new(ix, options[ix]))
                    .collect(),
                |_, _, _| {},
            )
        }
    }

    #[gpui::test]
    fn the_thumb_slides_between_items_and_covers_the_active_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            cx.set_reduce_motion(false);
        });
        let (tabs, cx) = cx.add_window_view(|_, _| Tabs(0));
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("segment-thumb")
        };
        // 首帧还没有量到各项位置，由选中项自己画底色。
        assert!(cx.debug_bounds("segment-thumb").is_none());

        tabs.update(cx, |tabs, cx| {
            tabs.0 = 1;
            cx.notify();
        });
        let thumb = draw(cx).expect("thumb is drawn once the items are measured");
        let first = cx.debug_bounds("segment-item-0").unwrap();
        let second = cx.debug_bounds("segment-item-1").unwrap();
        assert_eq!(thumb, first, "starts from the previously active item");

        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
        let moving = draw(cx).unwrap();
        assert!(moving.left() > first.left() && moving.left() < second.left());
        assert!(moving.size.width > first.size.width && moving.size.width < second.size.width);

        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        assert_eq!(draw(cx), Some(second));
    }
}

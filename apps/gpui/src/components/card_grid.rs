//! 页面卡片网格。各页面共用同一套列数规则（`[layout]`，见 `docs/guides/layout.md`），不自行切列。

use crate::components::RevealOnFocus as _;
use crate::theme::YeziTheme;
use crate::views::ViewShell;
use gpui::{
    canvas, div, AnyElement, App, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Styled as _, Window,
};
use gpui_component::{h_flex, v_flex};
use std::rc::Rc;
use yezi_core::config::{get_project_config, CardSize, LayoutConfig};

type ColumnsMeasuredFn = Rc<dyn Fn(usize, f32, &mut App)>;

/// 两端共用的页面布局数值，单位是标准像素。
pub(crate) fn layout() -> &'static LayoutConfig {
    &get_project_config().layout
}

/// 每行 1、2 或 4 张等宽卡片，同一行等高。
#[derive(IntoElement)]
pub struct CardGrid {
    id: ElementId,
    items: Vec<AnyElement>,
    size: CardSize,
    fill_last_row: bool,
    on_columns_measured: Option<ColumnsMeasuredFn>,
}

impl CardGrid {
    pub fn new(id: impl Into<ElementId>, items: Vec<AnyElement>, size: CardSize) -> Self {
        Self {
            id: id.into(),
            items,
            size,
            fill_last_row: false,
            on_columns_measured: None,
        }
    }

    /// 末行不满时放大剩余卡片占满整行；默认留空，与上方各列对齐。
    pub fn fill_last_row(mut self) -> Self {
        self.fill_last_row = true;
        self
    }

    /// 每帧测量后报告 `(列数, 容器宽度)`，宽度是未换算的逻辑像素。
    pub fn on_columns_measured(mut self, handler: impl Fn(usize, f32, &mut App) + 'static) -> Self {
        self.on_columns_measured = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for CardGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let theme = YeziTheme::global(cx);
        let gap = theme.space(layout().card_gap);
        let scale = theme.ui_scale.factor();
        let columns_at = move |width: Pixels| layout().card_columns(size, f32::from(width) / scale);
        // 首帧还没有测量结果，先按内容列宽度排，切换页面时不会先闪一次别的列数。
        let initial = columns_at(
            ViewShell::content_width(window, cx).unwrap_or(window.viewport_size().width),
        );
        let measured = window.use_keyed_state(self.id.clone(), cx, |_, _| initial);

        #[cfg(test)]
        crate::render_regressions::observe_grid_entity(&measured, cx);

        let columns = (*measured.read(cx)).max(1);
        let on_measured = self.on_columns_measured;
        let probe = canvas(
            move |bounds, _, cx| {
                let next = columns_at(bounds.size.width);
                if let Some(report) = &on_measured {
                    report(next, f32::from(bounds.size.width), cx);
                }
                if *measured.read(cx) != next {
                    cx.defer(move |cx| {
                        measured.update(cx, |columns, cx| {
                            if *columns != next {
                                *columns = next;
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
        .h_0();

        let mut items = self.items.into_iter().peekable();
        let mut rows = Vec::new();
        while items.peek().is_some() {
            let mut row: Vec<_> = items
                .by_ref()
                .take(columns)
                .map(|item| div().flex_1().min_w_0().child(item).reveal_on_focus())
                .collect();
            if !self.fill_last_row {
                row.resize_with(columns, || div().flex_1().min_w_0().reveal_on_focus());
            }
            rows.push(h_flex().w_full().items_stretch().gap(gap).children(row));
        }
        v_flex()
            .id(self.id)
            .relative()
            .w_full()
            .gap(gap)
            .child(probe)
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme::{self, UiScale};
    use gpui::{px, size, AppContext as _, Context, Render, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::cell::Cell;

    struct Harness {
        width: f32,
        size: CardSize,
        measured: Rc<Cell<(usize, f32)>>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cell = |ix: usize| {
                div()
                    .debug_selector(move || format!("card-grid-{ix}"))
                    .h(px(40.0))
                    .w_full()
                    .into_any_element()
            };
            let measured = self.measured.clone();
            div().w(px(self.width)).child(
                CardGrid::new("card-grid", (0..5).map(cell).collect(), self.size)
                    .on_columns_measured(move |columns, width, _| measured.set((columns, width))),
            )
        }
    }

    #[gpui::test]
    fn columns_and_gap_follow_the_standard_width_at_every_scale(cx: &mut TestAppContext) {
        let measured = Rc::new(Cell::new((0, 0.0)));
        let (grid, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let grid = cx.new(|_| Harness {
                    width: 0.0,
                    size: CardSize::Compact,
                    measured: measured.clone(),
                });
                (grid.clone(), Root::new(grid, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        for scale in [
            UiScale::Scale100,
            UiScale::Scale110,
            UiScale::Scale125,
            UiScale::Scale150,
        ] {
            let zoom = scale.factor();
            vcx.update(|window, cx| theme::set_ui_scale(scale, Some(window), cx));
            for (standard, compact, wide) in [
                (1200.0, 4, 2),
                (800.0, 4, 2),
                (799.0, 2, 1),
                (392.0, 2, 1),
                (391.0, 1, 1),
            ] {
                for (card, columns) in [(CardSize::Compact, compact), (CardSize::Wide, wide)] {
                    grid.update(&mut vcx, |grid, cx| {
                        grid.width = standard * zoom;
                        grid.size = card;
                        cx.notify();
                    });
                    vcx.simulate_resize(size(px(standard * zoom + 40.0), px(900.0)));
                    for _ in 0..2 {
                        vcx.update(|window, cx| window.draw(cx).clear(cx));
                        vcx.run_until_parked();
                    }
                    let label = format!("{card:?} {standard}px at {zoom}");
                    let (found, width) = measured.get();
                    assert_eq!(found, columns, "{label}");
                    assert!((width - standard * zoom).abs() < 0.5, "{label}");

                    let bounds: Vec<_> = (0..5)
                        .map(|ix| vcx.debug_bounds(cell_selector(ix)).unwrap())
                        .collect();
                    let row = bounds.iter().take_while(|b| b.top() == bounds[0].top());
                    assert_eq!(row.count(), columns, "{label}");
                    // 末行留空，不拉伸剩下的那一张
                    assert!(
                        (bounds[4].size.width - bounds[0].size.width).abs() < px(0.5),
                        "{label}"
                    );
                    let gap = if columns > 1 {
                        bounds[1].left() - bounds[0].right()
                    } else {
                        bounds[1].top() - bounds[0].bottom()
                    };
                    assert!((gap - px(16.0 * zoom)).abs() < px(0.5), "{label}: {gap:?}");
                }
            }
        }
    }

    fn cell_selector(ix: usize) -> &'static str {
        [
            "card-grid-0",
            "card-grid-1",
            "card-grid-2",
            "card-grid-3",
            "card-grid-4",
        ][ix]
    }
}

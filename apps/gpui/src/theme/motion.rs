//! 动效：时长、曲线与共享写法，并跟随系统的动画开关。
//!
//! 进场先快后慢；滑动用临界阻尼弹簧，中途改目标时从当前位置和速度继续，不回弹。
//! 系统关闭动画后，GPUI 直接绘制终态，循环动画停在起始态，都不再请求新帧。

use gpui::{
    ease_out_quint, Animation, AnimationElement, AnimationExt as _, App, ElementId, IntoElement,
    Pixels, SpringAnimation, SpringConfig, SpringTarget, Styled,
};
use std::time::Duration;

/// 切换视图。
pub const ENTER_VIEW: Duration = Duration::from_millis(140);
/// 菜单与小面板。
pub const ENTER_MENU: Duration = Duration::from_millis(140);
/// 弹窗与 Toast。
pub const ENTER_LAYER: Duration = Duration::from_millis(180);
/// Toast 退场。
pub const EXIT_LAYER: Duration = Duration::from_millis(140);

/// 循环动画每帧都会重绘所在视图，限到此帧率以控制占用。
const LOOP_FPS: f32 = 30.0;
/// 约 0.2 秒到位的临界阻尼弹簧（阻尼 = 2√刚度）。
const SLIDE: SpringConfig = SpringConfig::new(900.0, 60.0, 1.0);
/// 离目标不足此值（像素）即停下，省去肉眼看不出的尾部帧。
const SLIDE_EPSILON: f32 = 0.1;

/// 进场与退场动画。`id` 换值时重新播放。
pub trait EnterExt: Styled + IntoElement + 'static {
    /// 淡入。
    fn fade_in(self, id: impl Into<ElementId>, duration: Duration) -> AnimationElement<Self>
    where
        Self: Sized,
    {
        self.with_animation(id, enter(duration), |el, t| el.opacity(t))
    }

    /// 淡入，同时从偏移 `from` 处移到原位（正值自下而上）。元素自身不能再设 `top`。
    fn slide_in(
        self,
        id: impl Into<ElementId>,
        duration: Duration,
        from: Pixels,
    ) -> AnimationElement<Self>
    where
        Self: Sized,
    {
        self.with_animation(id, enter(duration), move |el, t| {
            el.opacity(t).top(from * (1.0 - t))
        })
    }

    /// 淡出，同时右移 `by`。放完后由调用方移除元素。元素自身不能再设 `left`。
    fn slide_out(
        self,
        id: impl Into<ElementId>,
        duration: Duration,
        by: Pixels,
    ) -> AnimationElement<Self>
    where
        Self: Sized,
    {
        self.with_animation(id, enter(duration), move |el, t| {
            el.opacity(1.0 - t).left(by * t)
        })
    }
}

impl<E: Styled + IntoElement + 'static> EnterExt for E {}

/// 加载图标的旋转。各处同相位，重建元素不会跳回起点。
pub fn spin() -> Animation {
    Animation::new(Duration::from_millis(800))
        .repeat_synced()
        .with_max_fps(LOOP_FPS)
}

/// 骨架屏的明暗呼吸，配合 [`pulse_opacity`] 使用。
pub fn pulse() -> Animation {
    Animation::new(Duration::from_millis(1400))
        .repeat_synced()
        .with_max_fps(LOOP_FPS)
}

/// 呼吸在进度 `t` 处的不透明度：两端最亮，中间最暗。
pub fn pulse_opacity(t: f32) -> f32 {
    0.7 + 0.3 * (t * std::f32::consts::TAU).cos()
}

fn enter(duration: Duration) -> Animation {
    Animation::new(duration).with_easing(ease_out_quint())
}

/// 滑动到 `target`，供 `with_spring` 使用。
pub fn slide_to<T: SpringTarget>(target: T) -> SpringAnimation<T> {
    SpringAnimation::new(SLIDE)
        .to(target)
        .with_epsilon(SLIDE_EPSILON)
}

/// 让动画跟随系统的动画开关。启动时与窗口重新激活时调用。
pub fn sync_with_system(cx: &mut App) {
    cx.set_reduce_motion(!system_animations_enabled());
}

/// Windows「设置 › 轻松使用 › 显示 › 在 Windows 中显示动画」。
#[cfg(all(windows, not(test)))]
fn system_animations_enabled() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };

    let mut enabled: windows_sys::Win32::Foundation::BOOL = 1;
    // SAFETY: 该查询只写入 `pvParam` 指向的一个 `BOOL`。
    let read = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    read == 0 || enabled != 0
}

#[cfg(all(not(windows), not(test)))]
fn system_animations_enabled() -> bool {
    true
}

/// 测试按关闭处理，首帧即为终态；动效自身的测试再单独打开。
#[cfg(test)]
fn system_animations_enabled() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        div, px, Context, InteractiveElement as _, ParentElement as _, Render, TestAppContext,
        VisualTestContext, Window,
    };

    struct Panel;

    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .size(px(40.0))
                    .debug_selector(|| "panel".into())
                    .slide_in("panel-enter", ENTER_LAYER, px(8.0)),
            )
        }
    }

    /// 绘制一帧，返回面板顶端位置与动画请求的下一帧数量。
    fn frame(cx: &mut VisualTestContext) -> (Pixels, usize) {
        let frames = cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx)
        });
        (cx.debug_bounds("panel").unwrap().top(), frames)
    }

    #[gpui::test]
    fn an_entrance_slides_to_rest_and_then_stops_requesting_frames(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(false));
        let (_, cx) = cx.add_window_view(|_, _| Panel);
        let (first, _) = frame(cx);
        assert!(first > px(0.0), "started at rest: {first:?}");
        cx.executor().advance_clock(ENTER_LAYER / 2);
        let (middle, frames) = frame(cx);
        assert!(middle < first && frames > 0, "{middle:?} after {first:?}");
        cx.executor().advance_clock(ENTER_LAYER);
        // 这一帧还会收到动画中途请求的回调，下一帧起才应归零。
        frame(cx);
        assert_eq!(frame(cx), (px(0.0), 0));
    }

    #[gpui::test]
    fn reduced_motion_draws_the_end_state_at_once(cx: &mut TestAppContext) {
        cx.update(sync_with_system);
        let (_, cx) = cx.add_window_view(|_, _| Panel);
        assert_eq!(frame(cx), (px(0.0), 0));
    }

    #[test]
    fn a_static_skeleton_is_fully_opaque() {
        assert_eq!(pulse_opacity(0.0), 1.0);
        assert!(pulse_opacity(0.5) < 0.5);
    }
}

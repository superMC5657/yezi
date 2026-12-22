//! 圆角面板内的首尾行圆角。

use crate::theme::YeziTheme;
use gpui::{px, Styled};

/// GPUI 只按矩形裁剪子元素：带底色的行贴着圆角面板时，首行与末行要自己补上内侧圆角。
pub(crate) trait PanelRowCorners: Styled + Sized {
    fn panel_row_corners(self, theme: &YeziTheme, is_first: bool, is_last: bool) -> Self {
        // 面板有 1px 边框，内侧圆角相应收小 1px。
        let radius = theme.radii.xl - px(1.0);
        let row = if is_first {
            self.rounded_t(radius)
        } else {
            self
        };
        if is_last {
            row.rounded_b(radius)
        } else {
            row
        }
    }
}

impl<T: Styled + Sized> PanelRowCorners for T {}

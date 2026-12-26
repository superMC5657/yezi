//! 复制反馈：图标原位换成对勾，稍后恢复；按钮的文字、宽度和颜色都不变。

use crate::assets::YeziIcon;
use crate::theme::YeziTheme;
use gpui::{
    prelude::FluentBuilder as _, App, AsyncApp, ClipboardItem, Context, Pixels, Styled as _, Task,
    WeakEntity,
};
use gpui_component::{Icon, Sizable as _};
use std::time::Duration;

/// 对勾停留的时长。
pub(crate) const COPIED_DURATION: Duration = Duration::from_millis(1500);

/// 视图里的一个字段，记住刚复制的是哪一项。
pub(crate) struct CopyMark<K> {
    key: Option<K>,
    _timer: Option<Task<()>>,
}

impl<K> Default for CopyMark<K> {
    fn default() -> Self {
        Self {
            key: None,
            _timer: None,
        }
    }
}

impl<K: PartialEq + 'static> CopyMark<K> {
    pub(crate) fn is(&self, key: &K) -> bool {
        self.key.as_ref() == Some(key)
    }

    pub(crate) fn current(&self) -> Option<&K> {
        self.key.as_ref()
    }

    /// 写入剪贴板并标记 `key`。`field` 从视图中取出本字段；再次复制会重新计时。
    pub(crate) fn copy<V: 'static>(
        view: &mut V,
        field: fn(&mut V) -> &mut Self,
        key: K,
        text: String,
        cx: &mut Context<V>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        Self::mark(view, move |v| Some(field(v)), key, cx);
    }

    /// 非文本剪贴板写入成功后复用同一反馈。弹层关闭时字段可能已经释放。
    pub(crate) fn mark<V: 'static>(
        view: &mut V,
        field: impl Fn(&mut V) -> Option<&mut Self> + 'static,
        key: K,
        cx: &mut Context<V>,
    ) {
        let Some(mark) = field(view) else { return };
        let timer = cx.spawn(async move |view: WeakEntity<V>, cx: &mut AsyncApp| {
            cx.background_executor().timer(COPIED_DURATION).await;
            let _ = view.update(cx, |view, cx| {
                if let Some(mark) = field(view) {
                    mark.key = None;
                    cx.notify();
                }
            });
        });
        *mark = Self {
            key: Some(key),
            _timer: Some(timer),
        };
        cx.notify();
    }
}

/// 复制按钮的图标；`idle` 是未复制时的图标。
pub(crate) fn copy_icon(copied: bool, idle: YeziIcon, size: Pixels, cx: &App) -> Icon {
    let done = YeziTheme::global(cx).palette.status_success;
    Icon::new(if copied { YeziIcon::Check } else { idle })
        .with_size(size)
        .when(copied, |icon| icon.text_color(done))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};

    struct Host(CopyMark<&'static str>);

    #[gpui::test]
    fn the_mark_follows_the_latest_copy_and_then_clears(cx: &mut TestAppContext) {
        let host = cx.new(|_| Host(CopyMark::default()));
        let copy = |key: &'static str, cx: &mut TestAppContext| {
            host.update(cx, |host, cx| {
                CopyMark::copy(host, |host| &mut host.0, key, format!("text-{key}"), cx)
            });
        };

        copy("a", cx);
        cx.executor().advance_clock(COPIED_DURATION / 2);
        copy("b", cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("text-b".into())
        );

        // 第一次的计时已经作废，不会提前清掉第二次的标记。
        cx.executor().advance_clock(COPIED_DURATION / 2);
        cx.read(|cx| assert!(host.read(cx).0.is(&"b") && !host.read(cx).0.is(&"a")));
        cx.executor().advance_clock(COPIED_DURATION / 2);
        cx.read(|cx| assert!(!host.read(cx).0.is(&"b")));
    }
}

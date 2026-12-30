//! Confirms a ZIP, a market version or an update before its code is trusted. The page owns
//! the package; this dialog only draws it above everything else.
use super::*;

pub struct PluginReview {
    parent: gpui::WeakEntity<PluginPanel>,
    focus: FocusHandle,
}

impl Focusable for PluginReview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PluginReview {
    pub(crate) fn new(parent: gpui::WeakEntity<PluginPanel>, cx: &mut Context<Self>) -> Self {
        if let Some(parent) = parent.upgrade() {
            cx.observe(&parent, |_, _, cx| cx.notify()).detach();
        }
        Self {
            parent,
            focus: cx.focus_handle(),
        }
    }

    /// The core has taken the package. Closing now would hide the outcome.
    pub(crate) fn committing(&self, cx: &App) -> bool {
        self.parent.upgrade().is_some_and(|p| {
            let library = p.read(cx).library.as_ref();
            library
                .and_then(|l| l.review.as_ref())
                .is_some_and(|r| r.committing)
        })
    }
}

impl Render for PluginReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        self.parent
            .update(cx, |parent, cx| parent.review_dialog(focus.clone(), cx))
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                ModalShell::new("plugin-review")
                    .size(ModalSize::Md)
                    .focus_handle(focus)
            })
    }
}

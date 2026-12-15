//! Shared-directory installs use a separate explicit filename. This form never
//! repurposes the portable-directory action or changes PATH.
use super::*;
use crate::i18n::t;
use gpui::AppContext as _;
use gpui_component::{
    button::Button,
    h_flex,
    input::{Input, InputState},
    Sizable as _,
};

pub(super) struct Destination {
    asset: String,
    dir: PathBuf,
    name: Entity<InputState>,
    preview: Option<(String, String)>,
    error: Option<String>,
}

impl AppDetailModal {
    pub(super) fn single_destination(&self, asset: String, cx: &mut Context<Self>) -> AnyElement {
        let locale = Locale::current(cx);
        let id = self.app_id.clone();
        let selected = self.single.as_ref().filter(|s| s.asset == asset);
        let choose = Button::new("single-choose")
            .small()
            .label(t(
                locale,
                if selected.is_some() {
                    "uninstall_review.change"
                } else {
                    "uninstall_review.single"
                },
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: None,
                });
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(t(locale, "uninstall_review.file_name"))
                });
                let (id, asset) = (id.clone(), asset.clone());
                cx.spawn(async move |this, cx: &mut AsyncApp| {
                    if let Ok(Ok(Some(paths))) = rx.await {
                        if let Some(dir) = paths.into_iter().next() {
                            let _ = this.update(cx, |this, cx| {
                                if this.app_id == id {
                                    this.single = Some(Destination {
                                        asset,
                                        dir,
                                        name: input,
                                        error: None,
                                        preview: None,
                                    });
                                    cx.notify()
                                }
                            });
                        }
                    }
                })
                .detach();
                this.single = None;
                cx.notify()
            }));
        let Some(state) = selected else {
            return h_flex().child(choose).into_any_element();
        };
        let mut panel = v_flex()
            .gap_2()
            .child(t(locale, "uninstall_review.single_hint"))
            .child(state.dir.display().to_string())
            .child(
                h_flex()
                    .gap_2()
                    .child(choose)
                    .child(Input::new(&state.name))
                    .child(
                        Button::new("single-preview")
                            .small()
                            .label(t(locale, "uninstall_review.preview"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Some(s) = this.single.as_mut() else {
                                    return;
                                };
                                let Some(g) = YeziGlobal::try_global(cx) else {
                                    return;
                                };
                                let name = s.name.read(cx).value().to_string();
                                s.preview = None;
                                s.error = None;
                                match g
                                    .core
                                    .installer()
                                    .preview_single_file(s.dir.display().to_string(), name.clone())
                                {
                                    Ok(path) => s.preview = Some((name, path)),
                                    Err(e) => s.error = Some(e.to_string()),
                                }
                                cx.notify()
                            })),
                    ),
            )
            .children(state.error.clone());
        if let Some((name, path)) = &state.preview {
            let name = name.clone();
            let target = path.clone();
            panel = panel.child(path.clone()).child(
                Button::new("single-submit")
                    .small()
                    .label(t(locale, "detail.install.install"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(s) = this.single.as_mut() else {
                            return;
                        };
                        if s.name.read(cx).value().as_ref() != name
                            || !s
                                .preview
                                .as_ref()
                                .is_some_and(|(n, p)| n == &name && p == &target)
                        {
                            s.preview = None;
                            s.error = Some(t(locale, "uninstall_review.preview").into());
                            cx.notify();
                            return;
                        }
                        this.app_store.update(cx, |store, cx| {
                            store.install_with_destination(
                                &this.app_id,
                                Some(s.asset.clone()),
                                Some(s.dir.clone()),
                                Some(name.clone()),
                                false,
                                cx,
                            )
                        });
                        this.single = None;
                        cx.notify()
                    })),
            );
        }
        panel.into_any_element()
    }
}

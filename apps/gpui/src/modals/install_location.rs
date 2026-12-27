//! 「安装位置」弹窗：压缩包程序装成便携版还是放进共享目录（对齐 Tauri `InstallLocation.tsx`）。
//! 两项各占一行，写出会落到哪里；目录取自设置，也可以只为这一次改到别处。
use crate::{
    app_runtime::{spawn_core, YeziGlobal},
    assets::YeziIcon,
    components::{ActionButton, InlineNotice},
    i18n::{t, Locale},
    modals::{ModalShell, ModalSize},
    stores::{AppStore, OpenModal},
    theme::{NoticeTone, YeziTheme},
};
use gpui::{
    div, prelude::*, px, transparent_black, App, AsyncApp, Context, Entity, FocusHandle, Focusable,
    PathPromptOptions, SharedString, Window,
};
use gpui_base::{Radio, RadioGroup};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex, Disableable as _,
};
use std::{path::PathBuf, sync::Arc};
use yezi_core::models::{InstallDirPreview, InstallLocationAsset, InstallPlacement};

const PLACEMENTS: [InstallPlacement; 2] = [InstallPlacement::Portable, InstallPlacement::Shared];

/// 一种放法的文案与调试标识。
struct Labels {
    title: &'static str,
    option: &'static str,
    change: &'static str,
    change_label: &'static str,
}

const fn labels(placement: InstallPlacement) -> Labels {
    match placement {
        InstallPlacement::Portable => Labels {
            title: "uninstall_review.portable",
            option: "install-location-portable",
            change: "install-location-portable-change",
            change_label: "settings.select_portable_dir",
        },
        InstallPlacement::Shared => Labels {
            title: "uninstall_review.shared",
            option: "install-location-shared",
            change: "install-location-shared-change",
            change_label: "settings.select_shared_dir",
        },
    }
}

/// 一种放法当前会落到哪里。
#[derive(Default)]
struct Destination {
    /// 这一次改选的目录；没改时用设置里的
    chosen: Option<PathBuf>,
    /// None 表示等待中，Ok(None) 表示此安装包没有这个选项。
    preview: Option<Result<Option<InstallDirPreview>, String>>,
    /// 只采纳最近一次预览的结果
    revision: u64,
}

impl Destination {
    fn error(&self) -> Option<&String> {
        self.preview.as_ref()?.as_ref().err()
    }
}

pub struct InstallLocationDialog {
    store: Entity<AppStore>,
    app_id: String,
    asset: InstallLocationAsset,
    /// 用户手动点选的安装包；默认的便携版位置只在有它时指定安装包，否则由安装时的最新推荐决定。
    selected_asset: Option<String>,
    release_target: Option<yezi_core::models::SharedReleaseTarget>,
    focus: FocusHandle,
    /// 两个单选项各自的焦点，整行的键盘焦点描边要用
    radios: [FocusHandle; 2],
    placement: InstallPlacement,
    portable: Destination,
    shared: Destination,
    /// 系统的目录选择窗口还开着
    choosing: bool,
}

impl Focusable for InstallLocationDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl InstallLocationDialog {
    pub(super) fn new(
        store: Entity<AppStore>,
        app_id: String,
        asset: InstallLocationAsset,
        selected_asset: Option<String>,
        release_target: Option<yezi_core::models::SharedReleaseTarget>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut dialog = Self {
            store,
            app_id,
            asset,
            selected_asset,
            release_target,
            focus: cx.focus_handle(),
            radios: std::array::from_fn(|_| cx.focus_handle()),
            placement: InstallPlacement::Portable,
            portable: Destination::default(),
            shared: Destination::default(),
            choosing: false,
        };
        for placement in PLACEMENTS {
            dialog.refresh_preview(placement, cx);
        }
        dialog
    }

    fn destination(&self, placement: InstallPlacement) -> &Destination {
        match placement {
            InstallPlacement::Portable => &self.portable,
            InstallPlacement::Shared => &self.shared,
        }
    }

    fn destination_mut(&mut self, placement: InstallPlacement) -> &mut Destination {
        match placement {
            InstallPlacement::Portable => &mut self.portable,
            InstallPlacement::Shared => &mut self.shared,
        }
    }

    fn refresh_preview(&mut self, placement: InstallPlacement, cx: &mut Context<Self>) {
        let destination = self.destination_mut(placement);
        destination.preview = None;
        destination.revision += 1;
        let revision = destination.revision;
        let dir = destination
            .chosen
            .as_ref()
            .map(|dir| dir.display().to_string());
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let installer = core.installer();
        let app_id = self.app_id.clone();
        let asset = self.asset.clone();
        spawn_core(
            cx,
            async move {
                core.blocking(move || {
                    installer.preview_install_dir(&app_id, placement, dir, &asset)
                })
                .await
            },
            move |this, result, cx| {
                let destination = this.destination_mut(placement);
                if destination.revision == revision {
                    destination.preview = Some(result.map_err(|e| e.to_string()));
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn select(&mut self, placement: InstallPlacement, cx: &mut Context<Self>) {
        if !self.choosing {
            self.placement = placement;
            cx.notify();
        }
    }

    /// 只为这一次换个目录，不改设置。
    fn change_dir(&mut self, placement: InstallPlacement, cx: &mut Context<Self>) {
        if self.choosing {
            return;
        }
        self.placement = placement;
        self.choosing = true;
        cx.notify();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.choosing = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(dir) = paths.into_iter().next() {
                            this.destination_mut(placement).chosen = Some(dir);
                            this.refresh_preview(placement, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        this.destination_mut(placement).preview = Some(Err(error.to_string()))
                    }
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn can_install(&self) -> bool {
        !self.choosing && matches!(self.destination(self.placement).preview, Some(Ok(Some(_))))
    }

    fn placements(&self) -> &'static [InstallPlacement] {
        match self.shared.preview {
            Some(Ok(None)) => &PLACEMENTS[..1],
            None if self.asset.os == "macos" && self.shared.chosen.is_none() => &PLACEMENTS[..1],
            _ => &PLACEMENTS,
        }
    }

    fn is_top(&self, store: &AppStore) -> bool {
        matches!(store.navigation.top_modal(),
            Some(OpenModal::InstallLocation { app_id, asset, .. })
                if app_id == &self.app_id && asset == &self.asset)
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            if self.is_top(store) {
                store.close_top_modal(cx);
            }
        });
    }

    fn submit(&self, cx: &mut Context<Self>) {
        if !self.can_install() {
            return;
        }
        let placement = self.placement;
        let destination = self.destination(placement);
        let Some(Ok(Some(preview))) = &destination.preview else {
            return;
        };
        let directory = destination.chosen.clone();
        let asset = if placement == InstallPlacement::Portable && directory.is_none() {
            self.selected_asset.clone()
        } else {
            Some(self.asset.name.clone())
        };
        self.store.update(cx, |store, cx| {
            if !self.is_top(store) {
                return;
            }
            store.close_top_modal(cx);
            if !store.library.is_installed(&self.app_id) {
                store.start_individual_install(
                    yezi_core::installer::InstallRequest {
                        app_id: self.app_id.clone(),
                        asset_name: asset,
                        placement,
                        expected_install_dir: Some(preview.path.clone()),
                        release_target: self.release_target.clone(),
                        mode: yezi_core::models::InstallMode::Install,
                        ..Default::default()
                    },
                    directory,
                    cx,
                );
            }
        });
    }

    fn render_option(
        &self,
        ix: usize,
        placement: InstallPlacement,
        theme: &YeziTheme,
        locale: Locale,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = &theme.palette;
        let focused = self.radios[ix].is_focused(window) && window.last_input_was_keyboard();
        let mut labels = labels(placement);
        if matches!(self.shared.preview, Some(Ok(None))) {
            labels.title = "uninstall_review.app_folder";
            labels.change_label = "settings.select_app_dir";
        }
        let checked = self.placement == placement;
        let title = t(locale, labels.title);
        let (path, short) = match &self.destination(placement).preview {
            Some(Ok(Some(dir))) => (dir.path.clone(), dir.short.clone()),
            // 目录不可用时仍显示是哪个目录，原因写在下方提示里
            Some(Err(_)) => {
                let chosen = self.destination(placement).chosen.as_ref();
                let path = chosen
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_default();
                (path.clone(), path)
            }
            None | Some(Ok(None)) => Default::default(),
        };
        let tip = SharedString::from(path.clone());
        h_flex()
            .id(("install-location-row", ix))
            .w_full()
            .items_center()
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(if focused {
                palette.focus_ring
            } else {
                transparent_black()
            })
            .when(checked, |row| row.bg(palette.bg_nav_active))
            .when(!checked && !self.choosing, |row| {
                row.hover(|s| s.bg(palette.bg_hover))
            })
            .when(!tip.is_empty(), |row| {
                row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(
                Radio::new(labels.option)
                    .debug_selector(move || labels.option.into())
                    .track_focus(&self.radios[ix])
                    .set_position(ix + 1, self.placements().len())
                    .accessibility_label(format!("{title} {path}"))
                    .checked(checked)
                    .disabled(self.choosing)
                    .on_change({
                        let dialog = cx.weak_entity();
                        move |_, _, _, cx| {
                            let _ = dialog.update(cx, |this, cx| this.select(placement, cx));
                        }
                    })
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.0))
                    .pl(px(12.0))
                    .h(theme.control(44.0))
                    .when(!checked && !self.choosing, |radio| radio.cursor_pointer())
                    .child(radio_dot(checked, theme))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.typography.base)
                            .text_color(palette.text_primary)
                            .child(title),
                    )
                    // 放不下时省略开头，末尾的文件夹名始终可见
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .text_right()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_tertiary)
                            .child(short),
                    ),
            )
            .child(
                div().px(px(8.0)).child(
                    ActionButton::icon_only(
                        labels.change,
                        YeziIcon::FolderOpen,
                        t(locale, labels.change_label),
                    )
                    .disabled(self.choosing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_dir(placement, cx);
                    })),
                ),
            )
    }
}

/// 单选圆点：未选中是一圈细线，选中为品牌色实心加白点。
fn radio_dot(checked: bool, theme: &YeziTheme) -> impl IntoElement {
    let palette = &theme.palette;
    let size = theme.space(16.0);
    let inner = theme.space(6.0);
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(size)
        .rounded_full()
        .map(|dot| {
            if checked {
                dot.bg(palette.brand_primary)
                    .child(div().size(inner).rounded_full().bg(gpui::white()))
            } else {
                dot.border_1().border_color(palette.text_tertiary)
            }
        })
}

impl Render for InstallLocationDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let options = self
            .placements()
            .iter()
            .copied()
            .enumerate()
            .map(|(ix, placement)| {
                self.render_option(ix, placement, &theme, locale, window, cx)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let body = v_flex()
            .gap(px(12.0))
            .child(
                RadioGroup::new("install-location-options")
                    .aria_label(t(locale, "uninstall_review.options"))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(options),
            )
            .children(self.destination(self.placement).error().map(|error| {
                div()
                    .debug_selector(|| "install-location-error".into())
                    .child(InlineNotice::new(NoticeTone::Error, error.clone()))
            }));
        ModalShell::new("install-location")
            .focus_handle(self.focus.clone())
            .size(ModalSize::Sm)
            .title(t(locale, "uninstall_review.options"))
            .on_close(cx.listener(|this, _, _, cx| this.close(cx)))
            .body(body)
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("install-location-cancel")
                            .secondary()
                            .h(theme.control(30.0))
                            .label(t(locale, "common.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        Button::new("install-location-submit")
                            .debug_selector(|| "install-location-submit".into())
                            .primary()
                            .h(theme.control(30.0))
                            .label(t(locale, "uninstall_review.confirm_install"))
                            .disabled(!self.can_install())
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::build_tokio_runtime;
    use gpui::TestAppContext;
    use yezi_core::runtime::BootstrapOptions;

    #[cfg(debug_assertions)]
    impl InstallLocationDialog {
        /// Simulate completed previews in detail-window tests without a core runtime.
        pub(crate) fn finish_test_previews(&mut self, cx: &mut Context<Self>) {
            for placement in PLACEMENTS {
                let dest = self.destination_mut(placement);
                let path = dest
                    .chosen
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| format!("{placement:?}"));
                dest.preview = Some(Ok(Some(InstallDirPreview {
                    short: path.clone(),
                    path,
                })));
            }
            cx.notify();
        }
    }

    #[gpui::test]
    async fn both_places_come_from_settings_and_an_unusable_one_cannot_be_installed_to(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let data = tempfile::tempdir().unwrap();
        let root = data.path().canonicalize().unwrap();
        let root = yezi_core::installer::paths::expand_env_path(
            root.to_string_lossy().trim_start_matches(r"\\?\"),
        );
        let runtime = build_tokio_runtime().unwrap();
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(data.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
        for (key, dir) in [("portable_dir", "apps"), ("shared_dir", "bin")] {
            core.settings()
                .save_setting(key, &root.join(dir).to_string_lossy())
                .unwrap();
        }
        let dialog = cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            YeziGlobal::init(cx, core.clone(), runtime.clone());
            let store = cx.new(|cx| AppStore::new(cx));
            cx.new(|cx| {
                InstallLocationDialog::new(
                    store,
                    "Godotengine/Godot".into(),
                    InstallLocationAsset {
                        name: "Godot.zip".into(),
                        kind: "portable_zip".into(),
                        os: "all".into(),
                    },
                    None,
                    None,
                    cx,
                )
            })
        });
        let settled = |dialog: &mut InstallLocationDialog, _: &mut Context<_>| {
            dialog.portable.preview.is_some() && dialog.shared.preview.is_some()
        };
        cx.condition(&dialog, settled).await;
        let path = |dir: PathBuf| Some(dir.to_string_lossy().into_owned());
        let shown = |destination: &Destination| {
            let preview = destination.preview.as_ref()?.as_ref().ok()?.as_ref()?;
            Some(preview.path.clone())
        };
        dialog.update(cx, |dialog, cx| {
            assert_eq!(
                shown(&dialog.portable),
                path(root.join("apps").join("godotengine-godot"))
            );
            assert_eq!(shown(&dialog.shared), path(root.join("bin")));

            // 换到一个不能用的共享目录：说明原因并停用安装，便携版不受影响
            dialog.shared.chosen = Some(root.join("scoop").join("shims"));
            dialog.refresh_preview(InstallPlacement::Shared, cx);
            assert!(dialog.shared.preview.is_none());
            dialog.select(InstallPlacement::Shared, cx);
            assert!(!dialog.can_install());
            dialog.select(InstallPlacement::Portable, cx);
        });
        cx.condition(&dialog, settled).await;
        dialog.update(cx, |dialog, cx| {
            let error = dialog.shared.error().unwrap();
            assert!(error.contains("shims"), "{error}");
            assert!(dialog.can_install());
            dialog.select(InstallPlacement::Shared, cx);
            assert!(!dialog.can_install());

            // 连着换两次，只认后一次的结果
            for dir in ["first", "second"] {
                dialog.shared.chosen = Some(root.join(dir));
                dialog.refresh_preview(InstallPlacement::Shared, cx);
            }
        });
        cx.condition(&dialog, settled).await;
        cx.run_until_parked();
        dialog.update(cx, |dialog, _| {
            assert_eq!(shown(&dialog.shared), path(root.join("second")));
            assert!(dialog.can_install());
        });
        dialog.update(cx, |dialog, cx| {
            dialog.asset.name = "Godot.app.zip".into();
            dialog.asset.os = "macos".into();
            dialog.select(InstallPlacement::Portable, cx);
            dialog.portable.chosen = Some(root.join("Applications"));
            for placement in PLACEMENTS {
                dialog.refresh_preview(placement, cx);
            }
            assert!(!dialog.can_install());
        });
        cx.condition(&dialog, settled).await;
        dialog.update(cx, |dialog, _| {
            assert_eq!(dialog.placements(), &[InstallPlacement::Portable]);
            assert_eq!(shown(&dialog.portable), path(root.join("Applications")));
            assert!(dialog.can_install());
        });
    }
}

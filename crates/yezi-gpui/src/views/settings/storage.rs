//! 设置第 3 节：存储与安装（`StorageSection`）：
//! 下载目录、便携版目录（GPUI 原生目录选择器 + 打开文件夹），以及自定义扫描目录管理（最多 20 条，含不存在警示）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::scanner::scan_dirs::CustomScanDirEntry;

const MAX_CUSTOM_SCAN_DIRS: usize = 20;

pub fn matches_storage_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {}",
        t(locale, "settings.storage_paths"),
        t(locale, "settings.download_dir"),
        t(locale, "settings.portable_dir"),
        t(locale, "settings.custom_scan_dirs"),
        t(locale, "custom_scan_dirs.add"),
        "download portable storage scan dir path",
    )
    .to_lowercase();
    hay.contains(&q)
}

pub struct StorageSection {
    app_store: Entity<AppStore>,
    scan_dirs: Vec<CustomScanDirEntry>,
    loaded_dirs: bool,
    notice: Entity<FeedbackState>,
    _subs: Vec<Subscription>,
}

impl StorageSection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let notice = cx.new(|_| FeedbackState::new());
        let subs = vec![
            cx.observe(&notice, |_, _, cx| cx.notify()),
            // 导入备份可能带入新的扫描目录与下载目录设置。
            cx.subscribe(&app_store, |this, _, ev: &AppEvent, cx| {
                if matches!(ev, AppEvent::DataImported) {
                    this.reload_scan_dirs(cx);
                    cx.notify();
                }
            }),
        ];
        let mut sec = Self {
            app_store,
            scan_dirs: Vec::new(),
            loaded_dirs: false,
            notice,
            _subs: subs,
        };
        sec.reload_scan_dirs(cx);
        sec
    }

    pub fn reload_scan_dirs(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.loaded_dirs = true;
        if let Ok(entries) = global.core.scanner().list_custom_scan_dirs() {
            self.scan_dirs = entries;
        }
    }

    fn pick_setting_dir(&mut self, setting_key: &'static str, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    let dir_str = dir.display().to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.notice.update(cx, |n, cx| n.clear(cx));
                        let res = this
                            .app_store
                            .update(cx, |s, cx| s.save_setting(setting_key, &dir_str, None, cx));
                        if let Err(err) = res {
                            this.show_error("settings.persist_failed", &err, cx);
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn pick_add_scan_dir(&mut self, cx: &mut Context<Self>) {
        if self.scan_dirs.len() >= MAX_CUSTOM_SCAN_DIRS {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        let mut dirs: Vec<PathBuf> = this
                            .scan_dirs
                            .iter()
                            .map(|d| PathBuf::from(&d.path))
                            .collect();
                        if !dirs.iter().any(|p| p == &dir) {
                            dirs.push(dir);
                        }
                        this.save_scan_dirs(dirs, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn remove_scan_dir(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut dirs: Vec<PathBuf> = self
            .scan_dirs
            .iter()
            .map(|d| PathBuf::from(&d.path))
            .collect();
        if index < dirs.len() {
            dirs.remove(index);
            self.save_scan_dirs(dirs, cx);
        }
    }

    fn save_scan_dirs(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.notice.update(cx, |n, cx| n.clear(cx));
        spawn_core(
            cx,
            async move { core.scanner().save_custom_scan_dirs(&dirs) },
            |this, res, cx| {
                match res {
                    Ok(entries) => {
                        this.scan_dirs = entries;
                    }
                    Err(err) => {
                        this.notice
                            .update(cx, |n, cx| n.show(err.to_string(), NoticeTone::Error, cx));
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn show_error(&self, key: &str, err: &str, cx: &mut Context<Self>) {
        let msg = t_args(Locale::current(cx), key, &[("error", err)]);
        self.notice
            .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
    }

    fn open_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        if let Err(err) = global
            .core
            .installer()
            .open_folder(std::path::Path::new(trimmed))
        {
            self.show_error("settings.open_dir_failed", &err.to_string(), cx);
        }
    }
}

impl Render for StorageSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded_dirs {
            self.reload_scan_dirs(cx);
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;
        let settings = self.app_store.read(cx).library.settings.clone();

        let render_dir_row = |id_prefix: &str,
                              label_key: &str,
                              value: String,
                              setting_key: &'static str,
                              cx: &mut Context<Self>| {
            let val_for_open = value.clone();
            let has_val = !value.trim().is_empty();
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(12.0))
                .py(px(6.0))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(180.0))
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_primary)
                                .child(t(locale, label_key).to_string()),
                        )
                        .child(
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(if has_val { value } else { "—".to_string() }),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(has_val, |this| {
                            this.child(
                                Button::new(SharedString::from(format!("{id_prefix}-open")))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::FolderOpen).size(px(12.0)))
                                    .label(t(locale, "settings.open_dir"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_dir(val_for_open.clone(), cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("{id_prefix}-browse")))
                                .secondary()
                                .xsmall()
                                .compact()
                                .label(t(locale, "settings.browse"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick_setting_dir(setting_key, cx);
                                })),
                        ),
                )
        };

        v_flex()
            .id("settings-section-storage")
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(8.0))
            .child(
                div()
                    .pb(px(4.0))
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(t(locale, "settings.storage_paths").to_string()),
            )
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
            .child(render_dir_row(
                "dl-dir",
                "settings.download_dir",
                settings.download_dir.clone(),
                "download_dir",
                cx,
            ))
            .child(render_dir_row(
                "portable-dir",
                "settings.portable_dir",
                settings.portable_dir.clone(),
                "portable_dir",
                cx,
            ))
            // Custom scan dirs list
            .child(
                v_flex()
                    .w_full()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.custom_scan_dirs").to_string()),
                            )
                            .child(
                                Button::new("settings-add-scan-dir")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(self.scan_dirs.len() >= MAX_CUSTOM_SCAN_DIRS)
                                    .icon(Icon::new(YeziIcon::Plus).size(px(12.0)))
                                    .label(t(locale, "custom_scan_dirs.add"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_add_scan_dir(cx);
                                    })),
                            ),
                    )
                    .when(self.scan_dirs.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(t(locale, "custom_scan_dirs.empty").to_string()),
                        )
                    })
                    .children(self.scan_dirs.iter().enumerate().map(|(ix, entry)| {
                        h_flex()
                            .id(SharedString::from(format!("scan-dir-row-{ix}")))
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .bg(palette.card_bg_subtle)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_secondary)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(entry.path.clone()),
                            )
                            .when(!entry.exists, |this| {
                                this.child(
                                    StatusTag::new(t(locale, "custom_scan_dirs.missing"))
                                        .tone(NoticeTone::Warning),
                                )
                            })
                            .child(
                                Button::new(SharedString::from(format!("scan-dir-del-{ix}")))
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::Trash2).size(px(12.0)))
                                    .tooltip(t(locale, "custom_scan_dirs.remove"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.remove_scan_dir(ix, cx);
                                    })),
                            )
                    })),
            )
    }
}

//! 设置第 3 节：存储与安装（`StorageSection`）：
//! 下载目录、便携版目录（GPUI 原生目录选择器）、自定义扫描目录管理（最多 20 条，含不存在警示），以及末行的卸载记录与备份。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::settings::rows::{
    settings_actions, settings_note, settings_notice, settings_section, SettingsButton,
    SettingsField, SettingsRow,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window,
};
use gpui_component::button::Button;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Sizable as _};
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::scanner::scan_dirs::CustomScanDirEntry;

const MAX_CUSTOM_SCAN_DIRS: usize = 20;
const DEFAULT_DOWNLOAD_PLACEHOLDER: &str = "~/Downloads";
const DEFAULT_PORTABLE_PLACEHOLDER: &str = r"%LOCALAPPDATA%\Programs\yezi-apps";

pub fn matches_storage_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {}",
        t(locale, "settings.storage_paths"),
        t(locale, "settings.download_dir"),
        t(locale, "settings.portable_dir"),
        t(locale, "settings.custom_scan_dirs"),
        t(locale, "custom_scan_dirs.add"),
        "download portable storage scan dir path",
        "存储 路径 下载 目录 便携 扫描 安装 卸载 残留 注册表 备份 uninstall registry backup",
    )
    .to_lowercase();
    hay.contains(&q)
}

#[path = "uninstall_history.rs"]
mod uninstall_history;
pub struct StorageSection {
    history: uninstall_history::Panel,
    app_store: Entity<AppStore>,
    download_dir_input: Entity<InputState>,
    portable_dir_input: Entity<InputState>,
    scan_dirs: Vec<CustomScanDirEntry>,
    loaded_dirs: bool,
    dirs_revision: u64,
    loading_dirs: bool,
    show_custom_dirs: bool,
    notice: Entity<FeedbackState>,
    backup_notice: Entity<FeedbackState>,
    _subs: Vec<Subscription>,
}

impl StorageSection {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (init_dl, init_portable) = {
            let s = &app_store.read(cx).library.settings;
            (s.download_dir.clone(), s.portable_dir.clone())
        };
        let download_dir_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(DEFAULT_DOWNLOAD_PLACEHOLDER);
            let val = if init_dl.trim().is_empty() {
                DEFAULT_DOWNLOAD_PLACEHOLDER.to_string()
            } else {
                init_dl
            };
            st.set_value(val, window, cx);
            st
        });
        let portable_dir_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(DEFAULT_PORTABLE_PLACEHOLDER);
            let val = if init_portable.trim().is_empty() {
                DEFAULT_PORTABLE_PLACEHOLDER.to_string()
            } else {
                init_portable
            };
            st.set_value(val, window, cx);
            st
        });

        let notice = cx.new(|_| FeedbackState::new());
        let backup_notice = cx.new(|_| FeedbackState::new());
        let subs = vec![
            cx.observe(&app_store, |this, store, cx| {
                this.refresh_history(store.read(cx).library.history_revision, cx)
            }),
            cx.observe(&notice, |_, _, cx| cx.notify()),
            cx.observe(&backup_notice, |_, _, cx| cx.notify()),
            cx.subscribe(&download_dir_input, |this, state, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().trim().to_string();
                    this.save_dir_setting("download_dir", &val, cx);
                }
            }),
            cx.subscribe(&portable_dir_input, |this, state, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let val = state.read(cx).value().trim().to_string();
                    this.save_dir_setting("portable_dir", &val, cx);
                }
            }),
            cx.subscribe_in(
                &app_store,
                window,
                |this, store, ev: &AppEvent, window, cx| {
                    if matches!(ev, AppEvent::ImportedSettingsReady) {
                        let s = store.read(cx).library.settings.clone();
                        let dl = if s.download_dir.trim().is_empty() {
                            DEFAULT_DOWNLOAD_PLACEHOLDER.to_string()
                        } else {
                            s.download_dir
                        };
                        let pt = if s.portable_dir.trim().is_empty() {
                            DEFAULT_PORTABLE_PLACEHOLDER.to_string()
                        } else {
                            s.portable_dir
                        };
                        this.download_dir_input
                            .update(cx, |i, cx| i.set_value(dl, window, cx));
                        this.portable_dir_input
                            .update(cx, |i, cx| i.set_value(pt, window, cx));
                        this.reload_scan_dirs(cx);
                        cx.notify();
                    }
                },
            ),
        ];
        let mut sec = Self {
            history: Default::default(),
            app_store,
            download_dir_input,
            portable_dir_input,
            scan_dirs: Vec::new(),
            loaded_dirs: false,
            dirs_revision: 0,
            loading_dirs: false,
            show_custom_dirs: false,
            notice,
            backup_notice,
            _subs: subs,
        };
        sec.reload_scan_dirs(cx);
        sec
    }

    fn save_dir_setting(&mut self, setting_key: &'static str, value: &str, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.clear(cx));
        let res = self
            .app_store
            .update(cx, |s, cx| s.save_setting(setting_key, value, None, cx));
        if let Err(err) = res {
            self.show_error("settings.persist_failed", &err, cx);
        }
        cx.notify();
    }

    pub fn reload_scan_dirs(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.loaded_dirs = true;
        self.loading_dirs = true;
        self.dirs_revision = self.dirs_revision.wrapping_add(1);
        let revision = self.dirs_revision;
        let core = Arc::clone(&global.core);
        let scanner = core.scanner();
        spawn_core(
            cx,
            async move { core.blocking(move || scanner.list_custom_scan_dirs()).await },
            move |section, result, cx| {
                if section.dirs_revision == revision {
                    section.loading_dirs = false;
                    if let Ok(entries) = result {
                        section.scan_dirs = entries;
                    }
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn pick_setting_dir(
        &mut self,
        setting_key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_handle = window.window_handle();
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
                    let _ = cx.update_window(window_handle, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            let target = if setting_key == "download_dir" {
                                &this.download_dir_input
                            } else {
                                &this.portable_dir_input
                            };
                            target.update(cx, |i, cx| i.set_value(dir_str.clone(), window, cx));
                            this.save_dir_setting(setting_key, &dir_str, cx);
                        });
                    });
                }
            }
        })
        .detach();
    }

    fn pick_add_scan_dir(&mut self, cx: &mut Context<Self>) {
        if self.loading_dirs || self.scan_dirs.len() >= MAX_CUSTOM_SCAN_DIRS {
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
                        this.show_custom_dirs = true;
                        this.save_scan_dirs(dirs, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn remove_scan_dir(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.loading_dirs {
            return;
        }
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
        let scanner = core.scanner();
        let pending = global.writes.enqueue(
            &global.tokio,
            core,
            "setting:custom_scan_dirs".to_owned(),
            move || scanner.save_custom_scan_dirs(&dirs),
        );
        self.loading_dirs = true;
        self.dirs_revision = self.dirs_revision.wrapping_add(1);
        let revision = self.dirs_revision;
        self.notice.update(cx, |n, cx| n.clear(cx));
        cx.spawn(async move |this, cx| {
            let Ok(result) = pending.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.dirs_revision != revision {
                    return;
                }
                this.loading_dirs = false;
                match result {
                    Ok(entries) => {
                        this.scan_dirs = entries;
                    }
                    Err(err) => {
                        this.notice
                            .update(cx, |n, cx| n.show(err.to_string(), NoticeTone::Error, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_error(&self, key: &str, err: &str, cx: &mut Context<Self>) {
        let msg = t_args(Locale::current(cx), key, &[("error", err)]);
        self.notice
            .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
    }
}

impl Render for StorageSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded_dirs {
            self.reload_scan_dirs(cx);
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let theme = &theme;
        let palette = &theme.palette;

        let dir_row = |button_id: &'static str,
                       label_key: &'static str,
                       picker_key: &'static str,
                       input: &Entity<InputState>,
                       setting_key: &'static str,
                       cx: &mut Context<Self>| {
            let label = t(locale, label_key);
            SettingsRow::new(label).control(
                SettingsField::new(input, label).action(
                    SettingsButton::icon_only(
                        button_id,
                        YeziIcon::FolderOpen,
                        t(locale, picker_key),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_setting_dir(setting_key, window, cx);
                    })),
                ),
            )
        };

        let scan_dirs = self.scan_dirs.iter().enumerate().map(|(ix, entry)| {
            h_flex()
                .id(("scan-dir-row", ix))
                .w_full()
                .gap(px(8.0))
                .mr(px(-7.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_secondary)
                        .child(entry.path.clone()),
                )
                .when(!entry.exists, |row| {
                    row.child(StatusTag::new(t(locale, "custom_scan_dirs.missing")).bordered(true))
                })
                .child(
                    SettingsButton::icon_only(
                        ("scan-dir-del", ix),
                        YeziIcon::Trash2,
                        t(locale, "custom_scan_dirs.remove"),
                    )
                    .disabled(self.loading_dirs)
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_scan_dir(ix, cx))),
                )
        });
        let scan_row = SettingsRow::new(t(locale, "settings.custom_scan_dirs"))
            .count(self.scan_dirs.len())
            .icon_button(
                SettingsButton::icon_only(
                    "settings-add-scan-dir",
                    YeziIcon::FolderPlus,
                    t(locale, "custom_scan_dirs.add"),
                )
                .disabled(self.scan_dirs.len() >= MAX_CUSTOM_SCAN_DIRS)
                .on_click(cx.listener(|this, _, _, cx| this.pick_add_scan_dir(cx))),
            )
            .icon_button(
                SettingsButton::disclosure(
                    "settings-toggle-scan-dirs",
                    self.show_custom_dirs,
                    locale,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_custom_dirs = !this.show_custom_dirs;
                    cx.notify();
                })),
            )
            .when(self.show_custom_dirs, |row| {
                if self.scan_dirs.is_empty() {
                    row.details(settings_note(t(locale, "custom_scan_dirs.empty"), theme))
                } else {
                    row.details(v_flex().w_full().gap(px(2.0)).children(scan_dirs))
                }
            });

        let card_body = v_flex()
            .w_full()
            .child(
                dir_row(
                    "dl-dir-browse",
                    "settings.download_dir",
                    "settings.select_download_dir",
                    &self.download_dir_input,
                    "download_dir",
                    cx,
                )
                .first(),
            )
            .child(dir_row(
                "portable-dir-browse",
                "settings.portable_dir",
                "settings.select_portable_dir",
                &self.portable_dir_input,
                "portable_dir",
                cx,
            ))
            .child(scan_row)
            .child(self.history_panel(cx))
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(settings_notice(entry.tone, entry.text))
            });

        settings_section(
            "settings-section-storage",
            t(locale, "settings.storage_paths"),
            false,
            theme,
            card_body,
        )
    }
}

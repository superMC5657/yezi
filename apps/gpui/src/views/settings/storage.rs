//! 设置第 3 节：存储与安装（`StorageSection`）：
//! 下载目录、便携版目录、共享目录（GPUI 原生目录选择器）、自定义扫描目录管理（最多 20 条，含不存在警示），以及末行的记录与备份。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::settings_row::{
    settings_actions, settings_note, settings_notice, settings_section, SettingsField, SettingsRow,
};
use crate::components::{ActionButton, FeedbackState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppSettings, AppStore};
use crate::theme::{NoticeTone, YeziTheme};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window,
};
use gpui_component::button::Button;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Sizable as _};
use std::sync::Arc;
use yezi_core::installer::paths::DEFAULT_SHARED_DIR;
use yezi_core::scanner::scan_dirs::CustomScanDirEntry;

const MAX_CUSTOM_SCAN_DIRS: usize = 20;

/// 用一个输入框加目录选择器设置的目录。
#[derive(Clone, Copy, PartialEq, Eq)]
enum DirSetting {
    Download,
    Portable,
    Shared,
}

impl DirSetting {
    const ALL: [Self; 3] = [Self::Download, Self::Portable, Self::Shared];

    const fn key(self) -> &'static str {
        match self {
            Self::Download => "download_dir",
            Self::Portable => "portable_dir",
            Self::Shared => "shared_dir",
        }
    }

    const fn label_key(self) -> &'static str {
        match self {
            Self::Download => "settings.download_dir",
            Self::Portable => "settings.portable_dir",
            Self::Shared => "settings.shared_dir",
        }
    }

    const fn picker_key(self) -> &'static str {
        match self {
            Self::Download => "settings.select_download_dir",
            Self::Portable => "settings.select_portable_dir",
            Self::Shared => "settings.select_shared_dir",
        }
    }

    const fn button_id(self) -> &'static str {
        match self {
            Self::Download => "dl-dir-browse",
            Self::Portable => "portable-dir-browse",
            Self::Shared => "shared-dir-browse",
        }
    }

    const fn placeholder(self) -> &'static str {
        match self {
            Self::Download => "~/Downloads",
            Self::Portable => r"%LOCALAPPDATA%\Programs\yezi-apps",
            Self::Shared => DEFAULT_SHARED_DIR,
        }
    }

    /// 输入框里显示的值；没有设置时显示默认目录。
    fn shown(self, settings: &AppSettings) -> &str {
        let value = match self {
            Self::Download => &settings.download_dir,
            Self::Portable => &settings.portable_dir,
            Self::Shared => &settings.shared_dir,
        };
        if value.trim().is_empty() {
            self.placeholder()
        } else {
            value
        }
    }
}

struct DirInput {
    setting: DirSetting,
    input: Entity<InputState>,
    group: gpui::FocusHandle,
    shown: String,
}

impl DirInput {
    fn sync(
        &mut self,
        store: &Entity<AppStore>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<StorageSection>,
    ) {
        let next = self.setting.shown(&store.read(cx).library.settings);
        if !force && self.shown == next {
            return;
        }
        // 写入失败会让 store 回滚。期间用户又输入了新路径时，保留正在编辑的内容。
        let current = self.input.read(cx).value();
        let replace = force || current.as_ref() == self.shown;
        self.shown = next.to_owned();
        if replace && current.as_ref() != self.shown {
            self.input
                .update(cx, |i, cx| i.set_value(self.shown.clone(), window, cx));
        }
    }
}

pub fn matches_storage_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {} {}",
        t(locale, "settings.storage_paths"),
        t(locale, "settings.download_dir"),
        t(locale, "settings.portable_dir"),
        t(locale, "settings.shared_dir"),
        t(locale, "settings.custom_scan_dirs"),
        t(locale, "custom_scan_dirs.add"),
        t(locale, "uninstall_review.history"),
        "download portable shared bin storage scan dir path",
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
    dir_inputs: [DirInput; 3],
    scan_dirs: Vec<CustomScanDirEntry>,
    loaded_dirs: bool,
    dirs_revision: u64,
    loading_dirs: bool,
    show_custom_dirs: bool,
    notice: Entity<FeedbackState>,
    backup_notice: Entity<FeedbackState>,
    _subs: Vec<Subscription>,
}

struct DirectoryEditor(gpui::WeakEntity<StorageSection>);
impl gpui::Global for DirectoryEditor {}

/// Close and application quit can bypass the normal focus-out dispatch.
pub(crate) fn commit_focused_directory(window: &mut Window, cx: &mut gpui::App) {
    let Some(editor) = cx
        .try_global::<DirectoryEditor>()
        .and_then(|editor| editor.0.upgrade())
    else {
        return;
    };
    editor.update(cx, |section, cx| {
        if let Some(ix) = section
            .dir_inputs
            .iter()
            .position(|field| field.group.contains_focused(window, cx))
        {
            section.commit_dir(ix, window, cx);
        }
    });
}

impl StorageSection {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = DirectoryEditor(cx.weak_entity());
        cx.set_global(editor);
        let settings = app_store.read(cx).library.settings.clone();
        let dir_inputs = DirSetting::ALL.map(|dir| {
            let shown = dir.shown(&settings).to_owned();
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(dir.placeholder());
                input.set_value(shown.clone(), window, cx);
                input
            });
            DirInput {
                setting: dir,
                group: cx.focus_handle(),
                input,
                shown,
            }
        });

        let notice = cx.new(|_| FeedbackState::new());
        let backup_notice = cx.new(|_| FeedbackState::new());
        let mut subs = vec![
            cx.observe_in(&app_store, window, |this, store, window, cx| {
                for field in &mut this.dir_inputs {
                    field.sync(&store, false, window, cx);
                }
                this.refresh_history(store.read(cx).library.history_revision, cx)
            }),
            cx.observe(&notice, |_, _, cx| cx.notify()),
            cx.observe(&backup_notice, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &app_store,
                window,
                |this, store, ev: &AppEvent, window, cx| {
                    if matches!(ev, AppEvent::ImportedSettingsReady) {
                        for field in &mut this.dir_inputs {
                            field.sync(store, false, window, cx);
                        }
                        this.reload_scan_dirs(cx);
                        cx.notify();
                    } else if matches!(ev, AppEvent::CustomScanDirsChanged) {
                        this.reload_scan_dirs(cx);
                    }
                },
            ),
        ];
        for (ix, field) in dir_inputs.iter().enumerate() {
            // 输入框与浏览按钮共用焦点范围，切到按钮时不提交半截路径。
            subs.push(
                cx.on_focus_out(&field.group, window, move |this, _, window, cx| {
                    this.commit_dir(ix, window, cx);
                }),
            );
            subs.push(cx.subscribe_in(
                &field.input,
                window,
                move |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.commit_dir(ix, window, cx);
                    }
                },
            ));
        }
        let mut sec = Self {
            history: Default::default(),
            app_store,
            dir_inputs,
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

    fn commit_dir(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let field = &self.dir_inputs[ix];
        let val = field.input.read(cx).value();
        if val.as_ref() != field.shown {
            self.save_dir_setting(ix, val.trim(), window, cx);
        }
    }

    fn save_dir_setting(
        &mut self,
        ix: usize,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = &mut self.dir_inputs[ix];
        self.notice.update(cx, |n, cx| n.clear(cx));
        let res = self.app_store.update(cx, |s, cx| {
            s.save_setting(field.setting.key(), value, None, cx)
        });
        field.sync(&self.app_store, true, window, cx);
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

    fn pick_setting_dir(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.dir_inputs[ix].sync(&self.app_store, true, window, cx);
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
                            this.save_dir_setting(ix, &dir_str, window, cx);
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
                        let mut dirs: Vec<String> =
                            this.scan_dirs.iter().map(|d| d.path.clone()).collect();
                        let dir = dir.display().to_string();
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

    fn remove_scan_dir(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.loading_dirs {
            return;
        }
        let dirs: Vec<String> = self
            .scan_dirs
            .iter()
            .filter(|d| d.path != path)
            .map(|d| d.path.clone())
            .collect();
        if dirs.len() != self.scan_dirs.len() {
            self.save_scan_dirs(dirs, cx);
        }
    }

    fn save_scan_dirs(&mut self, dirs: Vec<String>, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let scanner = core.scanner();
        let previous: Vec<_> = self.scan_dirs.iter().map(|d| d.path.clone()).collect();
        let pending = global.writes.enqueue(
            &global.tokio,
            core,
            "setting:custom_scan_dirs".to_owned(),
            move || scanner.save_custom_scan_dirs(&dirs, &previous),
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

        let dir_rows = self
            .dir_inputs
            .iter()
            .enumerate()
            .map(|(ix, field)| {
                let dir = field.setting;
                let label = t(locale, dir.label_key());
                let browse = ActionButton::icon_only(
                    dir.button_id(),
                    YeziIcon::FolderOpen,
                    t(locale, dir.picker_key()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_setting_dir(ix, window, cx);
                }));
                let row = SettingsRow::new(label).control(
                    div()
                        .track_focus(&field.group)
                        .capture_key_down(cx.listener(
                            move |this, ev: &gpui::KeyDownEvent, window, cx| {
                                if ev.keystroke.key == "escape" {
                                    this.dir_inputs[ix].sync(&this.app_store, true, window, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .child(SettingsField::new(&field.input, label).action(browse)),
                );
                if ix == 0 {
                    row.first()
                } else {
                    row
                }
            })
            .collect::<Vec<_>>();

        let scan_dirs = self.scan_dirs.iter().enumerate().map(|(ix, entry)| {
            let path = entry.path.clone();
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
                    ActionButton::icon_only(
                        ("scan-dir-del", ix),
                        YeziIcon::Trash2,
                        t(locale, "custom_scan_dirs.remove"),
                    )
                    .disabled(self.loading_dirs)
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_scan_dir(&path, cx))),
                )
        });
        let scan_row = SettingsRow::new(t(locale, "settings.custom_scan_dirs"))
            .count(self.scan_dirs.len())
            .icon_button(
                ActionButton::icon_only(
                    "settings-add-scan-dir",
                    YeziIcon::FolderPlus,
                    t(locale, "custom_scan_dirs.add"),
                )
                .disabled(self.scan_dirs.len() >= MAX_CUSTOM_SCAN_DIRS)
                .on_click(cx.listener(|this, _, _, cx| this.pick_add_scan_dir(cx))),
            )
            .icon_button(
                ActionButton::disclosure(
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
            .children(dir_rows)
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;

    fn open(cx: &mut TestAppContext) -> (Entity<StorageSection>, VisualTestContext) {
        let (section, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = cx.new(|cx| AppStore::new(cx));
                AppStore::install_global(cx, store.clone());
                let section = cx.new(|cx| StorageSection::new(store, window, cx));
                (section.clone(), Root::new(section, window, cx))
            });
        (section, VisualTestContext::from_window(handle.into(), cx))
    }

    #[gpui::test]
    fn close_commits_focused_directory_through_the_setting_queue(cx: &mut TestAppContext) {
        let (section, mut vcx) = open(cx);
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let input = section.read(cx).dir_inputs[0].input.clone();
            window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
            input.update(cx, |i, cx| i.set_value("edited", window, cx));
            commit_focused_directory(window, cx);
            // No runtime is installed. A commit must surface the enqueue failure.
            assert!(section.read(cx).notice.read(cx).feedback().is_some());
        });
    }

    #[gpui::test]
    fn escape_and_cancelled_picker_discard_the_draft_before_blur(cx: &mut TestAppContext) {
        let (section, mut vcx) = open(cx);
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        for (ix, button) in ["dl-dir-browse", "portable-dir-browse", "shared-dir-browse"]
            .into_iter()
            .enumerate()
        {
            for picker in [false, true] {
                vcx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    let input = section.read(cx).dir_inputs[ix].input.clone();
                    window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
                    input.update(cx, |i, cx| i.set_value("unfinished", window, cx));
                });
                if picker {
                    let at = vcx.debug_bounds(button).unwrap().center();
                    vcx.simulate_click(at, gpui::Modifiers::none());
                    assert!(vcx.did_prompt_for_paths());
                    vcx.simulate_path_prompt_response(|_| None);
                } else {
                    vcx.simulate_keystrokes("escape");
                }
                let at = vcx
                    .debug_bounds("settings-toggle-scan-dirs")
                    .unwrap()
                    .center();
                vcx.simulate_click(at, gpui::Modifiers::none());
                vcx.run_until_parked();
                vcx.update(|_, cx| {
                    let s = section.read(cx);
                    let field = &s.dir_inputs[ix];
                    assert_eq!(field.input.read(cx).value().as_ref(), field.shown);
                    assert!(s.notice.read(cx).feedback().is_none(), "unexpected save");
                });
            }
        }
    }

    #[gpui::test]
    fn imported_settings_preserve_unsubmitted_directory_edits(cx: &mut TestAppContext) {
        let (section, mut vcx) = open(cx);
        vcx.update(|window, cx| {
            let state = section.read(cx);
            let input = state.dir_inputs[2].input.clone();
            let store = state.app_store.clone();
            input.update(cx, |i, cx| i.set_value("editing", window, cx));
            store.update(cx, |s, cx| {
                s.library.settings.download_dir = "imported".to_owned();
                cx.emit(AppEvent::ImportedSettingsReady);
            });
        });
        vcx.update(|_, cx| {
            let fields = &section.read(cx).dir_inputs;
            assert_eq!(fields[0].input.read(cx).value().as_ref(), "imported");
            assert_eq!(fields[2].input.read(cx).value().as_ref(), "editing");
        });
    }

    #[gpui::test]
    fn cached_directory_edits_preserve_changes_from_import_modal(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let temp = tempfile::tempdir().unwrap();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(temp.path().to_owned());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let [a, b, c] = ["a", "b", "c"].map(|s| temp.path().join(s).display().to_string());
        core.scanner()
            .save_custom_scan_dirs(std::slice::from_ref(&a), &[])
            .unwrap();
        cx.update(|cx| YeziGlobal::init(cx, core.clone(), tokio));
        let (section, mut vcx) = open(cx);
        crate::test_support::wait_until(&vcx, |cx| !section.read(cx).loading_dirs);
        core.scanner()
            .save_custom_scan_dirs(&[a.clone(), b.clone()], std::slice::from_ref(&a))
            .unwrap();
        vcx.update(|_, cx| {
            section.update(cx, |s, cx| {
                assert_eq!(s.scan_dirs.len(), 1);
                s.save_scan_dirs(vec![a.clone(), c.clone()], cx)
            })
        });
        crate::test_support::wait_until(&vcx, |cx| !section.read(cx).loading_dirs);
        let dirs = core.scanner().list_custom_scan_dirs().unwrap();
        assert_eq!(
            dirs.into_iter().map(|d| d.path).collect::<Vec<_>>(),
            [a, b, c]
        );
    }

    #[gpui::test]
    fn rejected_directory_edit_restores_the_displayed_value_immediately(cx: &mut TestAppContext) {
        let (section, mut vcx) = open(cx);
        vcx.update(|window, cx| {
            section.update(cx, |s, cx| {
                for ix in 0..s.dir_inputs.len() {
                    let input = s.dir_inputs[ix].input.clone();
                    let original = input.read(cx).value();
                    input.update(cx, |i, cx| i.set_value("rejected", window, cx));
                    // No runtime is installed, so enqueue fails synchronously.
                    s.save_dir_setting(ix, "rejected", window, cx);
                    assert_eq!(input.read(cx).value(), original);
                    assert!(s.notice.read(cx).feedback().is_some());
                }
            });
        });
    }

    #[gpui::test]
    fn failed_shared_dir_write_rolls_back_without_overwriting_new_typing(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let saved = dir.path().join("saved").display().to_string();
        let rejected = dir.path().join("rejected").display().to_string();
        let edited = dir.path().join("editing").display().to_string();
        {
            let db = core.state.db().unwrap();
            db.set_setting("shared_dir", &saved).unwrap();
            db.exec_write(
                "CREATE TRIGGER reject_shared_dir BEFORE UPDATE ON user_settings
                 WHEN NEW.key = 'shared_dir'
                 BEGIN SELECT RAISE(ABORT, 'fixture refused directory'); END",
                [],
            )
            .unwrap();
        }
        cx.update(|cx| YeziGlobal::init(cx, core.clone(), tokio));
        let (section, mut vcx) = open(cx);
        let ix = DirSetting::ALL
            .iter()
            .position(|d| *d == DirSetting::Shared)
            .unwrap();
        for typing in [false, true] {
            vcx.update(|window, cx| {
                section.update(cx, |s, cx| {
                    let input = s.dir_inputs[ix].input.clone();
                    assert_eq!(input.read(cx).value().as_ref(), saved);
                    s.save_dir_setting(ix, &rejected, window, cx);
                    assert_eq!(input.read(cx).value().as_ref(), rejected);
                    if typing {
                        input.update(cx, |i, cx| i.set_value(edited.clone(), window, cx));
                    }
                });
            });
            crate::test_support::wait_until(&vcx, |cx| {
                section
                    .read(cx)
                    .app_store
                    .read(cx)
                    .library
                    .settings
                    .shared_dir
                    == saved
            });
            vcx.update(|_, cx| {
                let field = &section.read(cx).dir_inputs[ix];
                let expected = if typing {
                    edited.as_str()
                } else {
                    saved.as_str()
                };
                assert_eq!(field.input.read(cx).value().as_ref(), expected);
            });
            assert_eq!(
                core.state
                    .db()
                    .unwrap()
                    .get_setting("shared_dir")
                    .unwrap()
                    .as_deref(),
                Some(saved.as_str())
            );
        }
    }
}

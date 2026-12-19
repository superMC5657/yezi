//! 设置第 6 节：数据与备份（`DataBackupSection`）：
//! 导出应用列表、导出用户数据备份（明确不含 `github_token` / `github_oauth_token`）、
//! 导入用户数据并触发 `AppEvent::DataImported`、诊断日志目录打开与脱敏诊断日志包导出。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::settings::{
    settings_col_row, settings_fill_button, settings_row_label, settings_section,
};
use gpui::{
    prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Styled as _, Subscription, Window,
};
use gpui_component::h_flex;
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::models::ImportUserDataResult;
use yezi_core::z_log::{export_log_bundle, log_dir};

pub fn matches_data_backup_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        t(locale, "settings.data_management"),
        t(locale, "settings.export_apps"),
        t(locale, "settings.export_user_data"),
        t(locale, "settings.import_user_data"),
        t(locale, "settings.log_dir_label"),
        t(locale, "zlog.export"),
        "backup export import json log bundle token",
        "数据 管理 备份 导出 导入 日志",
    )
    .to_lowercase();
    hay.contains(&q)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BusyAction {
    ExportApps,
    ExportBackup,
    ImportBackup,
    ExportLogs,
}

fn import_notice(locale: Locale, summary: &ImportUserDataResult) -> (String, NoticeTone) {
    let partial = summary.custom_apps_invalid
        || summary.custom_apps_skipped > 0
        || summary.custom_apps_failed > 0;
    let (key, tone) = if partial {
        ("backup.import_partial", NoticeTone::Warning)
    } else {
        ("backup.import_success", NoticeTone::Success)
    };
    let settings = if summary.settings_applied > 0 {
        t(locale, "backup.settings_applied")
    } else {
        t(locale, "backup.settings_unchanged")
    };
    let mut message = t_args(
        locale,
        key,
        &[
            ("fav", &summary.favorites_added.to_string()),
            ("watch", &summary.watched_added.to_string()),
            ("settings", settings),
        ],
    );
    if summary.custom_apps_invalid {
        message.push_str(t(locale, "backup.custom_invalid"));
    } else if partial {
        message.push_str(&t_args(
            locale,
            "backup.custom_partial",
            &[
                ("restored", &summary.custom_apps_restored.to_string()),
                ("skipped", &summary.custom_apps_skipped.to_string()),
                ("failed", &summary.custom_apps_failed.to_string()),
            ],
        ));
    } else if summary.custom_apps_restored > 0 {
        let restored = summary.custom_apps_restored.to_string();
        message.push_str(&t_args(
            locale,
            "backup.custom_suffix",
            &[("restored", &restored), ("total", &restored)],
        ));
    }
    (message, tone)
}

pub struct DataBackupSection {
    app_store: Entity<AppStore>,
    busy: Option<BusyAction>,
    notice: Entity<FeedbackState>,
    _sub: Subscription,
}

impl DataBackupSection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let notice = cx.new(|_| FeedbackState::new());
        let sub = cx.observe(&notice, |_, _, cx| cx.notify());
        Self {
            app_store,
            busy: None,
            notice,
            _sub: sub,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let default_dir = global.core.paths.data_dir.clone();
        let rx = cx.prompt_for_new_path(&default_dir, Some("yezi-backup.json"));
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(dest))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.run_export_backup(dest, cx);
                });
            }
        })
        .detach();
    }

    fn run_export_backup(&mut self, dest: PathBuf, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let (fav_count, watch_count) = {
            let s = self.app_store.read(cx);
            (s.library.favorite_ids.len(), s.library.watched_ids.len())
        };
        self.busy = Some(BusyAction::ExportBackup);
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().export_backup_to(&dest) },
            move |this, res, cx| {
                this.busy = None;
                let locale = Locale::current(cx);
                match res {
                    Ok(saved) => {
                        let p = saved.display().to_string();
                        let fav_s = fav_count.to_string();
                        let watch_s = watch_count.to_string();
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(
                                    locale,
                                    "backup.export_success",
                                    &[
                                        ("fav", fav_s.as_str()),
                                        ("watch", watch_s.as_str()),
                                        ("path", p.as_str()),
                                    ],
                                ),
                                NoticeTone::Success,
                                cx,
                            )
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(locale, "backup.export_failed", &[("error", msg.as_str())]),
                                NoticeTone::Error,
                                cx,
                            )
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn export_apps_list(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let default_dir = global.core.paths.data_dir.clone();
        let rx = cx.prompt_for_new_path(&default_dir, Some("yezi-apps.json"));
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(dest))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    let Some(global) = YeziGlobal::try_global(cx) else {
                        return;
                    };
                    let core = Arc::clone(&global.core);
                    this.busy = Some(BusyAction::ExportApps);
                    cx.notify();
                    spawn_core(
                        cx,
                        async move {
                            let Some(raw) = core.installer().installed_inventory_json().await?
                            else {
                                return Ok(None);
                            };
                            core.social().export_raw_backup_to(&dest, raw).map(Some)
                        },
                        |this, res, cx| {
                            this.busy = None;
                            let locale = Locale::current(cx);
                            match res {
                                Ok(None) => this.notice.update(cx, |n, cx| {
                                    n.show(t(locale, "backup.apps_empty"), NoticeTone::Warning, cx)
                                }),
                                Ok(Some(path)) => {
                                    this.notice.update(cx, |n, cx| {
                                        n.show(
                                            t_args(
                                                locale,
                                                "backup.apps_export_success",
                                                &[("path", path.as_str())],
                                            ),
                                            NoticeTone::Success,
                                            cx,
                                        )
                                    });
                                }
                                Err(err) => {
                                    let msg = err.to_string();
                                    this.notice.update(cx, |n, cx| {
                                        n.show(
                                            t_args(
                                                locale,
                                                "backup.export_failed",
                                                &[("error", msg.as_str())],
                                            ),
                                            NoticeTone::Error,
                                            cx,
                                        )
                                    });
                                }
                            }
                            cx.notify();
                        },
                    )
                    .detach();
                });
            }
        })
        .detach();
    }

    fn import_backup(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(file) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.run_import_backup(file, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn run_import_backup(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.busy = Some(BusyAction::ImportBackup);
        cx.notify();

        spawn_core(
            cx,
            async move {
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| yezi_core::error::AppError::Message(e.to_string()))?;
                core.social().import_user_data(&raw)
            },
            |this, res, cx| {
                this.busy = None;
                let locale = Locale::current(cx);
                match res {
                    Ok(summary) => {
                        let (message, tone) = import_notice(locale, &summary);
                        this.notice.update(cx, |n, cx| n.show(message, tone, cx));
                        this.app_store.update(cx, |s, cx| {
                            s.reload_catalog_and_custom(cx);
                            s.trigger_app_event(AppEvent::DataImported, cx);
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(locale, "backup.import_failed", &[("error", msg.as_str())]),
                                NoticeTone::Error,
                                cx,
                            )
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn open_logs_folder(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let dir = log_dir(&core.paths);
        let installer = core.installer();
        spawn_core(
            cx,
            async move { core.blocking(move || installer.open_folder(&dir)).await },
            |this, result, cx| {
                if let Err(error) = result {
                    this.notice.update(cx, |n, cx| {
                        n.show(
                            t_args(
                                Locale::current(cx),
                                "zlog.open_failed",
                                &[("error", &error.to_string())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    });
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn export_logs(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let default_dir = global.core.paths.data_dir.clone();
        let rx = cx.prompt_for_new_path(&default_dir, Some("yezi-diagnostic-logs.zip"));
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(dest))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    let Some(global) = YeziGlobal::try_global(cx) else {
                        return;
                    };
                    let src_dir = log_dir(&global.core.paths);
                    this.busy = Some(BusyAction::ExportLogs);
                    cx.notify();
                    spawn_core(
                        cx,
                        async move { export_log_bundle(&src_dir, &dest) },
                        |this, res, cx| {
                            this.busy = None;
                            let locale = Locale::current(cx);
                            match res {
                                Ok(saved) => {
                                    let p = saved.display().to_string();
                                    this.notice.update(cx, |n, cx| {
                                        n.show(
                                            t_args(
                                                locale,
                                                "zlog.export_success",
                                                &[("path", p.as_str())],
                                            ),
                                            NoticeTone::Success,
                                            cx,
                                        )
                                    });
                                }
                                Err(err) => {
                                    let msg = err.to_string();
                                    this.notice.update(cx, |n, cx| {
                                        n.show(
                                            t_args(
                                                locale,
                                                "zlog.export_failed",
                                                &[("error", msg.as_str())],
                                            ),
                                            NoticeTone::Error,
                                            cx,
                                        )
                                    });
                                }
                            }
                            cx.notify();
                        },
                    )
                    .detach();
                });
            }
        })
        .detach();
    }
}

impl Render for DataBackupSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let any_busy = self.is_busy();
        let installed_empty = self.app_store.read(cx).library.installed_apps.is_empty();

        let card_body = settings_col_row(true, 8.0, theme)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        settings_row_label(t(locale, "settings.export_and_backup_title"), theme)
                            .whitespace_nowrap(),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.0))
                            .child(settings_fill_button(
                                "settings-export-apps",
                                Some(if self.busy == Some(BusyAction::ExportApps) {
                                    YeziIcon::RotateCcw
                                } else {
                                    YeziIcon::FileJson
                                }),
                                t(locale, "settings.export_apps"),
                                installed_empty || any_busy,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.export_apps_list(cx);
                                }),
                            ))
                            .child(settings_fill_button(
                                "settings-export-backup",
                                Some(if self.busy == Some(BusyAction::ExportBackup) {
                                    YeziIcon::RotateCcw
                                } else {
                                    YeziIcon::FileOutput
                                }),
                                if self.busy == Some(BusyAction::ExportBackup) {
                                    t(locale, "backup.exporting")
                                } else {
                                    t(locale, "settings.export_user_data")
                                },
                                any_busy,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.export_backup(cx);
                                }),
                            ))
                            .child(settings_fill_button(
                                "settings-import-backup",
                                Some(if self.busy == Some(BusyAction::ImportBackup) {
                                    YeziIcon::RotateCcw
                                } else {
                                    YeziIcon::FileInput
                                }),
                                if self.busy == Some(BusyAction::ImportBackup) {
                                    t(locale, "backup.importing")
                                } else {
                                    t(locale, "settings.import_user_data")
                                },
                                any_busy,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.import_backup(cx);
                                }),
                            ))
                            .child(settings_fill_button(
                                "settings-export-logs",
                                Some(if self.busy == Some(BusyAction::ExportLogs) {
                                    YeziIcon::RotateCcw
                                } else {
                                    YeziIcon::FileArchive
                                }),
                                if self.busy == Some(BusyAction::ExportLogs) {
                                    t(locale, "zlog.exporting")
                                } else {
                                    t(locale, "zlog.export")
                                },
                                any_busy,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.export_logs(cx);
                                }),
                            ))
                            .child(settings_fill_button(
                                "settings-open-log-dir",
                                Some(YeziIcon::FolderOpen),
                                t(locale, "zlog.open_folder"),
                                any_busy,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.open_logs_folder(cx);
                                }),
                            )),
                    ),
            )
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            });

        settings_section(
            "settings-section-data-backup",
            t(locale, "settings.data_management"),
            false,
            theme,
            card_body,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{import_notice, ImportUserDataResult, Locale, NoticeTone};
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

    #[tokio::test]
    async fn tauri_fixture_restores_once_and_reports_partial_import() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        let core = CoreRuntime::bootstrap(opts).unwrap();
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../tests/fixtures/backup-v1.json"))
                .unwrap();
        let mut backup = fixture["backup"].clone();
        let entries = backup["custom_apps"].as_array_mut().unwrap();
        entries.extend(
            fixture["invalid_entries"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        entries.push(fixture["blocked_entry"].clone());
        {
            let db = core.state.db().unwrap();
            db.exec_write(
                "CREATE TRIGGER reject_backup_app BEFORE INSERT ON custom_apps
                WHEN NEW.id = 'owner/blocked' BEGIN SELECT RAISE(ABORT, 'blocked'); END",
                [],
            )
            .unwrap();
        }
        let result = core.social().import_user_data(&backup.to_string()).unwrap();
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            fixture["partial_result"]
        );
        let (message, tone) = import_notice(Locale::ZhCn, &result);
        assert_eq!(tone, NoticeTone::Warning);
        assert!(message.contains("部分导入"));
        assert!(message.contains("已恢复 1 · 无效跳过 2 · 保存失败 1"));
        let (message, tone) = import_notice(Locale::EnUs, &result);
        assert_eq!(tone, NoticeTone::Warning);
        assert!(message.contains("1 restored · 2 invalid and skipped · 1 failed to save"));
    }

    #[test]
    fn import_feedback_distinguishes_legacy_complete_and_invalid_sections() {
        let mut summary = ImportUserDataResult::default();
        let (text, tone) = import_notice(Locale::EnUs, &summary);
        assert_eq!(tone, NoticeTone::Success);
        assert!(!text.contains("drafts"));
        summary.custom_apps_invalid = true;
        let (text, tone) = import_notice(Locale::EnUs, &summary);
        assert_eq!(tone, NoticeTone::Warning);
        assert!(text.contains("invalid draft list"));
        summary.custom_apps_invalid = false;
        summary.custom_apps_restored = 2;
        let (text, tone) = import_notice(Locale::EnUs, &summary);
        assert_eq!(tone, NoticeTone::Success);
        assert!(text.contains("drafts 2/2"));
    }

    #[tokio::test]
    async fn exported_backup_excludes_github_oauth_token_and_ui_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        let core = CoreRuntime::bootstrap(opts).unwrap();

        core.state
            .db()
            .unwrap()
            .set_setting("github_oauth_token", "gho_secret_should_never_export")
            .unwrap();
        core.state
            .db()
            .unwrap()
            .set_setting("github_token", "ghp_secret_should_never_export")
            .unwrap();
        core.settings().save_setting("theme", "dark").unwrap();

        let dest = dir.path().join("backup.json");
        let saved = core.social().export_backup_to(&dest).unwrap();
        let raw = std::fs::read_to_string(saved).unwrap();
        assert!(!raw.contains("gho_secret_should_never_export"));
        assert!(!raw.contains("ghp_secret_should_never_export"));
        assert!(raw.contains("\"theme\""));
    }
}

//! 设置第 6 节：数据与备份（`DataBackupSection`）：
//! 导出应用列表、导出用户数据备份（明确不含 `github_token` / `github_oauth_token`）、
//! 导入用户数据并触发 `AppEvent::DataImported`、诊断日志目录打开与脱敏诊断日志包导出。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::z_log::{export_log_bundle, log_dir};

pub fn matches_data_backup_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {}",
        t(locale, "settings.data_management"),
        t(locale, "settings.export_apps"),
        t(locale, "settings.export_user_data"),
        t(locale, "settings.import_user_data"),
        t(locale, "settings.log_dir_label"),
        t(locale, "zlog.export"),
        "backup export import json log bundle token",
    )
    .to_lowercase();
    hay.contains(&q)
}

pub struct DataBackupSection {
    app_store: Entity<AppStore>,
    busy: bool,
    notice: Entity<FeedbackState>,
    _sub: Subscription,
}

impl DataBackupSection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let notice = cx.new(|_| FeedbackState::new());
        let sub = cx.observe(&notice, |_, _, cx| cx.notify());
        Self {
            app_store,
            busy: false,
            notice,
            _sub: sub,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    fn export_backup(&mut self, cx: &mut Context<Self>) {
        if self.busy {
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
        self.busy = true;
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().export_backup_to(&dest) },
            move |this, res, cx| {
                this.busy = false;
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
        if self.busy {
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
                    this.busy = true;
                    cx.notify();
                    spawn_core(
                        cx,
                        async move {
                            let installed = core
                                .installer()
                                .get_installed_apps()
                                .await
                                .unwrap_or_default();
                            let favorites = core.social().get_favorites().unwrap_or_default();
                            let payload = serde_json::json!({
                                "installed": installed,
                                "favorites": favorites,
                            });
                            let raw = serde_json::to_string_pretty(&payload)
                                .map_err(|e| yezi_core::error::AppError::Message(e.to_string()))?;
                            core.social().export_raw_backup_to(&dest, raw)
                        },
                        |this, res, cx| {
                            this.busy = false;
                            let locale = Locale::current(cx);
                            match res {
                                Ok(path) => {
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
        if self.busy {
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
        self.busy = true;
        cx.notify();

        spawn_core(
            cx,
            async move {
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| yezi_core::error::AppError::Message(e.to_string()))?;
                core.social().import_user_data(&raw)
            },
            |this, res, cx| {
                this.busy = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(summary) => {
                        let fav_s = summary.favorites_added.to_string();
                        let watch_s = summary.watched_added.to_string();
                        let settings_label = if summary.settings_applied > 0 {
                            t(locale, "backup.settings_applied")
                        } else {
                            t(locale, "backup.settings_unchanged")
                        };
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(
                                    locale,
                                    "backup.import_success",
                                    &[
                                        ("fav", fav_s.as_str()),
                                        ("watch", watch_s.as_str()),
                                        ("settings", settings_label),
                                    ],
                                ),
                                NoticeTone::Success,
                                cx,
                            )
                        });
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
        let dir = log_dir(&global.core.paths);
        if let Err(err) = global.core.installer().open_folder(&dir) {
            let msg = err.to_string();
            self.notice.update(cx, |n, cx| {
                n.show(
                    t_args(
                        Locale::current(cx),
                        "zlog.open_failed",
                        &[("error", msg.as_str())],
                    ),
                    NoticeTone::Error,
                    cx,
                )
            });
            cx.notify();
        }
    }

    fn export_logs(&mut self, cx: &mut Context<Self>) {
        if self.busy {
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
                    this.busy = true;
                    cx.notify();
                    spawn_core(
                        cx,
                        async move { export_log_bundle(&src_dir, &dest) },
                        |this, res, cx| {
                            this.busy = false;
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
        let palette = &theme.palette;
        let current_log_dir = YeziGlobal::try_global(cx)
            .map(|g| log_dir(&g.core.paths).display().to_string())
            .unwrap_or_else(|| "—".to_string());

        v_flex()
            .id("settings-section-data-backup")
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(10.0))
            .child(
                div()
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(t(locale, "settings.data_management").to_string()),
            )
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
            .child(
                v_flex()
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(
                                        t(locale, "settings.export_and_backup_title").to_string(),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("settings-export-apps")
                                            .disabled(self.busy)
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::Download).size(px(12.0)))
                                            .label(t(locale, "settings.export_apps"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_apps_list(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("settings-export-backup")
                                            .disabled(self.busy)
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::Archive).size(px(12.0)))
                                            .label(t(locale, "settings.export_user_data"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.export_backup(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("settings-import-backup")
                                            .disabled(self.busy)
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "settings.import_user_data"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.import_backup(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "settings.backup_excludes_token_hint").to_string()),
                    ),
            )
            // Diagnostic logs
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(10.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(180.0))
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.log_dir_label").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(current_log_dir),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .child(
                                Button::new("settings-open-log-dir")
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::FolderOpen).size(px(12.0)))
                                    .label(t(locale, "zlog.open_folder"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_logs_folder(cx);
                                    })),
                            )
                            .child(
                                Button::new("settings-export-logs")
                                    .disabled(self.busy)
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .label(t(locale, "zlog.export"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.export_logs(cx);
                                    })),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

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

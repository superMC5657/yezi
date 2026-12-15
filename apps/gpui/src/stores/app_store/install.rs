//! 安装与下载编排：安装/更新/仅下载/重试、批量更新、卸载、纳管与版本锁定。

use super::*;

/// 根据前端更新语义映射核心层强类型 [`yezi_core::models::InstallMode`]。
pub(crate) fn install_mode_for_update_flag(is_update: bool) -> yezi_core::models::InstallMode {
    if is_update {
        yezi_core::models::InstallMode::Update
    } else {
        yezi_core::models::InstallMode::Install
    }
}

mod queue;
pub(super) use queue::InstallQueue;

impl AppStore {
    pub fn quick_install(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, false, cx);
    }

    /// 仅下载指定构建资产到本地下载目录（不执行安装），与 `DownloadStore` 双向同步进度。
    pub fn download_asset_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let meta = self.resolve_download_meta(&key, app_id);
        self.start_download_only(app_id, asset_name, meta, cx);
    }

    /// 以给定元数据登记仅下载任务并发起核心下载（新建与重试共用）。
    fn start_download_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        meta: DownloadTaskMeta,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        if !self.can_install(&canonical_lookup_id(app_id)) {
            return;
        }
        let attempt_id = self.downloads.begin_command(
            app_id,
            crate::stores::DownloadTaskMode::DownloadOnly,
            asset_name.as_deref(),
            None,
            meta,
        );
        cx.notify();

        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = yezi_core::installer::with_download_attempt(
                    Some(attempt_id),
                    core.installer().download_asset(&id_owned, asset_name.as_deref()),
                ).await;
                (id_owned, res)
            },
            |this, (raw_id, res), cx| {
                match res {
                    Ok(dl) => {
                        this.downloads.mark_completed(&raw_id, &dl);
                    }
                    Err(err) if err.is_cancelled() => this.downloads.mark_cancelled(&raw_id),
                    Err(err) => {
                        this.downloads.mark_error(&raw_id, err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 启动已纳管应用，失败时弹出 Toast。
    pub fn launch_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move { core.installer().launch_app(&id_owned).await },
            |this, res, cx| {
                if let Err(err) = res {
                    let locale = Locale::current(cx);
                    let msg = t_args(
                        locale,
                        "toast.launch_failed",
                        &[("error", err.to_string().as_str())],
                    );
                    this.push_toast_internal(msg, NoticeTone::Error, cx);
                }
            },
        )
        .detach();
    }

    // ── 我的应用：更新检查、下载取消、卸载/纳管、版本探测与规则变更 ─────────────────

    fn installed_display_name(&self, app_id: &str) -> String {
        let key = canonical_lookup_id(app_id);
        self.catalog
            .merged_by_key(&key)
            .map(|a| a.core.name.clone())
            .or_else(|| {
                self.library
                    .installed_by_key(&key)
                    .map(|i| i.app_name.clone())
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| app_id.to_string())
    }

    /// 联网检查全部已装应用更新，并同步重读本地已装列表；完成 Toast 严格使用当前平台+非锁定+非隐藏口径。
    pub fn check_for_updates_and_refresh(&mut self, cx: &mut Context<Self>) {
        if self.library.is_checking_updates {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.library.is_checking_updates = true;
        self.library.update_check_progress = Some(yezi_core::events::UpdateCheckProgress {
            checked: 0,
            total: 0,
            app_id: String::new(),
            app_name: String::new(),
        });
        cx.notify();

        spawn_core(
            cx,
            async move {
                let installer = core.installer();
                let updates = core.updates();
                let (installed_res, check_res) = tokio::join!(
                    installer.get_installed_apps(),
                    updates.check_for_updates(true),
                );
                let cached = updates.get_cached_updates().ok();
                let rules = updates.get_update_rules().ok();
                (installed_res, check_res, cached, rules)
            },
            |this, (installed_res, check_res, cached_opt, rules_opt), cx| {
                this.library.is_checking_updates = false;
                this.library.update_check_progress = None;
                if let Ok(apps) = installed_res {
                    this.library.set_installed_apps(apps);
                    this.hydrate_missing_installed_platforms(cx);
                }
                if let Some(rules) = rules_opt {
                    this.library.update_rules = rules;
                }
                let locale = Locale::current(cx);
                match check_res {
                    Ok(fresh) => {
                        this.library.updates = cached_opt.unwrap_or(fresh);
                        let visible_count = this.sidebar_updates_count();
                        if visible_count == 0 {
                            this.push_toast_internal(
                                t(locale, "toast.all_latest"),
                                NoticeTone::Success,
                                cx,
                            );
                        } else {
                            let count_str = visible_count.to_string();
                            this.push_toast_internal(
                                t_args(locale, "toast.updates_found", &[("count", &count_str)]),
                                NoticeTone::Info,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.check_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 单个已装应用执行升级（复用 `InstallConfirm` 无校验资产门禁）。
    pub fn apply_update(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, true, cx);
    }

    pub fn cancel_download(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else { return; };
        let attempt_id = self.downloads.get(app_id).and_then(|task| task.attempt_id);
        match yezi_core::services::cancel_download_attempt(&global.core.state, app_id.to_owned(), attempt_id) {
            Ok(accepted) => self.downloads.set_cancelling(app_id, accepted),
            Err(err) => self.push_toast_internal(err.to_string(), NoticeTone::Error, cx),
        }
        cx.notify();
    }

    pub fn dismiss_download_task(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.downloads.dismiss_task(app_id);
        cx.notify();
    }

    pub fn clear_finished_downloads(&mut self, cx: &mut Context<Self>) {
        self.downloads.clear_finished();
        cx.notify();
    }

    pub fn retry_download_task(
        &mut self,
        task: crate::stores::DownloadTaskItem,
        cx: &mut Context<Self>,
    ) {
        if YeziGlobal::try_global(cx).is_none() {
            return;
        }
        let raw_id = task.raw_app_id;
        match task.mode {
            crate::stores::DownloadTaskMode::DownloadOnly => {
                let asset_name = task.requested_asset;
                let meta = DownloadTaskMeta {
                    app_name: task.app_name,
                    icon: task.icon,
                    icon_bg: task.icon_bg,
                };
                self.start_download_only(&raw_id, asset_name, meta, cx);
            }
            crate::stores::DownloadTaskMode::Install | crate::stores::DownloadTaskMode::Update => {
                let is_update = task.mode == crate::stores::DownloadTaskMode::Update;
                self.install_app_with_options(
                    &raw_id,
                    task.requested_asset,
                    task.custom_install_dir,
                    is_update,
                    cx,
                );
            }
        }
    }

    pub fn uninstall_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.uninstalling_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        self.library.uninstalling_app_ids.insert(key.clone());
        cx.notify();
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core.installer().uninstall_app(&id_owned).await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let cached = core.updates().get_cached_updates().ok();
                (id_owned, key, app_name, res, installed, cached)
            },
            |this, (raw_id, key, name, res, installed_opt, cached_opt), cx| {
                this.library.uninstalling_app_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok(true) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        } else {
                            this.library.remove_installed_key(&key);
                        }
                        if let Some(cached) = cached_opt {
                            this.library.updates = cached;
                        } else {
                            this.library.remove_updates_for(&raw_id);
                        }
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.uninstall_success",
                                &[("name", name.as_str())],
                            ),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Ok(false) => {
                        this.push_toast_internal(
                            t(locale, "toast.uninstall_cancelled"),
                            NoticeTone::Info,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.uninstall_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn unmanage_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let locale = Locale::current(cx);
        match global.core.installer().unmanage_app(app_id) {
            Ok(_) => {
                self.library.remove_installed_key(&key);
                self.library.remove_updates_for(app_id);
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.unmanage_success",
                        &[("name", app_name.as_str())],
                    ),
                    NoticeTone::Success,
                    cx,
                );
                cx.notify();
            }
            Err(err) => {
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.uninstall_failed",
                        &[("error", err.to_string().as_str())],
                    ),
                    NoticeTone::Error,
                    cx,
                );
            }
        }
    }

    pub fn probe_app_version(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        let key = canonical_lookup_id(app_id);
        spawn_core(
            cx,
            async move {
                let res = core.installer().probe_app_version(&id_owned).await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let updates = if res.is_ok() {
                    core.updates().check_for_updates(false).await.ok()
                } else {
                    None
                };
                (key, app_name, res, installed, updates)
            },
            |this, (_key, name, res, installed_opt, updates_opt), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(ver) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        }
                        if let Some(updates) = updates_opt {
                            this.library.updates = updates;
                        }
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_success",
                                &[("name", name.as_str()), ("version", ver.as_str())],
                            ),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_version(&mut self, app_id: &str, version: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        let ver_owned = version.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .set_app_version(&id_owned, &ver_owned)
                    .await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let updates = if res.is_ok() {
                    core.updates().check_for_updates(false).await.ok()
                } else {
                    None
                };
                (app_name, res, installed, updates)
            },
            |this, (name, res, installed_opt, updates_opt), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(saved) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        }
                        if let Some(updates) = updates_opt {
                            this.library.updates = updates;
                        }
                        let msg = if saved.trim().is_empty() {
                            t_args(
                                locale,
                                "toast.clear_version_success",
                                &[("name", name.as_str())],
                            )
                        } else {
                            t_args(
                                locale,
                                "toast.set_version_success",
                                &[("name", name.as_str()), ("version", saved.as_str())],
                            )
                        };
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.set_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_frozen(
        &mut self,
        app_id: &str,
        is_frozen: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_frozen(app_id, is_frozen) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.updates = cached;
                }
                if !silent_toast {
                    let key = if is_frozen {
                        "toast.rule_locked"
                    } else {
                        "toast.rule_unlocked"
                    };
                    self.push_toast_internal(
                        t_args(locale, key, &[("id", app_id)]),
                        NoticeTone::Success,
                        cx,
                    );
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }

    pub fn set_app_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_skip_version(app_id, version) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.updates = cached;
                }
                if !silent_toast {
                    let msg = match version {
                        Some(v) => t_args(
                            locale,
                            "toast.skip_version",
                            &[("id", app_id), ("version", v)],
                        ),
                        None => t_args(locale, "toast.restore_rules", &[("id", app_id)]),
                    };
                    self.push_toast_internal(msg, NoticeTone::Success, cx);
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }
}

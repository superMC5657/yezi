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

/// 批量更新单项结果（主线程据此收尾 `DownloadStore` 任务）。
enum BatchItemOutcome {
    Succeeded,
    Unverified(String),
    Failed(String),
}

impl AppStore {
    /// 快捷安装应用：执行 `install_app(..., allow_unverified=false)`，遇未校验资产时派发 `InstallConfirm` 安全门禁弹窗。
    pub fn quick_install(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, false, false, cx);
    }

    /// 通用安装/升级入口（支持指定资产、便携自定义目录、更新模式与未校验放行），保留完整门禁重试上下文。
    pub fn install_app_with_options(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        custom_install_dir: Option<PathBuf>,
        is_update: bool,
        allow_unverified: bool,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.installing_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let meta = self.resolve_download_meta(&key, app_id);
        let mode = if is_update {
            crate::stores::DownloadTaskMode::Update
        } else {
            crate::stores::DownloadTaskMode::Install
        };
        self.downloads.begin_task(
            app_id,
            mode,
            asset_name.as_deref(),
            custom_install_dir.clone(),
            meta,
        );
        self.library.installing_app_ids.insert(key.clone());
        cx.notify();

        let id_owned = app_id.to_string();
        let asset_for_core = asset_name.clone();
        let dir_for_core = custom_install_dir.clone();
        let install_mode = install_mode_for_update_flag(is_update);
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .install_app(
                        &id_owned,
                        asset_for_core.as_deref(),
                        dir_for_core.as_deref(),
                        allow_unverified,
                        Some(install_mode),
                    )
                    .await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let cached = if res.is_ok() && is_update {
                    core.updates().get_cached_updates().ok()
                } else {
                    None
                };
                (id_owned, key, app_name, res, installed, cached)
            },
            move |this, (raw_id, key, name, res, installed_opt, cached_opt), cx| {
                this.library.installing_app_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok(_) => {
                        this.downloads.mark_install_succeeded(&raw_id);
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                            this.hydrate_missing_installed_platforms(cx);
                        }
                        if is_update {
                            if let Some(cached) = cached_opt {
                                this.library.updates = cached;
                            } else {
                                this.library.remove_updates_for(&raw_id);
                            }
                            cx.emit(AppEvent::detail_cache_invalidate(raw_id));
                        }
                        let toast_key = if is_update {
                            "toast.update_success"
                        } else {
                            "toast.install_success"
                        };
                        let msg = t_args(locale, toast_key, &[("name", name.as_str())]);
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                    }
                    Err(yezi_core::AppError::UnverifiedChecksum {
                        app_id,
                        asset_name: returned_asset,
                    }) => {
                        // 门禁确认后会以新任务重试；挂起期间不保留活跃任务以免卡片锁死。
                        this.downloads.remove_task(&raw_id);
                        let preserved_asset = (!returned_asset.is_empty())
                            .then_some(returned_asset)
                            .or(asset_name);
                        this.open_modal(
                            OpenModal::InstallConfirm(InstallConfirmRequest {
                                app_id,
                                kind: InstallConfirmKind::UnverifiedAsset {
                                    asset_name: preserved_asset,
                                    custom_install_dir,
                                    is_update,
                                },
                            }),
                            cx,
                        );
                    }
                    Err(err) => {
                        let outcome = this.downloads.mark_error(&raw_id, err.to_string());
                        if !outcome.is_user_cancel() {
                            let toast_key = if is_update {
                                "toast.update_failed"
                            } else {
                                "toast.install_failed"
                            };
                            let msg =
                                t_args(locale, toast_key, &[("error", err.to_string().as_str())]);
                            this.push_toast_internal(msg, NoticeTone::Error, cx);
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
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
        self.downloads.begin_task(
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
                let res = core
                    .installer()
                    .download_asset(&id_owned, asset_name.as_deref())
                    .await;
                (id_owned, res)
            },
            |this, (raw_id, res), cx| {
                match res {
                    Ok(dl) => {
                        this.downloads.mark_completed(&raw_id, &dl);
                    }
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
            .full_merged_catalog_apps
            .iter()
            .find(|a| canonical_lookup_id(&a.core.id) == key)
            .map(|a| a.core.name.clone())
            .or_else(|| {
                self.library
                    .installed_apps
                    .iter()
                    .find(|i| canonical_lookup_id(&i.app_id) == key)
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
        self.install_app_with_options(app_id, None, None, true, false, cx);
    }

    /// 批量更新给定可更新列表（排除已锁定/已隐藏/跨平台项）。
    pub fn batch_update_all(&mut self, targets: Vec<UpdateItem>, cx: &mut Context<Self>) {
        if self.library.is_updating_all || targets.is_empty() {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.batch_update_seq = self.batch_update_seq.wrapping_add(1);
        let seq = self.batch_update_seq;
        self.library.is_updating_all = true;
        for u in &targets {
            let k = canonical_lookup_id(&u.app_id);
            let meta = self.resolve_download_meta(&k, &u.app_id);
            self.downloads.begin_task(
                &u.app_id,
                crate::stores::DownloadTaskMode::Update,
                None,
                None,
                meta,
            );
            if !k.is_empty() {
                self.library.installing_app_ids.insert(k);
            }
        }
        cx.notify();

        spawn_core(
            cx,
            async move {
                let mut success_count = 0usize;
                let mut fail_count = 0usize;
                let mut unverified: Vec<(String, String)> = Vec::new();
                let mut outcomes: Vec<(String, BatchItemOutcome)> = Vec::new();
                for item in &targets {
                    match core
                        .installer()
                        .install_app(
                            &item.app_id,
                            None,
                            None,
                            false,
                            Some(yezi_core::models::InstallMode::Update),
                        )
                        .await
                    {
                        Ok(_) => {
                            success_count += 1;
                            outcomes.push((item.app_id.clone(), BatchItemOutcome::Succeeded));
                        }
                        Err(yezi_core::AppError::UnverifiedChecksum { app_id, asset_name }) => {
                            let message = yezi_core::AppError::unverified_checksum(
                                app_id.clone(),
                                asset_name.clone(),
                            )
                            .to_string();
                            outcomes
                                .push((item.app_id.clone(), BatchItemOutcome::Unverified(message)));
                            unverified.push((app_id, asset_name));
                            fail_count += 1;
                        }
                        Err(err) => {
                            outcomes.push((
                                item.app_id.clone(),
                                BatchItemOutcome::Failed(err.to_string()),
                            ));
                            fail_count += 1;
                        }
                    }
                }
                let installed = core.installer().get_installed_apps().await.ok();
                let cached = core.updates().get_cached_updates().ok();
                (
                    targets,
                    success_count,
                    fail_count,
                    unverified,
                    outcomes,
                    installed,
                    cached,
                )
            },
            move |this,
                  (
                targets,
                ok_count,
                fail_count,
                unverified,
                outcomes,
                installed_opt,
                cached_opt,
            ),
                  cx| {
                if this.batch_update_seq != seq {
                    return;
                }
                this.library.is_updating_all = false;
                for u in &targets {
                    this.library
                        .installing_app_ids
                        .remove(&canonical_lookup_id(&u.app_id));
                }
                let gate_app_id = unverified.first().map(|(id, _)| canonical_lookup_id(id));
                let mut user_cancelled = 0usize;
                for (app_id, outcome) in outcomes {
                    match outcome {
                        BatchItemOutcome::Succeeded => {
                            this.downloads.mark_install_succeeded(&app_id)
                        }
                        // 首个未校验项交由门禁弹窗重试，其余未校验项按失败收尾。
                        BatchItemOutcome::Unverified(_)
                            if gate_app_id.as_deref()
                                == Some(canonical_lookup_id(&app_id).as_str()) =>
                        {
                            this.downloads.remove_task(&app_id);
                        }
                        BatchItemOutcome::Unverified(message)
                        | BatchItemOutcome::Failed(message) => {
                            if this.downloads.mark_error(&app_id, message).is_user_cancel() {
                                user_cancelled += 1;
                            }
                        }
                    }
                }
                let fail_count = fail_count.saturating_sub(user_cancelled);
                if let Some(apps) = installed_opt {
                    this.library.set_installed_apps(apps);
                    this.hydrate_missing_installed_platforms(cx);
                }
                if let Some(cached) = cached_opt {
                    this.library.updates = cached;
                }
                let locale = Locale::current(cx);
                if fail_count == 0 {
                    let count_str = ok_count.to_string();
                    this.push_toast_internal(
                        t_args(
                            locale,
                            "toast.batch_update_success",
                            &[("count", &count_str)],
                        ),
                        NoticeTone::Success,
                        cx,
                    );
                } else {
                    let s = ok_count.to_string();
                    let f = fail_count.to_string();
                    this.push_toast_internal(
                        t_args(
                            locale,
                            "toast.batch_update_partial",
                            &[("success", &s), ("fail", &f)],
                        ),
                        NoticeTone::Warning,
                        cx,
                    );
                    if let Some((app_id, asset_name)) = unverified.into_iter().next() {
                        this.open_modal(
                            OpenModal::InstallConfirm(InstallConfirmRequest {
                                app_id,
                                kind: InstallConfirmKind::UnverifiedAsset {
                                    asset_name: (!asset_name.is_empty()).then_some(asset_name),
                                    custom_install_dir: None,
                                    is_update: true,
                                },
                            }),
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn cancel_download(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.downloads.set_cancelling(app_id, true);
        cx.notify();
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Err(err) = global.core.installer().cancel_download(app_id) {
                self.downloads.set_cancelling(app_id, false);
                self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                cx.notify();
            }
        }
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
                let asset_name = (!task.asset_name.trim().is_empty()).then_some(task.asset_name);
                let meta = DownloadTaskMeta {
                    app_name: task.app_name,
                    icon: task.icon,
                    icon_bg: task.icon_bg,
                };
                self.start_download_only(&raw_id, asset_name, meta, cx);
            }
            crate::stores::DownloadTaskMode::Update => self.apply_update(&raw_id, cx),
            crate::stores::DownloadTaskMode::Install => {
                self.install_app_with_options(
                    &raw_id,
                    None,
                    task.custom_install_dir,
                    false,
                    false,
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
                            this.library
                                .installed_apps
                                .retain(|a| canonical_lookup_id(&a.app_id) != key);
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
                self.library
                    .installed_apps
                    .retain(|a| canonical_lookup_id(&a.app_id) != key);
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

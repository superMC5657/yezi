//! 本地库：已装/更新/规则/账号刷新、自定义条目生命周期、收藏、关注与隐藏。

use super::*;

impl AppStore {
    pub fn refresh_installed_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.installer().get_installed_apps().await },
            |this, res, cx| {
                match res {
                    Ok(apps) => {
                        this.library.set_installed_apps(apps);
                        this.hydrate_missing_installed_platforms(cx);
                    }
                    Err(err) => {
                        this.library.installed_loaded = true;
                        this.library.install_load_error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn refresh_cached_updates(&mut self, cx: &mut Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(rows) = global.core.updates().get_cached_updates() {
                self.library.updates = rows;
                cx.notify();
            }
        }
    }

    pub fn refresh_update_rules(&mut self, cx: &mut Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(rules) = global.core.updates().get_update_rules() {
                self.library.update_rules = rules;
                cx.notify();
            }
        }
    }

    pub(super) fn apply_oauth_user(&mut self, user: Option<OAuthUser>, cx: &mut Context<Self>) {
        fn login(user: &Option<OAuthUser>) -> Option<&str> {
            user.as_ref()
                .filter(|u| !u.is_expired)
                .map(|u| u.login.as_str())
        }
        self.oauth_load_seq = self.oauth_load_seq.wrapping_add(1);
        let changed = match (login(&self.library.oauth_user), login(&user)) {
            (Some(prev), Some(next)) => !prev.eq_ignore_ascii_case(next),
            (Some(_), None) => true,
            _ => false,
        };
        self.starred_session.note_login(login(&user));
        self.library.oauth_user = user;
        if changed {
            self.clear_private_search_cache(cx);
            cx.emit(AppEvent::OAuthChanged);
        }
    }

    pub fn refresh_oauth_user(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.oauth_load_seq = self.oauth_load_seq.wrapping_add(1);
        let seq = self.oauth_load_seq;
        spawn_core(
            cx,
            async move { core.oauth().get_oauth_user().await },
            move |this, res, cx| {
                if seq == this.oauth_load_seq {
                    this.apply_oauth_user(res.ok().flatten(), cx);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    // ── 本地库与规则写操作（自动刷新全量目录与草稿并重标最近浏览） ───────────────────

    fn mutate_local_library<F>(
        &mut self,
        mutate: F,
        app_id_hint: Option<String>,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(&CoreRuntime) -> yezi_core::AppResult<()> + Send + 'static,
    {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move {
                mutate(&core)?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((custom, catalog))
            },
            move |this, res, cx| {
                match res {
                    Ok((custom_entries, catalog_apps)) => {
                        this.library.set_custom_app_entries(custom_entries.clone());
                        this.catalog
                            .sync_local_library_from_entries(&custom_entries);
                        this.catalog.set_full_catalog_apps(catalog_apps);
                        this.hydrate_missing_installed_platforms(cx);
                        cx.emit(AppEvent::CustomAppsChanged {
                            app_id: app_id_hint,
                        });
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        this.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 将未收录应用一键「移入收录」存为草稿，并防重入、提示成功/失败。
    pub fn move_in_to_draft(&mut self, app: AppSummary, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(&app.core.id);
        if key.is_empty() || self.library.is_moving_in(&key) {
            return;
        }
        if let Some(forge) = app
            .core
            .forge
            .as_deref()
            .map(|f| f.trim().to_ascii_lowercase())
            .filter(|f| !f.is_empty() && f != "github")
        {
            let msg = t_args(
                Locale::current(cx),
                "custom.move_in_forge_unsupported",
                &[("forge", forge.as_str())],
            );
            self.push_toast_internal(msg, NoticeTone::Error, cx);
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.library.note_optimistic_move_in(&key);
        cx.notify();

        spawn_core(
            cx,
            async move {
                let mut effective = app;
                let lic = effective.core.license.trim();
                let lic_placeholder = lic.is_empty()
                    || lic.eq_ignore_ascii_case("opensource")
                    || lic.eq_ignore_ascii_case("unknown");
                if lic_placeholder {
                    if let Ok(detail) = core
                        .detail()
                        .get_app_details(&effective.core.id, false)
                        .await
                    {
                        if !detail.core.description.trim().is_empty()
                            && effective.core.description.trim().is_empty()
                        {
                            effective.core.description = detail.core.description;
                        }
                        if detail.core.description_en.is_some() {
                            effective.core.description_en = detail.core.description_en;
                        }
                        if !detail.core.license.trim().is_empty() {
                            effective.core.license = detail.core.license;
                        }
                        if detail.core.homepage.is_some() {
                            effective.core.homepage = detail.core.homepage;
                        }
                        if !detail.core.platforms.is_empty() {
                            effective.core.platforms = detail.core.platforms;
                        }
                        if !detail.core.latest_version.trim().is_empty() {
                            effective.core.latest_version = detail.core.latest_version;
                        }
                    }
                }
                let owner = if effective.core.owner.trim().is_empty() {
                    effective
                        .core
                        .id
                        .split('/')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_string()
                } else {
                    effective.core.owner.trim().to_string()
                };
                let repo = if effective.core.repo.trim().is_empty() {
                    effective
                        .core
                        .id
                        .split('/')
                        .nth(1)
                        .unwrap_or(effective.core.name.as_str())
                        .trim()
                        .to_string()
                } else {
                    effective.core.repo.trim().to_string()
                };
                let id = format!("{}/{}", owner.to_lowercase(), repo.to_lowercase());
                let cat = if yezi_core::db::custom_apps::OFFICIAL_CATEGORIES
                    .contains(&effective.core.category.trim().to_ascii_lowercase().as_str())
                {
                    effective.core.category.trim().to_ascii_lowercase()
                } else {
                    "dev".to_string()
                };
                let item = CatalogItem {
                    id: id.clone(),
                    name: if effective.core.name.trim().is_empty() {
                        repo.clone()
                    } else {
                        effective.core.name.clone()
                    },
                    owner: owner.clone(),
                    repo: repo.clone(),
                    icon: String::new(),
                    icon_bg: if effective.core.icon_bg.trim().is_empty() {
                        crate::theme::DEFAULT_ICON_BG.to_string()
                    } else {
                        effective.core.icon_bg.clone()
                    },
                    description: if effective.core.description.trim().is_empty() {
                        id.clone()
                    } else {
                        effective.core.description.clone()
                    },
                    description_en: effective.core.description_en.clone(),
                    category: cat,
                    category_name: effective.core.category_name.clone(),
                    aliases: vec![repo.to_lowercase()],
                    alternatives: effective.core.alternatives.clone(),
                    default_version: if effective.core.latest_version.trim().is_empty() {
                        "v0.1.0".to_string()
                    } else {
                        effective.core.latest_version.clone()
                    },
                    added_at: effective.core.added_at.clone(),
                    license: if effective.core.license.trim().is_empty() {
                        "OpenSource".to_string()
                    } else {
                        effective.core.license.clone()
                    },
                    stars: effective.core.stars,
                    forks: effective.core.forks,
                    is_verified: false,
                    homepage: Some(
                        effective
                            .core
                            .homepage
                            .clone()
                            .filter(|h| !h.trim().is_empty())
                            .unwrap_or_else(|| format!("https://github.com/{owner}/{repo}")),
                    ),
                    install_dirs: Vec::new(),
                    search_subdirs: Vec::new(),
                    publishers: vec![owner],
                    platforms: effective.core.platforms.clone(),
                    identifiers: HashMap::new(),
                };
                core.custom().save_custom_app(item)?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id, custom, catalog))
            },
            move |this, res, cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok((id, custom_entries, catalog_apps)) => {
                        this.library.set_custom_app_entries(custom_entries.clone());
                        this.catalog
                            .sync_local_library_from_entries(&custom_entries);
                        this.catalog.set_full_catalog_apps(catalog_apps);
                        this.hydrate_missing_installed_platforms(cx);
                        let msg = t_args(locale, "custom.moved_in", &[("id", id.as_str())]);
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                        cx.emit(AppEvent::CustomAppsChanged { app_id: Some(id) });
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        this.library.rollback_move_in(&key);
                        let msg = t_args(
                            locale,
                            "custom.move_in_failed",
                            &[("error", err.to_string().as_str())],
                        );
                        this.push_toast_internal(msg, NoticeTone::Error, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn save_custom_app(&mut self, item: CatalogItem, cx: &mut Context<Self>) {
        let hint = Some(item.id.clone());
        self.mutate_local_library(
            move |core| {
                core.custom().save_custom_app(item)?;
                Ok(())
            },
            hint,
            cx,
        );
    }

    pub fn collect_local_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().collect_local_app(&id_owned)?;
                Ok(())
            },
            Some(id.to_string()),
            cx,
        );
    }

    pub fn revert_collected_to_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().revert_collected_to_draft(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn mark_custom_submitted(&mut self, id: &str, pr_url: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        let url_owned = pr_url.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().mark_submitted(&id_owned, &url_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn withdraw_submitted(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().withdraw_submitted(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn delete_custom_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().delete_custom_app(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    /// 切换应用隐藏规则，成功后自动刷新更新列表、全量目录与本地库并重标最近浏览。
    pub fn set_app_hidden(
        &mut self,
        app_id: &str,
        is_hidden: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                core.updates().set_app_hidden(&id_owned, is_hidden)?;
                let rules = core.updates().get_update_rules()?;
                let updates = core.updates().get_cached_updates()?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id_owned, rules, updates, custom, catalog))
            },
            move |this, res, cx| {
                match res {
                    Ok((id, rules, updates, custom, catalog)) => {
                        this.library.update_rules = rules;
                        this.library.updates = updates;
                        this.library.set_custom_app_entries(custom.clone());
                        this.catalog.sync_local_library_from_entries(&custom);
                        this.catalog.set_full_catalog_apps(catalog);
                        this.hydrate_missing_installed_platforms(cx);
                        if !silent_toast {
                            let locale = Locale::current(cx);
                            let key = if is_hidden {
                                "toast.rule_hidden"
                            } else {
                                "toast.rule_unhidden"
                            };
                            this.push_toast_internal(
                                t_args(locale, key, &[("id", id.as_str())]),
                                NoticeTone::Success,
                                cx,
                            );
                        }
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        if !silent_toast {
                            this.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 切换收藏状态：严格仅在后端成功后更新内存集合（失败回滚/保持原态并按需提示）。
    pub fn toggle_favorite(&mut self, app_id: &str, silent: bool, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        match global.core.social().toggle_favorite(&key) {
            Ok(added) => {
                if added {
                    self.library.favorite_ids.insert(key);
                } else {
                    self.library.favorite_ids.remove(&key);
                }
                cx.notify();
            }
            Err(err) => {
                if !silent {
                    let locale = Locale::current(cx);
                    let msg = t_args(
                        locale,
                        "toast.favorite_failed",
                        &[("error", err.to_string().as_str())],
                    );
                    self.push_toast_internal(msg, NoticeTone::Error, cx);
                }
            }
        }
    }

    /// 切换关注状态：成功后更新 `watched_ids` 并按需清理待处理通知。
    pub fn toggle_watch(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let is_watched = self.library.watched_ids.contains(&key);
        let res = if is_watched {
            global.core.social().unwatch_app(&key)
        } else {
            global.core.social().watch_app(&key)
        };
        match res {
            Ok(_) => {
                if is_watched {
                    self.library.watched_ids.remove(&key);
                    self.library
                        .watch_notifications
                        .retain(|n| canonical_lookup_id(&n.app_id) != key);
                } else {
                    self.library.watched_ids.insert(key);
                }
                cx.notify();
            }
            Err(err) => {
                let locale = Locale::current(cx);
                let msg = t_args(
                    locale,
                    "toast.watch_failed",
                    &[("error", err.to_string().as_str())],
                );
                self.push_toast_internal(msg, NoticeTone::Error, cx);
            }
        }
    }

    // ── 收藏 / 关注：未收录批量水合、提醒确认与刷新 ──────────────────────────

    pub fn dismiss_watch_notification(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Err(err) = global.core.social().dismiss_watch_notification(app_id) {
                self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                return;
            }
            if let Ok(dismissed) = global.core.social().get_dismissed_watch_notifications() {
                self.library.dismissed_watches = dismissed;
            }
        }
        self.library
            .watch_notifications
            .retain(|n| canonical_lookup_id(&n.app_id) != key);
        cx.notify();
    }

    pub fn refresh_watched_updates(&mut self, cx: &mut Context<Self>) {
        if self.is_refreshing_watched {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.is_refreshing_watched = true;
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().check_watched_updates(true).await },
            |this, res, cx| {
                this.is_refreshing_watched = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(pending) => {
                        this.library.merge_watch_notifications(pending);
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "favorites.refresh_watched_failed",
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
}

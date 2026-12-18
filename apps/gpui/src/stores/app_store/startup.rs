//! 启动期装载：同步 UI 偏好、一次性启动快照合入、持久化设置回放与图标/平台预热。

use super::*;

impl AppStore {
    pub(super) fn load_initial_preferences(&mut self, global: &YeziGlobal, cx: &App) {
        self.persisted_settings = global.startup.settings.clone();
        self.library
            .apply_persisted_settings(&self.persisted_settings);
        self.catalog
            .set_show_custom(self.library.settings.show_custom);

        let (raw_platform, needs_migration) = pick_platform_filter_pref(
            global.ui_pref(UI_PREF_PLATFORM_FILTER_KEY),
            global.ui_pref(LEGACY_UI_PREF_PLATFORM_FILTER_KEY),
        );
        self.platform_filter.load_from_pref(raw_platform.as_deref());
        if needs_migration {
            drop(global.set_ui_pref(
                cx,
                UI_PREF_PLATFORM_FILTER_KEY,
                self.platform_filter.serialize_selected(),
            ));
        }

        let raw_mask = global.ui_pref(UI_PREF_RECENT_VIEWS_MASK);
        self.catalog.recent_views_mask =
            crate::stores::catalog_store::RecentViewsMask::from_json(raw_mask.as_deref());
    }

    pub(super) fn persist_platform_filter(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx).cloned() else {
            return;
        };
        let value = self.platform_filter.serialize_selected();
        let pending = global.set_ui_pref(cx, UI_PREF_PLATFORM_FILTER_KEY, value);
        cx.spawn(async move |this, cx| {
            if matches!(pending.await, Ok(crate::app_runtime::PrefOutcome::Reverted)) {
                let value = global.ui_pref(UI_PREF_PLATFORM_FILTER_KEY);
                let _ = this.update(cx, |store, cx| {
                    store.platform_filter.load_from_pref(value.as_deref());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn persist_recent_views_mask(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx).cloned() else {
            return;
        };
        let value = self.catalog.recent_views_mask.to_json();
        let pending = global.set_ui_pref(cx, UI_PREF_RECENT_VIEWS_MASK, value);
        cx.spawn(async move |this, cx| {
            if matches!(pending.await, Ok(crate::app_runtime::PrefOutcome::Reverted)) {
                let value = global.ui_pref(UI_PREF_RECENT_VIEWS_MASK);
                let _ = this.update(cx, |store, cx| {
                    store.catalog.recent_views_mask =
                        crate::stores::catalog_store::RecentViewsMask::from_json(value.as_deref());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 启动快照装载：`search_apps("")` + `consume_startup_catalog_synced` + `get_favorites` +
    /// `get_watched_apps` + `get_watch_notifications` + `get_installed_apps` + `get_cached_updates` +
    /// `get_update_rules` + `list_custom_apps` + `get_recently_viewed_apps` + `get_oauth_user` + Top 30 图标预热。
    pub fn load_startup_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);

        let inventory_seq = self.library.begin_inventory();
        let custom_seq = self.custom_reload_seq;
        let social_serials = self.social_write_serials.clone();
        let catalog_seq = self.catalog_load_seq;
        let updates_revision = self.updates_revision;
        let update_rules_revision = self.update_rules_revision;
        let resync_generation = self.last_resync_generation;
        spawn_core(
            cx,
            async move {
                let db_core = Arc::clone(&core);
                let (favorites, watched, watch_notifications, update_rules, custom_entries) = core
                    .blocking(move || {
                        Ok((
                            db_core.social().get_favorites().unwrap_or_default(),
                            db_core.social().get_watched_apps().unwrap_or_default(),
                            db_core
                                .social()
                                .get_watch_notifications()
                                .unwrap_or_default(),
                            db_core.updates().get_update_rules().unwrap_or_default(),
                            db_core.custom().list_custom_apps(true).unwrap_or_default(),
                        ))
                    })
                    .await
                    .unwrap_or_default();
                let downloads = core.installer().downloads_snapshot();

                let catalog_facade = core.catalog();
                let installer_facade = core.installer();
                let social_facade = core.social();
                let oauth_facade = core.oauth();
                let (catalog_res, installed_res, recent_res, oauth_res) = tokio::join!(
                    catalog_facade.search_apps("", None, None),
                    installer_facade.get_installed_apps(),
                    social_facade.get_recently_viewed_apps(),
                    oauth_facade.get_oauth_user(),
                );
                let db_core = Arc::clone(&core);
                let (cached_updates, host_quotas) = core
                    .blocking(move || {
                        Ok((
                            db_core.updates().get_cached_updates().ok(),
                            db_core.network().list_host_quotas().unwrap_or_default(),
                        ))
                    })
                    .await
                    .unwrap_or_default();
                let startup_catalog_synced = core.catalog().consume_startup_catalog_synced();

                StartupSyncSnapshot {
                    favorites,
                    watched,
                    watch_notifications,
                    cached_updates,
                    update_rules,
                    custom_entries,
                    downloads,
                    catalog_apps: catalog_res.unwrap_or_default(),
                    installed_apps: installed_res.unwrap_or_default(),
                    recent_views: recent_res.unwrap_or_default(),
                    oauth_user: oauth_res.ok(),
                    host_quotas,
                    startup_catalog_synced,
                }
            },
            move |this, snap, cx| {
                let favorites_before = this.library.favorite_ids.clone();
                let watched_before = this.library.watched_ids.clone();
                this.library.set_favorites_from_raw(&snap.favorites);
                this.library.set_watched_from_entries(&snap.watched);
                for (key, serial) in &this.social_write_serials {
                    if social_serials.get(key) == Some(serial) {
                        continue;
                    }
                    if let Some(key) = key.strip_prefix("favorite:") {
                        if favorites_before.contains(key) {
                            this.library.favorite_ids.insert(key.to_owned());
                        } else {
                            this.library.favorite_ids.remove(key);
                        }
                    }
                    if let Some(key) = key.strip_prefix("watch:") {
                        if watched_before.contains(key) {
                            this.library.watched_ids.insert(key.to_owned());
                        } else {
                            this.library.watched_ids.remove(key);
                        }
                    }
                }
                this.library
                    .merge_watch_notifications(snap.watch_notifications);
                if this.update_rules_revision == update_rules_revision {
                    this.library.update_rules = snap.update_rules;
                }
                if custom_seq == this.custom_reload_seq {
                    this.library
                        .set_custom_app_entries(snap.custom_entries.clone());
                    this.catalog
                        .sync_local_library_from_entries(&snap.custom_entries);
                }
                if this.catalog_load_seq == catalog_seq {
                    this.catalog.set_full_catalog_apps(snap.catalog_apps);
                }
                if this.library.inventory_current(inventory_seq) {
                    this.library.set_installed_apps(snap.installed_apps);
                    if this.updates_revision == updates_revision {
                        if let Some(rows) = snap.cached_updates {
                            this.library.replace_updates(rows);
                        }
                    }
                } else if !this.library.inventory_superseded(inventory_seq) {
                    this.refresh_installed_apps(cx);
                }
                if this.recent_views_revision == 0 {
                    this.catalog.set_recently_viewed(snap.recent_views);
                }
                if this.oauth_load_seq == 0 {
                    if let Some(user) = snap.oauth_user {
                        this.apply_oauth_user(user, cx);
                    }
                }
                if this.last_resync_generation == resync_generation && !snap.host_quotas.is_empty()
                {
                    this.library.replace_host_quotas(snap.host_quotas);
                }
                let catalog_ref = &this.catalog;
                let library_ref = &this.library;
                this.downloads
                    .apply_resync_snapshot(&snap.downloads, |key| {
                        resolve_download_meta_from(catalog_ref, library_ref, key, key)
                    });
                this.startup_loaded = true;
                crate::frame_trace::milestone("snapshot_ready");

                this.preheat_top_30_icons(cx);
                this.hydrate_missing_installed_platforms(cx);
                this.hydrate_uncataloged_favorites(cx);

                if snap.startup_catalog_synced && !this.live_catalog_sync_received {
                    this.reload_catalog_and_custom(cx);
                    cx.emit(AppEvent::CatalogSynced);
                    cx.emit(AppEvent::CustomAppsChanged { app_id: None });
                }

                cx.notify();
            },
        )
        .detach();
    }

    /// 预热权威目录前 30 个远端/本地图标至 `IconStore`。
    pub fn preheat_top_30_icons(&self, cx: &mut App) {
        let Some(icon_store) = self.icon_store.clone() else {
            return;
        };
        let top_apps: Vec<(String, String)> = self
            .catalog
            .full_catalog_apps
            .iter()
            .take(30)
            .filter(|a| !a.core.icon.trim().is_empty())
            .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
            .collect();
        if top_apps.is_empty() {
            return;
        }
        icon_store.update(cx, |ic, cx| ic.queue_row_icons(&top_apps, cx));
    }

    /// 为不在 `full_merged_catalog_apps` 内的已装应用（含被隐藏目录项）批量读取本地缓存详情补齐平台。
    pub fn hydrate_missing_installed_platforms(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let missing: Vec<String> = self
            .library
            .installed_apps
            .iter()
            .map(|inst| canonical_lookup_id(&inst.app_id))
            .filter(|key| {
                !key.is_empty()
                    && self.catalog.merged_by_key(key).is_none()
                    && !self.library.installed_hydrated_by_id.contains_key(key)
            })
            .collect();
        if missing.is_empty() {
            return;
        }

        self.installed_hydrate_seq = self.installed_hydrate_seq.wrapping_add(1);
        let seq = self.installed_hydrate_seq;
        let core = Arc::clone(&global.core);
        let req_ids = missing.clone();

        spawn_core(
            cx,
            async move {
                let res = core.detail().get_cached_app_details_batch(req_ids).await;
                (missing, res)
            },
            move |this, (requested, res), cx| {
                if this.installed_hydrate_seq != seq {
                    return;
                }
                if let Ok(rows) = res {
                    let mut changed = false;
                    for (req_key, item_opt) in requested.into_iter().zip(rows) {
                        if let Some(summary) = item_opt {
                            let canonical = canonical_lookup_id(&summary.core.id);
                            if !canonical.is_empty() && canonical != req_key {
                                this.library
                                    .installed_hydrated_by_id
                                    .insert(canonical.clone(), summary.clone());
                                this.refresh_installed_platform(&canonical);
                            }
                            this.library
                                .installed_hydrated_by_id
                                .insert(req_key.clone(), summary);
                            this.refresh_installed_platform(&req_key);
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn corrupt_catalog_sources_can_be_repaired_without_stale_snapshots_reverting_them(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (tokio, core) = crate::stores::tests::make_test_core(dir.path());
        core.state
            .db()
            .unwrap()
            .set_setting("catalog_source_urls", "{broken")
            .unwrap();
        assert_eq!(
            core.settings().get_settings().unwrap()["catalog_source_urls"],
            "null"
        );
        let store = cx.update(|cx| {
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            store.update(cx, |store, cx| {
                assert!(store.library.settings.catalog_sources_invalid);
                store
                    .save_setting("catalog_source_urls", "[]", None, cx)
                    .unwrap();
            });
            store
        });
        crate::test_support::wait_until(cx, |cx| {
            let store = store.read(cx);
            store.is_startup_loaded()
                && store.library.settings.catalog_source_urls == Some(vec![])
                && !store.library.settings.catalog_sources_invalid
        });
        assert_eq!(
            core.settings().get_settings().unwrap()["catalog_source_urls"],
            "[]"
        );
    }

    #[gpui::test]
    fn late_startup_map_cannot_revert_newer_mirror(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (tokio, core) = crate::stores::tests::make_test_core(dir.path());
        let latest = "https://chosen.example.org";
        let store = cx.update(|cx| {
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            store.update(cx, |store, cx| {
                store
                    .save_setting("active_mirror", latest, None, cx)
                    .unwrap();
            });
            store
        });
        crate::test_support::wait_until(cx, |cx| {
            let store = store.read(cx);
            store.is_startup_loaded()
                && store.pending_settings.is_empty()
                && store.library.settings.active_mirror == latest
        });
        assert_eq!(core.network().active_mirror().unwrap(), latest);
    }
}

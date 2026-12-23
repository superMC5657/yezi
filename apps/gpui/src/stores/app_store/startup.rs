//! 启动期装载：同步 UI 偏好、一次性启动快照合入、持久化设置回放与图标/平台预热。

use super::*;
use crate::stores::Resource;

struct StartupVersions {
    settings: u64,
    settings_reload: u64,
    social: HashMap<String, u64>,
    rules: u64,
    custom: u64,
    resync: u64,
    updates: u64,
    oauth: u64,
    downloads: u64,
}

impl StartupVersions {
    fn capture(store: &AppStore) -> Self {
        Self {
            settings: store.settings_serial,
            settings_reload: store.settings_reload_serial,
            social: store.social_write_serials.clone(),
            rules: store.update_rules_revision,
            custom: store.custom_reload_seq,
            resync: store.last_resync_generation,
            updates: store.updates_revision,
            oauth: store.oauth_load_seq,
            downloads: store.download_events_revision,
        }
    }
}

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

    /// Apply the Core projection independently of catalog, inventory and recent views.
    pub fn load_startup_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let settings = Arc::clone(&global.startup);
        self.startup_request = self.startup_request.wrapping_add(1);
        self.startup_lanes = 4;
        self.download_events_by_id.clear();
        let request = self.startup_request;
        let before = StartupVersions::capture(self);

        let reader = Arc::clone(&core);
        let marker_owner = Arc::clone(&core);
        spawn_core(
            cx,
            async move { reader.startup_snapshot(Some(settings)).await },
            move |this, result, cx| {
                if this.startup_request != request {
                    return;
                }
                if let Ok(snap) = result {
                    let token = snap
                        .startup_catalog_sync_token
                        .or_else(|| marker_owner.startup_catalog_sync_token());
                    this.apply_startup_projection(snap, &before, cx);
                    if let Some(token) = token {
                        if this.delivered_startup_catalog_token != Some(token) {
                            this.deliver_catalog_sync(Some(token), cx);
                            marker_owner.acknowledge_startup_catalog_sync(token);
                        }
                    }
                }
                this.finish_startup_lane(request, cx);
            },
        )
        .detach();

        let reader = Arc::clone(&core);
        let catalog_seq = self.catalog_load_seq;
        spawn_core(
            cx,
            async move { reader.catalog().search_apps("", None, None).await },
            move |this, rows, cx| {
                if this.startup_request != request {
                    return;
                }
                if this.catalog_load_seq == catalog_seq {
                    if let Ok(rows) = rows {
                        this.catalog.set_full_catalog_apps(rows);
                        this.preheat_top_30_icons(cx);
                        this.hydrate_missing_installed_platforms(cx);
                    }
                }
                this.finish_startup_lane(request, cx);
            },
        )
        .detach();

        let reader = Arc::clone(&core);
        let inventory_seq = self.library.begin_inventory();
        spawn_core(
            cx,
            async move { reader.installer().get_installed_apps().await },
            move |this, result, cx| {
                if this.startup_request != request {
                    return;
                }
                if this.library.inventory_current(inventory_seq) {
                    match result {
                        Ok(rows) => {
                            this.library.set_installed_apps(rows);
                            this.hydrate_missing_installed_platforms(cx);
                        }
                        Err(error) => {
                            this.library.installed_loaded = true;
                            this.library.install_load_error = Some(error.to_string());
                        }
                    }
                } else if !this.library.inventory_superseded(inventory_seq) {
                    this.refresh_installed_apps(cx);
                }
                this.finish_startup_lane(request, cx);
            },
        )
        .detach();

        let revision = self.recent_views_revision;
        spawn_core(
            cx,
            async move { core.social().get_recently_viewed_apps().await },
            move |this, result, cx| {
                if this.startup_request != request {
                    return;
                }
                if this.recent_views_revision == revision {
                    if let Ok(rows) = result {
                        this.catalog.set_recently_viewed(rows);
                    }
                }
                this.finish_startup_lane(request, cx);
            },
        )
        .detach();
    }

    fn finish_startup_lane(&mut self, request: u64, cx: &mut Context<Self>) {
        if self.startup_request == request {
            self.startup_lanes -= 1;
            if self.startup_lanes == 0 {
                self.download_events_by_id.clear();
                self.startup_loaded = true;
                self.startup_quota_updates.clear();
                crate::frame_trace::milestone("snapshot_ready");
            }
            cx.notify();
        }
    }

    fn apply_startup_projection(
        &mut self,
        snap: yezi_core::services::StartupSnapshot,
        before: &StartupVersions,
        cx: &mut Context<Self>,
    ) {
        if self.settings_reload_serial == before.settings_reload {
            if let Some(settings) = snap.settings {
                let mut changed = false;
                for (key, value) in settings {
                    if !self.pending_settings.contains_key(&key)
                        && self
                            .last_setting_edits
                            .get(&key)
                            .is_none_or(|serial| *serial <= before.settings)
                        && self.persisted_settings.get(&key) != Some(&value)
                    {
                        self.persisted_settings.insert(key, value);
                        changed = true;
                    }
                }
                if changed {
                    self.render_effective_settings(None, cx);
                }
            }
        }
        let with_favorites = snap.favorites.is_some();
        let with_watched = snap.watched.is_some();
        let favorites_before = with_favorites.then(|| self.library.favorite_ids.clone());
        let watched_before = with_watched.then(|| self.library.watched_ids.clone());
        if let Some(favorites) = snap.favorites {
            self.library.set_favorites_from_raw(&favorites);
        }
        if let Some(watched) = snap.watched {
            self.library.set_watched_from_entries(&watched);
        }
        for (key, serial) in &self.social_write_serials {
            if before.social.get(key) == Some(serial) {
                continue;
            }
            if let (Some(id), Some(old)) = (key.strip_prefix("favorite:"), &favorites_before) {
                if old.contains(id) {
                    self.library.favorite_ids.insert(id.into());
                } else {
                    self.library.favorite_ids.remove(id);
                }
            }
            if let (Some(id), Some(old)) = (key.strip_prefix("watch:"), &watched_before) {
                if old.contains(id) {
                    self.library.watched_ids.insert(id.into());
                } else {
                    self.library.watched_ids.remove(id);
                }
            }
        }
        if let Some(notifications) = snap.watch_notifications {
            let safe = notifications
                .into_iter()
                .filter(|item| self.library.accepts_watch_update(item))
                .collect();
            self.library.merge_watch_notifications(safe);
        }
        if self.update_rules_revision == before.rules {
            if let Some(rules) = snap.update_rules {
                self.library.update_rules = rules;
            }
        }
        if self.custom_reload_seq == before.custom {
            if let Some(custom) = snap.custom_apps {
                self.catalog.sync_local_library_from_entries(&custom);
                self.library.set_custom_app_entries(custom);
            }
        }
        if self.last_resync_generation == before.resync {
            let mut changed = HashSet::new();
            if self.updates_revision == before.updates {
                if let Some(rows) = snap.cached_updates {
                    self.library.replace_updates(rows);
                    changed.insert(Resource::Updates);
                }
            }
            if self.oauth_load_seq == before.oauth {
                if let Some(user) = snap.oauth_user {
                    self.apply_oauth_user(user, cx);
                }
                if snap.oauth_refresh_needed {
                    self.refresh_oauth_user(cx);
                }
            }
            if let Some(quotas) = snap.host_quotas {
                // 已收到的更新和清除只覆盖对应的资源，其他配额仍可从启动快照恢复。
                for row in quotas {
                    if !self
                        .startup_quota_updates
                        .contains(&row.resource.key(&row.host))
                    {
                        self.library.upsert_host_quota(row);
                        changed.insert(Resource::Quotas);
                    }
                }
            }
            let safe_downloads = snap
                .downloads
                .into_iter()
                .filter(|task| {
                    let key = canonical_lookup_id(&task.task_id);
                    self.download_events_by_id
                        .get(&key)
                        .is_none_or(|rev| *rev <= before.downloads)
                })
                .collect::<Vec<_>>();
            if !safe_downloads.is_empty() {
                let catalog = &self.catalog;
                let library = &self.library;
                self.downloads
                    .apply_resync_snapshot(&safe_downloads, |key| {
                        resolve_download_meta_from(catalog, library, key, key)
                    });
                self.downloads_revision = self.downloads_revision.wrapping_add(1);
                changed.insert(Resource::DownloadList);
                changed.extend(
                    safe_downloads
                        .iter()
                        .map(|task| Resource::Task(canonical_lookup_id(&task.task_id))),
                );
            }
            self.views.notify(&changed, cx);
        }
        self.hydrate_uncataloged_favorites(cx);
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
    fn late_grouped_startup_preserves_new_login_setting_download_and_favorite(
        cx: &mut gpui::TestAppContext,
    ) {
        let user = |login: &str| OAuthUser {
            login: login.into(),
            avatar_url: String::new(),
            has_list_scope: false,
            has_org_scope: false,
            is_expired: false,
        };
        cx.update(|cx| {
            let store = AppStore::init(cx);
            store.update(cx, |store, cx| {
                store.apply_oauth_user(Some(user("first")), cx);
                let before = StartupVersions::capture(store);
                store.apply_oauth_user(None, cx);
                store.apply_oauth_user(Some(user("second")), cx);
                store.settings_serial += 1;
                store
                    .last_setting_edits
                    .insert("theme".into(), store.settings_serial);
                store
                    .persisted_settings
                    .insert("theme".into(), "light".into());
                let progress = |id: &str, bytes| yezi_core::models::DownloadProgressPayload {
                    task_id: id.into(),
                    attempt_id: None,
                    downloaded_bytes: bytes,
                    total_bytes: 100,
                    speed_bytes_per_sec: 0,
                    state: yezi_core::models::DownloadState::Downloading,
                    message: None,
                    file_name: None,
                };
                store.startup_lanes = 1;
                store.handle_core_event(
                    &CoreEvent::DownloadProgress(progress("live/download", 90)),
                    cx,
                );
                use yezi_core::models::{HostQuotaEvent, QuotaResource::*};
                let quota = |resource, remaining| HostQuotaEvent {
                    host: "github.com".into(),
                    resource,
                    rate_limit_remaining: remaining,
                    rate_limit_limit: remaining.map(|_| 60),
                    rate_limit_reset: None,
                    revision: 0,
                };
                store.handle_core_event(&CoreEvent::QuotaUpdated(quota(Search, Some(0))), cx);
                store.handle_core_event(&CoreEvent::QuotaUpdated(quota(Graphql, None)), cx);
                store.library.favorite_ids.insert("latest/edit".into());
                store
                    .social_write_serials
                    .insert("favorite:latest/edit".into(), 4);
                store.apply_startup_projection(
                    yezi_core::services::StartupSnapshot {
                        oauth_user: Some(Some(user("first"))),
                        host_quotas: Some(vec![
                            quota(Core, Some(42)),
                            quota(Search, Some(8)),
                            quota(Graphql, Some(20)),
                        ]),
                        favorites: Some(vec!["previous/row".into()]),
                        settings: Some(HashMap::from([("theme".into(), "dark".into())])),
                        downloads: vec![
                            yezi_core::models::DownloadTask::from_progress(
                                progress("live/download", 10),
                                1,
                            ),
                            yezi_core::models::DownloadTask::from_progress(
                                progress("untouched/download", 37),
                                1,
                            ),
                        ],
                        ..Default::default()
                    },
                    &before,
                    cx,
                );
                assert_eq!(store.library.active_login(), Some("second"));
                assert_eq!(
                    store.library.host_quotas["github.com"].rate_limit_remaining,
                    Some(42)
                );
                assert_eq!(
                    store.library.host_quotas["github.com#search"].rate_limit_remaining,
                    Some(0)
                );
                assert!(!store.library.host_quotas.contains_key("github.com#graphql"));
                assert!(store.library.favorite_ids.contains("latest/edit"));
                assert!(store.library.favorite_ids.contains("previous/row"));
                assert_eq!(store.persisted_settings["theme"], "light");
                assert_eq!(
                    store
                        .downloads
                        .get("live/download")
                        .unwrap()
                        .downloaded_bytes,
                    90
                );
                assert_eq!(
                    store
                        .downloads
                        .get("untouched/download")
                        .unwrap()
                        .downloaded_bytes,
                    37
                );
            });
        });
    }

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

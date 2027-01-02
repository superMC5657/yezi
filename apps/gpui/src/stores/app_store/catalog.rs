//! 目录与搜索：顶栏搜索、搜索历史、目录/自定义条目重载、最近浏览掩码与详情回写。

use super::*;

#[cfg(test)]
mod tests;

impl AppStore {
    // ── 目录与搜索隔离 ─────────────────────────────────────────────────────────

    pub fn set_search_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let q: String = query.into();
        let prev_trimmed = self.catalog.search_query.trim().to_string();
        let next_trimmed = q.trim().to_string();
        if prev_trimmed != next_trimmed {
            self.local_search_read.cancel();
            self.online_search_read.cancel();
            let seq = self.search.begin_query(&q);
            if let Some(icon_store) = &self.icon_store {
                let sid = self.search.current_search_id.clone();
                icon_store.update(cx, |s, _| {
                    s.advance_search_gate(Some(sid));
                });
            }
            let _ = seq;
        }
        if prev_trimmed != next_trimmed {
            self.search_projection.get_mut().take();
        }
        self.catalog.set_search_query(q);
        self.platform_filter.advance_backfill_seq();
        cx.notify();
    }

    // Only the active search route owns these read subscriptions. Keep cached
    // rows/pagination; a cancelled local query can be resumed when it reenters.
    pub(crate) fn track_search_reader(&mut self, reader: gpui::EntityId) {
        self.search_readers.insert(reader);
    }

    pub(crate) fn release_search_reader(&mut self, reader: gpui::EntityId, cx: &mut Context<Self>) {
        if !self.search_readers.remove(&reader) || !self.search_readers.is_empty() {
            return;
        }
        self.local_search_read.cancel();
        self.online_search_read.cancel();
        self.search.leave_route();
        if let Some(icons) = &self.icon_store {
            icons.update(cx, |icons, _| {
                icons.advance_search_gate(Some(self.search.current_search_id.clone()));
            });
        }
    }

    pub fn set_search_local_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.search.is_searching_local = false;
        self.catalog.set_search_local_apps(apps);
        cx.notify();
    }

    /// 标题栏提交目录搜索：仅在搜索词变化时清空在线结果，并触发本地检索与 `Home` 路由。
    ///
    /// 同词重复提交（如回车确认已防抖生效的查询）保留已加载的在线结果；本地检索仍在进行时才重新发起。
    pub fn submit_catalog_search(&mut self, query: String, cx: &mut Context<Self>) {
        let trimmed = query.trim().to_string();
        let query_changed = self.catalog.search_query.trim() != trimmed;
        if query_changed && !self.catalog.online_apps.is_empty() {
            self.set_online_apps(Vec::new(), cx);
        }
        self.set_search_query(query, cx);
        if trimmed.is_empty() {
            return;
        }
        self.navigate(ViewType::Home, cx);
        if query_changed || self.search.is_searching_local {
            self.run_local_catalog_search(trimmed, cx);
        }
    }

    fn run_local_catalog_search(&mut self, trimmed: String, cx: &mut Context<Self>) {
        crate::frame_trace::count("24.search.local.started");
        let seq = self.search.begin_local_search();
        let Some(global) = YeziGlobal::try_global(cx) else {
            // 无核心运行时（如纯前端测试）：从内存全量目录过滤作为本地兜底。
            let lower = trimmed.to_lowercase();
            let matched = self
                .catalog
                .full_catalog_apps
                .iter()
                .filter(|a| {
                    a.core.name.to_lowercase().contains(&lower)
                        || a.core.id.to_lowercase().contains(&lower)
                        || a.core.owner.to_lowercase().contains(&lower)
                        || a.core.description.to_lowercase().contains(&lower)
                })
                .cloned()
                .collect();
            self.set_search_local_apps(matched, cx);
            return;
        };
        let core = Arc::clone(&global.core);
        let task = spawn_core(
            cx,
            async move { core.catalog().search_apps(&trimmed, None, None).await },
            move |this, res, cx| {
                if crate::views::ViewRoute::from_store(this) == crate::views::ViewRoute::HomeSearch
                {
                    this.finish_local_catalog_search(seq, res, cx);
                }
            },
        );
        self.local_search_read.replace(task);
        cx.notify();
    }

    fn finish_local_catalog_search(
        &mut self,
        seq: u64,
        result: yezi_core::AppResult<Vec<AppSummary>>,
        cx: &mut Context<Self>,
    ) {
        if !self.search.is_local_search_current(seq) {
            return;
        }
        match result {
            Ok(apps) => self.set_search_local_apps(apps, cx),
            Err(err) => {
                log::warn!(target: "app", "Local catalog search failed: {err}");
                self.search.is_searching_local = false;
                cx.notify();
            }
        }
    }

    /// 读取搜索历史的后台任务（无核心运行时返回 `None`）。
    pub fn search_history_future(
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Option<Vec<String>>> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            core.social()
                .get_search_history()
                .inspect_err(|err| {
                    log::warn!(target: "app", "Failed to load search history: {err}");
                })
                .ok()
        })
    }

    /// 记录一条搜索历史，成功后由标题栏刷新列表。
    pub fn record_search_query_future(
        query: String,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = bool> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().record_search_query(&query) {
                log::warn!(target: "app", "Failed to record search history: {err}");
                return false;
            }
            true
        })
    }

    /// 删除单条搜索历史的后台任务。
    pub fn remove_search_query_future(
        query: String,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().remove_search_query(&query) {
                log::warn!(target: "app", "Failed to remove search history item: {err}");
            }
        })
    }

    /// 清空搜索历史的后台任务。
    pub fn clear_search_history_future(
        cx: &App,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().clear_search_history() {
                log::warn!(target: "app", "Failed to clear search history: {err}");
            }
        })
    }

    pub(super) fn clear_private_search_cache(&mut self, cx: &mut Context<Self>) {
        self.online_search_read.cancel();
        self.search_projection.get_mut().take();
        crate::stores::local_image::clear(cx);
        if let Some(cache) = crate::stores::AssetImageCache::try_global(cx) {
            cache.update(cx, |cache, cx| cache.clear_session(cx));
        }
        if let Some(icons) = &self.icon_store {
            icons.update(cx, |icons, cx| icons.clear_session(cx));
        }
        // L2 页只记录整页是否包含私有仓；丢弃当前在线页及在途请求，保留本地搜索。
        if !self.search.online_query.is_empty() || !self.catalog.online_apps.is_empty() {
            self.catalog.set_online_apps(Vec::new());
            self.search.search_seq = self.search.search_seq.wrapping_add(1);
            self.search.reset_online_state(self.search.search_seq);
            self.platform_filter.advance_backfill_seq();
            if let Some(icons) = &self.icon_store {
                icons.update(cx, |icons, _| {
                    icons.advance_search_gate(Some(self.search.current_search_id.clone()));
                });
            }
        }
        let private_ids = self.enrich_cache.clear_private_repos();
        for id in &private_ids {
            self.set_platform_other(id, false);
        }
        self.search.list_cache.clear_private_entries(&private_ids);
        self.starred_session.forget_private_queries(&private_ids);
    }

    pub fn set_online_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.catalog.set_online_apps(apps);
        cx.notify();
    }

    pub fn set_uncataloged_extra_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.catalog.set_uncataloged_extras(apps);
        cx.notify();
    }

    pub fn mask_recent_views(&mut self, cx: &mut Context<Self>) {
        let now_sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1);
        let shown = self.catalog.recently_viewed.iter();
        let latest = shown.map(|item| item.viewed_at).max().unwrap_or(0);
        self.catalog.recent_views_mask.mark_cleared(latest, now_sec);
        self.catalog.clear_recently_viewed();
        self.persist_recent_views_mask(cx);
        cx.notify();
    }

    pub fn unmask_recent_view(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(1);
        if self.catalog.recent_views_mask.unmask_app(app_id, now_ms) {
            self.persist_recent_views_mask(cx);
        }
    }

    /// 详情拉取落定后写透 `CatalogStore`、`PlatformFilterStore`、`LibraryStore` 与 `IconStore`。
    pub fn apply_detail_write_through(
        &mut self,
        detail: &yezi_core::models::AppDetail,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(&detail.core.id);
        if key.is_empty() {
            return;
        }
        // 离线详情仅供弹窗展示，不能回滚本地库已确认的版本和发版日期。
        if detail.is_stale == Some(true)
            && self
                .catalog
                .merged_by_key(&key)
                .is_some_and(|row| row.core.source.as_deref() == Some("local"))
        {
            return;
        }
        if detail.is_private {
            self.enrich_cache
                .record_private_repos(std::slice::from_ref(&key));
        }
        self.catalog.patch_detail_summary(detail);
        if let Some(hydrated) = self.library.installed_hydrated_by_id.get_mut(&key) {
            hydrated.core = detail.core.clone();
        }
        self.refresh_installed_platform(&key);
        if !detail.core.platforms.is_empty() {
            self.set_platform_other(&key, false);
        } else if detail.is_stale != Some(true) {
            self.set_platform_other(&key, true);
        }
        if let Some(icon_store) = &self.icon_store {
            let raw_icon = detail.core.icon.trim();
            if !raw_icon.is_empty() {
                let path = PathBuf::from(raw_icon);
                if is_local_image_path(&path) {
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_hit(AdmitIconHitArgs::local(&key, path), cx);
                    });
                } else if is_remote_http_url(raw_icon) {
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_hit(AdmitIconHitArgs::remote(&key, raw_icon), cx);
                    });
                }
            }
        }
        cx.notify();
    }

    /// 同步重拉权威目录 `full_catalog_apps` 与 `custom_app_entries`，并重标最近浏览行。
    pub fn reload_catalog_and_custom(&mut self, cx: &mut Context<Self>) {
        self.invalidate_updates(None, cx);
        self.reload_catalog_rows(cx);
    }

    pub(super) fn reload_catalog_rows(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        let seq = self.catalog_load_seq;
        let core = Arc::clone(&global.core);

        let query = self.catalog.search_query.trim();
        if !query.is_empty() {
            let query = query.to_owned();
            // 已移除源的条目不能在重查完成前或失败后继续显示。
            self.catalog.set_search_local_apps(Vec::new());
            if crate::views::ViewRoute::from_store(self) == crate::views::ViewRoute::HomeSearch {
                self.run_local_catalog_search(query, cx);
            } else {
                // Invalidate immediately, but leave the read for the next active subscriber.
                self.local_search_read.cancel();
                self.search.begin_local_search();
            }
        }

        spawn_core(
            cx,
            async move {
                let custom = core.custom().list_custom_apps(true).unwrap_or_default();
                let catalog = core
                    .catalog()
                    .search_apps("", None, None)
                    .await
                    .unwrap_or_default();
                (custom, catalog)
            },
            move |this, (custom_entries, catalog_apps), cx| {
                if this.catalog_load_seq != seq {
                    return;
                }
                this.library.set_custom_app_entries(custom_entries.clone());
                this.catalog
                    .sync_local_library_from_entries(&custom_entries);
                this.catalog.set_full_catalog_apps(catalog_apps);
                this.preheat_top_30_icons(cx);
                this.hydrate_missing_installed_platforms(cx);
                cx.notify();
            },
        )
        .detach();
    }

    pub fn reload_catalog_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        let seq = self.catalog_load_seq;
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move { core.catalog().search_apps("", None, None).await },
            move |this, res, cx| {
                if this.catalog_load_seq != seq {
                    return;
                }
                if let Ok(next_apps) = res {
                    this.catalog.set_full_catalog_apps(next_apps);
                    this.preheat_top_30_icons(cx);
                    this.hydrate_missing_installed_platforms(cx);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    pub fn reload_custom_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.custom_reload_seq = self.custom_reload_seq.wrapping_add(1);
        let seq = self.custom_reload_seq;
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move { core.custom().list_custom_apps(true) },
            move |this, res, cx| {
                if this.custom_reload_seq != seq {
                    return;
                }
                if let Ok(entries) = res {
                    this.library.set_custom_app_entries(entries.clone());
                    this.catalog.sync_local_library_from_entries(&entries);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    /// 写入完成后标记「最近浏览」待刷新，离屏期间的多次浏览合并到下次进入精选。
    pub fn record_app_view(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let id = app_id.trim().to_string();
        if id.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.social().record_app_view(&id) },
            |this, res, cx| match res {
                Ok(()) => {
                    this.recent_views_revision = this.recent_views_revision.wrapping_add(1);
                    this.recent_views_dirty = true;
                    this.refresh_recent_views_if_needed(cx);
                }
                Err(err) => log::warn!(target: "app", "record_app_view failed reason={err}"),
            },
        )
        .detach();
    }

    /// 冷启动即水合不在目录内的收藏 / 关注条目，使侧栏收藏计数无需先进入收藏页。
    pub fn hydrate_uncataloged_favorites(&mut self, cx: &mut Context<Self>) {
        use crate::views::favorites::uncataloged_join::{
            fetch_uncataloged_union, find_missing_uncataloged_ids,
        };
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let missing = find_missing_uncataloged_ids(
            &self.library.favorite_ids,
            &self.library.watched_ids,
            self.catalog.merged_catalog_id_set(),
        );
        if missing.is_empty() {
            return;
        }
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { fetch_uncataloged_union(&core, missing).await },
            |this, pending, cx| {
                let rows = pending.apply(&this.catalog);
                if rows.is_empty() {
                    return;
                }
                let mut by_id: HashMap<String, AppSummary> = this
                    .catalog
                    .uncataloged_extra_apps
                    .iter()
                    .map(|a| (canonical_lookup_id(&a.core.id), a.clone()))
                    .collect();
                for row in rows {
                    by_id.insert(canonical_lookup_id(&row.core.id), row);
                }
                this.set_uncataloged_extra_apps(by_id.into_values().collect(), cx);
            },
        )
        .detach();
    }

    pub(crate) fn refresh_recent_views_if_needed(&mut self, cx: &mut Context<Self>) {
        if !self.recent_views_dirty
            || self.current_view() != ViewType::Home
            || !self.catalog.search_query.trim().is_empty()
        {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.recent_views_dirty = false;
        let revision = self.recent_views_revision;
        crate::frame_trace::count("request.recent_views");
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.social().get_recently_viewed_apps().await },
            move |this, res, cx| {
                if revision != this.recent_views_revision {
                    return;
                }
                if let Ok(items) = res {
                    this.catalog.set_recently_viewed(items);
                    cx.notify();
                } else {
                    this.recent_views_dirty = true;
                }
            },
        )
        .detach();
    }

    pub(super) fn reload_after_data_import(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let custom_seq = self.custom_reload_seq;
        let settings_serial = self.settings_serial;
        self.settings_reload_serial = self.settings_reload_serial.wrapping_add(1);
        let reload_serial = self.settings_reload_serial;
        let pending_keys = self
            .pending_settings
            .keys()
            .cloned()
            .collect::<HashSet<_>>();
        let social_serials = self.social_write_serials.clone();
        spawn_core(
            cx,
            async move {
                let db_core = Arc::clone(&core);
                core.blocking(move || {
                    Ok((
                        db_core.settings().get_settings().ok(),
                        db_core.social().get_favorites().ok(),
                        db_core.social().get_watched_apps().ok(),
                        db_core.custom().list_custom_apps(true).ok(),
                    ))
                })
                .await
            },
            move |this, result, cx| {
                let Ok((settings, favorites, watched, custom)) = result else {
                    return;
                };
                if reload_serial != this.settings_reload_serial {
                    return;
                }
                if let Some(settings) = settings {
                    for (key, value) in settings {
                        if !pending_keys.contains(&key)
                            && !this.pending_settings.contains_key(&key)
                            && this
                                .last_setting_edits
                                .get(&key)
                                .is_none_or(|serial| *serial <= settings_serial)
                        {
                            this.persisted_settings.insert(key, value);
                        }
                    }
                    this.render_effective_settings(None, cx);
                    cx.emit(AppEvent::ImportedSettingsReady);
                }
                if this.social_write_serials == social_serials {
                    if let Some(favorites) = favorites {
                        this.library.set_favorites_from_raw(&favorites);
                    }
                    if let Some(watched) = watched {
                        this.library.set_watched_from_entries(&watched);
                    }
                }
                if custom_seq == this.custom_reload_seq {
                    if let Some(custom) = custom {
                        this.library.set_custom_app_entries(custom.clone());
                        this.catalog.sync_local_library_from_entries(&custom);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }
}

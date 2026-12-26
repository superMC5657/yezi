//! 平台筛选：选中集合持久化、计数上报、`Other` 确认与按需平台回填。

use super::*;

impl AppStore {
    // ── 平台筛选与视图分布槽 ───────────────────────────────────────────────────

    pub fn toggle_platform(&mut self, id: PlatformId, cx: &mut Context<Self>) {
        self.platform_filter.toggle_platform(id);
        self.persist_platform_filter(cx);
        cx.notify();
    }

    pub fn set_selected_platforms(
        &mut self,
        selected: BTreeSet<PlatformId>,
        cx: &mut Context<Self>,
    ) {
        self.platform_filter.set_selected(selected);
        self.persist_platform_filter(cx);
        cx.notify();
    }

    pub fn reset_platform_filter(&mut self, cx: &mut Context<Self>) {
        self.platform_filter.reset();
        self.persist_platform_filter(cx);
        cx.emit(AppEvent::ResetPlatformFilter);
        cx.notify();
    }

    pub fn report_view_platform_counts(
        &mut self,
        view: ViewType,
        counts: Option<PlatformCounts>,
        cx: &mut Context<Self>,
    ) {
        let prev = self.platform_filter.view_platform_counts;
        self.platform_filter
            .report_view_counts(self.navigation.current_view, view, counts);
        if self.platform_filter.view_platform_counts != prev {
            cx.notify();
        }
    }

    pub(super) fn set_platform_other(&mut self, key: &str, confirmed: bool) -> bool {
        if !self.platform_filter.set_confirmed_other(key, confirmed) {
            return false;
        }
        self.catalog.search_revision = self.catalog.search_revision.wrapping_add(1);
        if self.catalog.merged_platform_pending(key) {
            self.catalog.platform_revision = self.catalog.platform_revision.wrapping_add(1);
        }
        true
    }

    /// 仅目录内的空平台行能改变发现页候选，其他结果只影响各自列表。
    pub fn mark_platform_other_ids(&mut self, ids: &[String]) -> bool {
        let mut changed = false;
        for id in ids {
            changed |= self.set_platform_other(&canonical_lookup_id(id), true);
        }
        changed
    }

    pub fn confirm_platform_other_ids(&mut self, ids: &[String], cx: &mut Context<Self>) {
        if self.mark_platform_other_ids(ids) {
            cx.notify();
        }
    }

    /// 只更新已存在的卡片，保留各列表及共享池的原始时间和私有标记。
    fn cached_repo_cards_mut(&mut self, key: &str) -> impl Iterator<Item = &mut AppSummary> {
        [
            self.enrich_cache.cached_card_mut(key),
            self.search.list_cache.cached_card_mut(key),
            self.starred_session.cached_card_mut(key),
        ]
        .into_iter()
        .flatten()
        .filter(|card| card.core.is_cataloged != Some(true))
    }

    /// 磁盘与网络共用分页镜像。只传播富卡池按时间选定的结论，不延长分页或确认的有效期。
    pub(crate) fn restore_repo_card(
        &mut self,
        card: yezi_core::models::HydratedRepoCard,
        now_ms: u64,
    ) -> (AppSummary, bool) {
        let (row, other) = self.enrich_cache.restore_card(card, now_ms);
        if other
            && row.core.platforms.is_empty()
            && self.enrich_cache.fresh_card(&row.core.id, now_ms).is_some()
        {
            self.sync_empty_release(&canonical_lookup_id(&row.core.id), &row);
        }
        (row, other)
    }

    pub(crate) fn reset_repo_release(&mut self, row: &AppSummary) {
        let key = canonical_lookup_id(&row.core.id);
        self.set_platform_other(&key, false);
        self.enrich_cache.unmark_confirmed_other(&key);
        self.sync_empty_release(&key, row);
    }

    fn sync_empty_release(&mut self, key: &str, row: &AppSummary) {
        for cached in self.cached_repo_cards_mut(key) {
            RepoEnrichCache::reset_release_fields(cached, row);
        }
    }

    /// 搜索和 Star 的确认空结果必须先覆盖各列表的旧发布，避免组卡时补回已撤下的版本。
    pub(crate) fn apply_list_signals(
        &mut self,
        rows: &[AppSummary],
        private_ids: &[String],
        confirmed: &[String],
        stale: bool,
        cx: &mut Context<Self>,
    ) {
        self.enrich_cache.record_private_repos(private_ids);
        if stale || confirmed.is_empty() {
            return;
        }
        let now = crate::utils::time::now_epoch_ms();
        let keys: HashSet<_> = confirmed.iter().map(|id| canonical_lookup_id(id)).collect();
        for row in rows {
            if keys.contains(&canonical_lookup_id(&row.core.id))
                && row.core.is_cataloged != Some(true)
                && row.core.platforms.is_empty()
            {
                self.reset_repo_release(row);
            }
        }
        for key in confirmed {
            self.enrich_cache.mark_confirmed_other(key, now);
        }
        self.confirm_platform_other_ids(confirmed, cx);
    }

    pub(crate) fn record_starred_page(
        &mut self,
        key: &str,
        page: u32,
        result: &yezi_core::models::StarredPageResult,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let stale = result.is_stale == Some(true);
        self.apply_list_signals(
            &result.rows,
            &result.private_ids,
            &result.confirmed_other_ids,
            stale,
            cx,
        );
        self.starred_session
            .record_network_page(key, page, result, now_ms);
        if !stale {
            for row in &result.rows {
                if row.core.is_cataloged != Some(true) {
                    self.enrich_cache
                        .put_card(&row.core.id, row.clone(), now_ms);
                }
            }
        }
    }

    /// 批量调用 `yezi-core` `get_platforms_lite` 为空平台未收录行回填平台，并写回 `resolved_other_ids` 与卡片缓存。
    pub fn lazy_backfill_platforms(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_platform_backfill(summaries, force_refresh, false, cx, |_, _, _| {});
    }

    /// 与 [`Self::lazy_backfill_platforms`] 相同，并在回填完成后回传结果，供持有本地列表副本的视图
    /// （如 `Trends` / `Launchpad`）同步补丁；搜索或账号世代变化时不交付过期补丁。
    pub fn lazy_backfill_platforms_then(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
        on_done: impl FnOnce(&mut Self, &PlatformBackfillOutcome, &mut Context<Self>) + 'static,
    ) {
        self.run_platform_backfill(summaries, force_refresh, true, cx, on_done);
    }

    fn run_platform_backfill(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        needs_delivery: bool,
        cx: &mut Context<Self>,
        on_done: impl FnOnce(&mut Self, &PlatformBackfillOutcome, &mut Context<Self>) + 'static,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let filter = &self.platform_filter;
        let confirmed;
        let skip = if force_refresh {
            confirmed = &filter.resolved_other_ids - &filter.failed_other_ids;
            &confirmed
        } else {
            &filter.resolved_other_ids
        };
        // 持有独立行副本的视图必须收到本轮回调。等价网络请求由核心合并。
        let empty = HashSet::new();
        let targets = select_list_lite_targets(
            summaries,
            skip,
            if needs_delivery {
                &empty
            } else {
                &filter.inflight_backfill
            },
            LITE_TARGET_CAP,
        );
        if targets.is_empty() {
            return;
        }
        let seq = self.platform_filter.backfill_seq;
        let core = Arc::clone(&global.core);
        let claimed_keys: Vec<String> = targets
            .iter()
            .filter(|target| {
                self.platform_filter
                    .inflight_backfill
                    .insert(target.key.clone())
            })
            .map(|target| target.key.clone())
            .collect();

        spawn_core(
            cx,
            async move {
                let ids = targets.into_iter().map(|target| target.lite_id).collect();
                let items = core
                    .detail()
                    .get_platforms_lite_batch(ids, force_refresh)
                    .await;
                (claimed_keys, PlatformBackfillOutcome::from_batch(items))
            },
            move |this, (claimed, outcome), cx| {
                if this.platform_filter.backfill_seq != seq {
                    let outcome = PlatformBackfillOutcome {
                        stale: true,
                        ..Default::default()
                    };
                    on_done(this, &outcome, cx);
                    return;
                }
                for key in claimed {
                    this.platform_filter.inflight_backfill.remove(&key);
                }
                this.enrich_cache.record_private_repos(&outcome.private_ids);
                let mut changed = false;
                if !outcome.patched.is_empty() {
                    this.catalog.patch_platforms(&outcome.patched);
                    for (key, platforms) in &outcome.patched {
                        this.set_platform_other(key, false);
                        this.enrich_cache.unmark_confirmed_other(key);
                        for cached in this.cached_repo_cards_mut(key) {
                            cached.core.platforms.clone_from(platforms);
                        }
                        if let Some(entry) = this.library.installed_hydrated_by_id.get_mut(key) {
                            entry.core.platforms = platforms.clone();
                            this.refresh_installed_platform(key);
                        }
                    }
                    changed = true;
                }
                if !outcome.confirmed_other.is_empty()
                    && this.mark_platform_other_ids(&outcome.confirmed_other)
                {
                    changed = true;
                }
                for key in &outcome.failed {
                    if !this.platform_filter.resolved_other_ids.contains(key)
                        && this.set_platform_other(key, true)
                    {
                        this.platform_filter.failed_other_ids.insert(key.clone());
                        changed = true;
                    }
                }
                if changed {
                    this.platform_backfill_generation =
                        this.platform_backfill_generation.wrapping_add(1);
                    cx.notify();
                }
                on_done(this, &outcome, cx);
            },
        )
        .detach();
    }
}

/// [`AppStore::lazy_backfill_platforms_then`] 回传的回填结果。
#[derive(Debug, Clone, Default)]
pub struct PlatformBackfillOutcome {
    /// canonical id → 回填得到的平台列表。
    pub patched: HashMap<String, Vec<String>>,
    /// 确认无平台信息、归入 `Other` 的 canonical id。
    pub confirmed_other: Vec<String>,
    pub failed: Vec<String>,
    private_ids: Vec<String>,
    /// 回填期间搜索世代已变化，结果未写回目录。
    pub stale: bool,
}

impl PlatformBackfillOutcome {
    fn from_batch(items: Vec<yezi_core::services::PlatformLiteBatchItem>) -> Self {
        let mut outcome = Self::default();
        for item in items {
            use yezi_core::models::PlatformOutcome;
            if item.result.as_ref().is_some_and(|result| result.is_private) {
                outcome.private_ids.push(item.id.clone());
                outcome.private_ids.extend(item.input_ids.iter().cloned());
            }
            match item.outcome() {
                PlatformOutcome::Known => {
                    if let Some(result) = item.result {
                        outcome.patched.insert(item.id, result.platforms);
                    }
                }
                PlatformOutcome::ConfirmedOther => outcome.confirmed_other.push(item.id),
                PlatformOutcome::TemporaryOther => outcome.failed.push(item.id),
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_batch_only_confirms_successful_rows() {
        let items = [
            "app",
            "empty",
            "limited",
            "stale",
            "stale-mac",
            "error-with-data",
        ]
        .into_iter()
        .map(|name| {
            let id = format!("org/{name}");
            yezi_core::services::PlatformLiteBatchItem {
                input_ids: vec![id.clone()],
                result: (name != "limited").then(|| yezi_core::models::PlatformsLiteResult {
                    id: id.clone(),
                    platforms: match name {
                        "app" | "error-with-data" => vec!["linux".into()],
                        "stale-mac" => vec!["macos".into()],
                        _ => vec![],
                    },
                    is_private: name == "empty",
                    is_stale: name.starts_with("stale").then_some(true),
                    from_cache: name.starts_with("stale"),
                }),
                error: matches!(name, "limited" | "error-with-data").then(|| "rate limited".into()),
                id,
            }
        })
        .collect();
        let outcome = PlatformBackfillOutcome::from_batch(items);
        assert_eq!(outcome.patched.len(), 1);
        assert_eq!(outcome.patched["org/app"], ["linux"]);
        assert_eq!(outcome.confirmed_other, ["org/empty"]);
        assert!(outcome.private_ids.contains(&"org/empty".to_string()));
        assert!(!outcome.private_ids.contains(&"org/app".to_string()));
        assert_eq!(
            outcome.failed,
            [
                "org/limited",
                "org/stale",
                "org/stale-mac",
                "org/error-with-data"
            ]
        );

        let rows = [
            "org/empty",
            "org/limited",
            "org/stale",
            "org/stale-mac",
            "org/error-with-data",
        ]
        .map(|id| {
            let mut row = crate::stores::tests::make_summary(id, &[]);
            row.core.is_cataloged = Some(false);
            row
        });
        let confirmed = outcome.confirmed_other.into_iter().collect();
        let retry = select_list_lite_targets(&rows, &confirmed, &HashSet::new(), 0);
        assert_eq!(
            retry
                .iter()
                .map(|target| target.key.as_str())
                .collect::<Vec<_>>(),
            [
                "org/limited",
                "org/stale",
                "org/stale-mac",
                "org/error-with-data"
            ]
        );
    }

    #[gpui::test]
    fn failed_platform_is_other_until_manual_refresh(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (tokio, core) = crate::stores::tests::make_test_core(dir.path());
        let store = cx.update(|cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            YeziGlobal::init(cx, core, tokio);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        crate::test_support::wait_until(cx, |cx| store.read(cx).is_startup_loaded());
        // 无效坐标让核心确定性地返回单行错误，无需访问 GitHub。
        let id = "bad-coordinate";
        let mut row = crate::stores::tests::make_summary(id, &[]);
        row.core.is_cataloged = Some(false);
        let request = |force, cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                store.update(cx, |s, cx| {
                    s.lazy_backfill_platforms(std::slice::from_ref(&row), force, cx);
                    s.platform_filter.inflight_backfill.contains(id)
                })
            })
        };
        assert!(request(false, cx));
        crate::test_support::wait_until(cx, |cx| {
            store.read(cx).platform_filter.inflight_backfill.is_empty()
        });
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(s.platform_filter.resolved_other_ids.contains(id));
            assert!(!s
                .enrich_cache()
                .confirmed_other_fresh(id, crate::utils::time::now_epoch_ms()));
        });
        assert!(!request(false, cx));
        assert!(request(true, cx));
        crate::test_support::wait_until(cx, |cx| {
            store.read(cx).platform_filter.inflight_backfill.is_empty()
        });
    }

    #[gpui::test]
    fn private_other_from_platform_batch_is_forgotten_on_logout(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (tokio, core) = crate::stores::tests::make_test_core(dir.path());
        let id = "startup-lane/private-fixture";
        let mut row = crate::stores::tests::make_summary(id, &[]);
        row.core.is_cataloged = Some(false);
        {
            let db = core.state.db().unwrap();
            db.patch_repo_card_platforms(id, "startup-lane", "private-fixture", &[], None, true)
                .unwrap();
            db.mark_repo_card_private(id).unwrap();
        }
        let store = cx.update(|cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            YeziGlobal::init(cx, core, tokio);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        crate::test_support::wait_until(cx, |cx| store.read(cx).is_startup_loaded());
        store.update(cx, |s, cx| s.lazy_backfill_platforms(&[row], false, cx));
        crate::test_support::wait_until(cx, |cx| {
            store.read(cx).platform_filter.inflight_backfill.is_empty()
        });
        store.update(cx, |s, cx| {
            assert!(s.platform_filter.resolved_other_ids.contains(id));
            assert!(s.enrich_cache.is_private_repo(id));
            s.handle_core_event(&CoreEvent::OAuthExpired, cx);
            assert!(!s.platform_filter.resolved_other_ids.contains(id));
            assert!(!s.enrich_cache.is_private_repo(id));
        });
    }

    #[gpui::test]
    fn old_public_platform_batch_cannot_apply_after_same_account_recovery(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::cell::RefCell;
        use std::rc::Rc;

        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let (tokio, core) = crate::stores::tests::make_test_core(dir.path());
        let id = "startup-lane/public-fixture";
        let mut row = crate::stores::tests::make_summary(id, &[]);
        row.core.is_cataloged = Some(false);
        core.state
            .db()
            .unwrap()
            .patch_repo_card_platforms(
                id,
                "startup-lane",
                "public-fixture",
                &["linux".to_owned()],
                None,
                false,
            )
            .unwrap();
        let store = cx.update(|cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            YeziGlobal::init(cx, core, tokio);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        crate::test_support::wait_until(cx, |cx| store.read(cx).is_startup_loaded());

        let fresh = Rc::new(RefCell::new(None));
        let first = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            store.update(cx, |store, cx| {
                let user = OAuthUser {
                    login: "same-user".into(),
                    avatar_url: String::new(),
                    has_list_scope: false,
                    has_org_scope: false,
                    is_expired: false,
                };
                store.apply_oauth_user(Some(user), cx);
                let old = Rc::clone(&first);
                store.lazy_backfill_platforms_then(
                    &[row.clone()],
                    false,
                    cx,
                    move |_, result, _| {
                        old.replace(Some(result.clone()));
                    },
                );
                // Buffered/recovered 401 notification can follow login to the same visible
                // identity. The event itself invalidates the previous credential generation.
                store.handle_pumped_event(&CoreEvent::OAuthExpired, true, cx);
                let mut page = yezi_core::models::StarredPageResult {
                    rows: vec![row.clone()],
                    has_more: false,
                    is_stale: Some(true),
                    private_ids: vec![],
                    confirmed_other_ids: vec![],
                };
                store.record_starred_page("user:alice", 1, &page, 500, cx);
                assert!(store.enrich_cache.peek_card(id).is_none());
                page.is_stale = None;
                store.record_starred_page("user:alice", 1, &page, 1000, cx);
                let out = Rc::clone(&fresh);
                store.lazy_backfill_platforms_then(&[row], false, cx, move |_, result, _| {
                    out.replace(Some(result.clone()));
                });
                assert!(store.platform_filter.inflight_backfill.contains(id));
                assert_eq!(store.library.active_login(), Some("same-user"));
            });
        });
        crate::test_support::wait_until(cx, |_| first.borrow().is_some());
        let old = first.borrow();
        let old = old.as_ref().unwrap();
        assert!(old.stale, "old request must not patch the new session");
        assert!(old.patched.is_empty() && old.confirmed_other.is_empty());

        crate::test_support::wait_until(cx, |_| fresh.borrow().is_some());
        let fresh = fresh.borrow();
        let fresh = fresh.as_ref().unwrap();
        assert!(!fresh.stale);
        assert_eq!(fresh.patched[id], ["linux"]);
        store.update(cx, |s, _| {
            let (rows, _, is_fresh) = s
                .starred_session
                .read_page("user:alice", 1, 601_000)
                .unwrap();
            assert!(!is_fresh);
            assert_eq!(rows[0].core.platforms, ["linux"]);
            assert_eq!(
                s.enrich_cache.peek_card(id).unwrap().core.platforms,
                ["linux"]
            );
        });
    }
}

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

    /// 批量调用 `yezi-core` `get_platforms_lite` 为空平台未收录行回填平台，并写回 `resolved_other_ids` 与卡片缓存。
    pub fn lazy_backfill_platforms(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.lazy_backfill_platforms_then(summaries, force_refresh, cx, |_, _, _| {});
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
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let targets = select_list_lite_targets(
            summaries,
            &self.platform_filter.resolved_other_ids,
            &self.platform_filter.inflight_backfill,
            LITE_TARGET_CAP,
        );
        if targets.is_empty() {
            return;
        }
        for t in &targets {
            self.platform_filter.inflight_backfill.insert(t.key.clone());
        }
        let seq = self.platform_filter.backfill_seq;
        let core = Arc::clone(&global.core);
        let claimed_keys: Vec<String> = targets.iter().map(|t| t.key.clone()).collect();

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
                for key in claimed {
                    this.platform_filter.inflight_backfill.remove(&key);
                }
                if this.platform_filter.backfill_seq != seq {
                    let outcome = PlatformBackfillOutcome {
                        stale: true,
                        ..Default::default()
                    };
                    on_done(this, &outcome, cx);
                    return;
                }
                let mut changed = false;
                if !outcome.patched.is_empty() {
                    this.catalog.patch_platforms(&outcome.patched);
                    for (key, platforms) in &outcome.patched {
                        this.set_platform_other(key, false);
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
    /// 回填期间搜索世代已变化，结果未写回目录。
    pub stale: bool,
}

impl PlatformBackfillOutcome {
    fn from_batch(items: Vec<yezi_core::services::PlatformLiteBatchItem>) -> Self {
        let mut outcome = Self::default();
        for item in items {
            let Some(result) = item.result.filter(|r| r.is_stale != Some(true)) else {
                continue;
            };
            if result.platforms.is_empty() {
                outcome.confirmed_other.push(item.id);
            } else {
                outcome.patched.insert(item.id, result.platforms);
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
        let items = ["app", "empty", "limited", "stale"]
            .into_iter()
            .map(|name| {
                let id = format!("org/{name}");
                yezi_core::services::PlatformLiteBatchItem {
                    input_ids: vec![id.clone()],
                    result: (name != "limited").then(|| yezi_core::models::PlatformsLiteResult {
                        id: id.clone(),
                        platforms: if name == "app" {
                            vec!["linux".into()]
                        } else {
                            vec![]
                        },
                        is_stale: (name == "stale").then_some(true),
                        from_cache: false,
                    }),
                    error: (name == "limited").then(|| "rate limited".into()),
                    id,
                }
            })
            .collect();
        let outcome = PlatformBackfillOutcome::from_batch(items);
        assert_eq!(outcome.patched.len(), 1);
        assert_eq!(outcome.patched["org/app"], ["linux"]);
        assert_eq!(outcome.confirmed_other, ["org/empty"]);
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
                assert_eq!(store.library.active_login(), Some("same-user"));
            });
        });
        crate::test_support::wait_until(cx, |_| first.borrow().is_some());
        let old = first.borrow();
        let old = old.as_ref().unwrap();
        assert!(old.stale, "old request must not patch the new session");
        assert!(old.patched.is_empty() && old.confirmed_other.is_empty());

        let fresh = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            store.update(cx, |store, cx| {
                let out = Rc::clone(&fresh);
                store.lazy_backfill_platforms_then(&[row], false, cx, move |_, result, _| {
                    out.replace(Some(result.clone()));
                });
            });
        });
        crate::test_support::wait_until(cx, |_| fresh.borrow().is_some());
        let fresh = fresh.borrow();
        let fresh = fresh.as_ref().unwrap();
        assert!(!fresh.stale);
        assert_eq!(fresh.patched[id], ["linux"]);
    }
}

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
        if self
            .catalog
            .merged_by_key(key)
            .is_some_and(|row| row.core.platforms.is_empty())
        {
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
    /// （如 `Trends` / `Launchpad`）同步补丁；搜索世代已变时 `outcome.stale = true` 且不写回目录。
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
                let mut patched: HashMap<String, Vec<String>> = HashMap::new();
                let mut confirmed_empty: Vec<String> = Vec::new();
                for chunk in targets.chunks(LITE_BATCH_SIZE) {
                    let mut set = tokio::task::JoinSet::new();
                    for target in chunk {
                        let core_cloned = Arc::clone(&core);
                        let key = target.key.clone();
                        let lite_id = target.lite_id.clone();
                        set.spawn(async move {
                            let res = core_cloned
                                .detail()
                                .get_platforms_lite(&lite_id, force_refresh)
                                .await;
                            (key, res)
                        });
                    }
                    while let Some(joined) = set.join_next().await {
                        if let Ok((key, Ok(res))) = joined {
                            if !res.platforms.is_empty() {
                                patched.insert(key, res.platforms);
                            } else if res.is_stale != Some(true) {
                                confirmed_empty.push(key);
                            }
                        }
                    }
                }
                (claimed_keys, patched, confirmed_empty)
            },
            move |this, (claimed, patched, confirmed_empty), cx| {
                for key in claimed {
                    this.platform_filter.inflight_backfill.remove(&key);
                }
                if this.platform_filter.backfill_seq != seq {
                    let outcome = PlatformBackfillOutcome {
                        patched,
                        confirmed_other: confirmed_empty,
                        stale: true,
                    };
                    on_done(this, &outcome, cx);
                    return;
                }
                let mut changed = false;
                if !patched.is_empty() {
                    this.catalog.patch_platforms(&patched);
                    for (key, platforms) in &patched {
                        this.set_platform_other(key, false);
                        if let Some(entry) = this.library.installed_hydrated_by_id.get_mut(key) {
                            entry.core.platforms = platforms.clone();
                            this.refresh_installed_platform(key);
                        }
                    }
                    changed = true;
                }
                if !confirmed_empty.is_empty() && this.mark_platform_other_ids(&confirmed_empty) {
                    changed = true;
                }
                if changed {
                    this.platform_backfill_generation =
                        this.platform_backfill_generation.wrapping_add(1);
                    cx.notify();
                }
                let outcome = PlatformBackfillOutcome {
                    patched,
                    confirmed_other: confirmed_empty,
                    stale: false,
                };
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

//! 本地库：已装/更新/规则/账号刷新、自定义条目生命周期、收藏、关注与隐藏。

use super::*;
use yezi_core::models::WatchDismissedEntry;
use yezi_core::services::catalog_draft::RepoDraft;
use yezi_core::services::DraftWrite;

/// 写入回执与随后的列表刷新相互独立。刷新失败不撤销已提交的写入。
struct EntryReceipt {
    /// 发起写入时的草稿与目录刷新序号。
    baseline: (u64, u64),
    id: String,
    /// 写入后的条目，删除后为空。
    entry: Option<CustomAppEntry>,
    refresh: yezi_core::AppResult<(Vec<CustomAppEntry>, Vec<AppSummary>)>,
}

impl EntryReceipt {
    async fn load(
        core: &CoreRuntime,
        baseline: (u64, u64),
        id: String,
        entry: Option<CustomAppEntry>,
    ) -> Self {
        let refresh = async {
            let custom = core.custom().list_custom_apps(true)?;
            let catalog = core.catalog().search_apps("", None, None).await?;
            Ok((custom, catalog))
        }
        .await;
        Self {
            baseline,
            id,
            entry,
            refresh,
        }
    }

    async fn saved(core: &CoreRuntime, baseline: (u64, u64), entry: CustomAppEntry) -> Self {
        Self::load(core, baseline, entry.id.clone(), Some(entry)).await
    }
}

/// 收录条目的状态变更。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryChange {
    /// 草稿收录进本地。
    Collect,
    /// 本地收录标记为已提交，附 Issue 链接。
    MarkSubmitted(String),
    /// 本地收录退回草稿。
    Revert,
    /// 已提交退回本地收录。
    Withdraw,
    Delete(String),
}

const ENTRY_CHANGED: &str = "pending.entry_changed";

impl EntryChange {
    fn apply(&self, core: &CoreRuntime, id: &str) -> yezi_core::AppResult<Option<CustomAppEntry>> {
        let custom = core.custom();
        match self {
            Self::Collect => custom.collect_local_app(id),
            Self::MarkSubmitted(url) => custom.mark_submitted(id, url),
            Self::Revert => custom.revert_collected_to_draft(id),
            Self::Withdraw => custom.withdraw_submitted(id),
            Self::Delete(token) => {
                if !custom.delete_custom_app(id, token)? {
                    return Err(yezi_core::AppError::new(ENTRY_CHANGED));
                }
                return Ok(None);
            }
        }
        .map(Some)
    }

    /// 成功提示的语气与文案，以及失败文案。
    const fn messages(&self) -> (NoticeTone, &'static str, &'static str) {
        use NoticeTone::{Info, Success};
        match self {
            Self::Collect => (Success, "pending.collected", "pending.collect_failed"),
            Self::MarkSubmitted(_) => (
                Success,
                "pending.marked_submitted",
                "pending.mark_submitted_failed",
            ),
            Self::Revert => (Info, "pending.reverted", "pending.revert_failed"),
            Self::Withdraw => (Info, "pending.withdrawn", "pending.withdraw_failed"),
            Self::Delete(_) => (Info, "pending.deleted", "pending.delete_failed"),
        }
    }
}

/// 一次收录写入的结果。
#[derive(Debug, Clone)]
pub struct EntryWrite {
    /// 要求的操作已全部完成。保存成功但收录失败时为假，此时 `entry` 仍有值。
    pub done: bool,
    /// 写入后的条目，没有写入或已删除时为空。
    pub entry: Option<CustomAppEntry>,
    pub tone: NoticeTone,
    pub message: String,
}

impl EntryWrite {
    fn failed(tone: NoticeTone, message: String) -> Self {
        Self {
            done: false,
            entry: None,
            tone,
            message,
        }
    }
}

#[derive(Default)]
pub(super) struct WatchCheck {
    generation: u64,
    revision: u64,
    active_with_apps: bool,
    checked: bool,
    in_flight: bool,
    changed_ids: HashSet<String>,
}

impl WatchCheck {
    fn enter(&mut self, active: bool, has_apps: bool) -> bool {
        // 关注列表可能晚于页签加载。检查失败后的状态通知不能触发立即重试。
        let ready = active && has_apps;
        let entered = ready && !self.active_with_apps;
        self.active_with_apps = ready;
        if !entered || self.checked {
            return false;
        }
        self.begin()
    }

    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.finish(false);
    }

    fn begin(&mut self) -> bool {
        if self.in_flight {
            return false;
        }
        self.revision = self.revision.wrapping_add(1);
        self.checked = true;
        self.in_flight = true;
        true
    }

    pub(super) fn note_change(&mut self, app_id: &str) {
        self.revision = self.revision.wrapping_add(1);
        if self.in_flight {
            self.changed_ids.insert(canonical_lookup_id(app_id));
        }
    }

    // 检查期间收到的推送和用户操作优先，其他仓库仍从快照补齐。
    fn apply_snapshot(
        &self,
        library: &mut LibraryStore,
        pending: Vec<WatchUpdatedPayload>,
        dismissed: Option<Vec<WatchDismissedEntry>>,
    ) {
        let changed = |id: &str| self.changed_ids.contains(&canonical_lookup_id(id));
        library.watch_notifications.retain(|n| changed(&n.app_id));
        library
            .watch_notifications
            .extend(pending.into_iter().filter(|n| !changed(&n.app_id)));
        if let Some(dismissed) = dismissed {
            library.dismissed_watches.retain(|n| changed(&n.app_id));
            library
                .dismissed_watches
                .extend(dismissed.into_iter().filter(|n| !changed(&n.app_id)));
        }
    }

    fn finish(&mut self, success: bool) {
        self.changed_ids.clear();
        self.in_flight = false;
        // 检查期间新增关注也会重置 checked，成功返回时保留该重置。
        if !success {
            self.checked = false;
        }
    }
}

impl AppStore {
    pub fn refresh_installed_apps(&mut self, cx: &mut Context<Self>) {
        self.refresh_inventory(false, cx);
    }

    pub(super) fn finish_uninstall_feedback(&mut self, refreshed: bool, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        for name in std::mem::take(&mut self.library.uninstall_feedback) {
            let (text, tone) = match (name, refreshed) {
                (None, true) => continue,
                (None, false) => (
                    t(locale, "toast.inventory_refresh_failed").to_owned(),
                    NoticeTone::Warning,
                ),
                (Some(name), ok) => (
                    t_args(
                        locale,
                        if ok {
                            "toast.uninstall_success"
                        } else {
                            "toast.uninstalled_refresh_failed"
                        },
                        &[("name", &name)],
                    ),
                    if ok {
                        NoticeTone::Success
                    } else {
                        NoticeTone::Warning
                    },
                ),
            };
            self.push_toast_internal(text, tone, cx);
        }
    }

    pub(super) fn accept_inventory(&mut self, seq: (u64, u64), cx: &mut Context<Self>) -> bool {
        // 盘点可以先落盘确认安装，再返回过期的列表甚至报错。
        self.library.history_revision = self.library.history_revision.wrapping_add(1);
        cx.notify();
        if self.library.inventory_superseded(seq) {
            return false;
        }
        if !self.library.inventory_current(seq) {
            self.refresh_installed_apps(cx);
            return false;
        }
        true
    }

    pub(super) fn refresh_inventory(&mut self, check_remote: bool, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        // 较新的盘点接手未完成的手动检查；单项回执则要求重读全表，避免遗漏其他应用。
        self.library.check_after_inventory |= check_remote;
        if self.inventory_mutations_pending != 0 {
            self.inventory_refresh_deferred = true;
            return;
        }
        self.inventory_refresh_deferred = false;
        let seq = self.library.begin_inventory();
        let reader = Arc::clone(&core);
        spawn_core(
            cx,
            async move { reader.installer().get_installed_apps().await },
            move |this, res, cx| {
                if !this.accept_inventory(seq, cx) {
                    return;
                }
                let check_remote = std::mem::take(&mut this.library.check_after_inventory);
                match res {
                    Ok(apps) => {
                        this.downloads
                            .apply_confirmed_installs(&core.installer().downloads_snapshot());
                        this.library.set_installed_apps(apps);
                        this.finish_uninstall_feedback(true, cx);
                        this.refresh_cached_updates(cx);
                        this.hydrate_missing_installed_platforms(cx);
                        cx.notify();
                        if check_remote {
                            this.check_inventory_updates(core, cx);
                        }
                        return;
                    }
                    Err(err) => {
                        this.library.installed_loaded = true;
                        this.library.install_load_error = Some(err.to_string());
                        this.finish_uninstall_feedback(false, cx);
                        if check_remote {
                            this.push_toast_internal(
                                t_args(
                                    Locale::current(cx),
                                    "toast.check_failed",
                                    &[("error", err.to_string().as_str())],
                                ),
                                NoticeTone::Error,
                                cx,
                            );
                        }
                    }
                }
                if check_remote {
                    this.library.is_checking_updates = false;
                    this.library.update_check_progress = None;
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn refresh_cached_updates(&mut self, cx: &mut Context<Self>) {
        self.load_update_snapshot(false, cx);
    }

    pub(crate) fn refresh_updates_after_rule(&mut self, cx: &mut Context<Self>) {
        self.load_update_snapshot(true, cx);
    }

    fn load_update_snapshot(&mut self, recompute: bool, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let updates = core.updates();
        self.updates_revision = self.updates_revision.wrapping_add(1);
        let revision = self.updates_revision;
        spawn_core(
            cx,
            async move {
                if recompute {
                    updates
                        .check_inventory_updates(false)
                        .await
                        .map(|report| report.items)
                } else {
                    core.blocking(move || updates.get_cached_updates()).await
                }
            },
            move |store, result, cx| {
                if store.updates_revision == revision {
                    if let Ok(rows) = result {
                        store.library.replace_updates(rows);
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn refresh_update_rules(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let updates = core.updates();
        self.update_rules_revision = self.update_rules_revision.wrapping_add(1);
        let revision = self.update_rules_revision;
        spawn_core(
            cx,
            async move { core.blocking(move || updates.get_update_rules()).await },
            move |store, result, cx| {
                if store.update_rules_revision == revision {
                    if let Ok(rules) = result {
                        store.library.update_rules = rules;
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub(super) fn apply_oauth_user(&mut self, user: Option<OAuthUser>, cx: &mut Context<Self>) {
        self.oauth_load_seq = self.oauth_load_seq.wrapping_add(1);
        let previous = self.library.active_login().map(str::to_owned);
        self.library.oauth_user = user;
        let current = self.library.active_login();
        let changed = previous
            .as_ref()
            .is_some_and(|prev| current.is_none_or(|login| !prev.eq_ignore_ascii_case(login)));
        self.starred_session.note_login(current);
        if changed || (previous.is_none() && current.is_some()) {
            self.reload_session_notifications(cx);
            self.platform_filter.clear_failed_platforms();
        }
        if changed {
            self.platform_filter.advance_backfill_seq();
            self.repository_stars.reset();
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
                    if let Ok(user) = res {
                        this.apply_oauth_user(user, cx);
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    // ── 本地库与规则写操作（自动刷新全量目录与草稿并重标最近浏览） ───────────────────

    /// 将未收录应用一键「移入收录」存为草稿，并防重入、提示成功/失败。
    pub fn move_in_to_draft(&mut self, app: AppSummary, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(&app.core.id);
        if key.is_empty() || self.library.is_moving_in(&key) {
            return;
        }
        if let Some(forge) = yezi_core::services::catalog_draft::unsupported_forge(&app) {
            let msg = t_args(
                Locale::current(cx),
                "custom.move_in_forge_unsupported",
                &[("forge", forge)],
            );
            self.push_toast_internal(msg, NoticeTone::Error, cx);
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.library.note_optimistic_move_in(&key);
        cx.notify();

        let baseline = self.entry_refresh_sequences();
        spawn_core(
            cx,
            async move {
                let entry = core.custom().move_in_to_draft(app).await?;
                Ok::<_, yezi_core::AppError>(EntryReceipt::saved(&core, baseline, entry).await)
            },
            move |this, res, cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(receipt) => {
                        let msg = t_args(locale, "custom.moved_in", &[("id", &receipt.id)]);
                        let write = this.commit_receipt(receipt, NoticeTone::Success, msg, cx);
                        this.push_toast_internal(write.message, write.tone, cx);
                    }
                    Err(yezi_core::AppError::DraftAlreadyCataloged(id)) => {
                        this.library.rollback_move_in(&key);
                        let msg = t_args(locale, "pending.from_repo.cataloged", &[("id", &id)]);
                        this.push_toast_internal(msg, NoticeTone::Warning, cx);
                    }
                    Err(yezi_core::AppError::DraftIdConflict(id)) => {
                        this.library.rollback_move_in(&key);
                        let msg = t_args(locale, "pending.duplicate_conflict_hint", &[("id", &id)]);
                        this.push_toast_internal(msg, NoticeTone::Warning, cx);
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

    pub(crate) fn entry_refresh_sequences(&self) -> (u64, u64) {
        (self.custom_reload_seq, self.catalog_load_seq)
    }

    /// 应用已落盘的写入并生成提示；列表没能刷新时在提示里一并说明。
    fn commit_receipt(
        &mut self,
        receipt: EntryReceipt,
        mut tone: NoticeTone,
        mut message: String,
        cx: &mut Context<Self>,
    ) -> EntryWrite {
        // 不同行允许并发写入。回执和其他刷新有重叠时，只合并这一行，
        // 再从数据库取完整列表，避免旧快照复活已删除的行。
        let overlap = receipt.baseline != self.entry_refresh_sequences();
        self.custom_reload_seq = self.custom_reload_seq.wrapping_add(1);
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        let EntryReceipt {
            id, entry, refresh, ..
        } = receipt;
        let (entries, catalog) = match refresh {
            Ok((entries, catalog)) if !overlap => (entries, Some(catalog)),
            result => {
                // 至少应用成功落盘的这一行，避免界面停在可重复创建/收录的旧状态。
                let mut entries = self.library.custom_app_entries.take().unwrap_or_default();
                entries.retain(|entry| entry.id != id);
                if let Some(entry) = &entry {
                    entries.insert(0, entry.clone());
                }
                if let Err(err) = result {
                    message.push(' ');
                    message.push_str(&t_args(
                        Locale::current(cx),
                        "pending.refresh_failed",
                        &[("error", &err.to_string())],
                    ));
                    if tone != NoticeTone::Error {
                        tone = NoticeTone::Warning;
                    }
                }
                (entries, None)
            }
        };
        self.catalog.sync_local_library_from_entries(&entries);
        self.library.set_custom_app_entries(entries);
        cx.emit(AppEvent::CustomAppsChanged { app_id: Some(id) });
        if let Some(catalog) = catalog {
            self.catalog.set_full_catalog_apps(catalog);
            self.hydrate_missing_installed_platforms(cx);
            cx.emit(AppEvent::CatalogSynced);
        }
        if overlap {
            self.reload_custom_apps(cx);
            self.reload_catalog_apps(cx);
        }
        cx.notify();
        EntryWrite {
            done: tone != NoticeTone::Error,
            entry,
            tone,
            message,
        }
    }

    /// 把结果交给发起方；它返回假时（例如弹窗已经关闭）改用轻提示。
    fn report_entry_write(
        &mut self,
        write: EntryWrite,
        on_done: impl FnOnce(&mut Self, &EntryWrite, &mut Context<Self>) -> bool,
        cx: &mut Context<Self>,
    ) {
        if !on_done(self, &write, cx) {
            self.push_toast_internal(write.message, write.tone, cx);
        }
        cx.notify();
    }

    /// 按序保存、可选收录、刷新。`on_done` 返回真表示结果已就地显示，不再弹轻提示。
    pub fn write_draft(
        &mut self,
        item: CatalogItem,
        intent: DraftWrite,
        collect: bool,
        on_done: impl FnOnce(&mut Self, &EntryWrite, &mut Context<Self>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&YeziGlobal::global(cx).core);
        let id = item.id.clone();
        let baseline = self.entry_refresh_sequences();
        spawn_core(
            cx,
            async move {
                let custom = core.custom();
                let mut entry = custom.write_custom_draft(item, intent)?;
                let mut collect_error = None;
                if collect {
                    match custom.collect_local_app(&entry.id) {
                        Ok(collected) => entry = collected,
                        Err(error) => collect_error = Some(error),
                    }
                }
                Ok::<_, yezi_core::AppError>((
                    EntryReceipt::saved(&core, baseline, entry).await,
                    collect_error,
                ))
            },
            move |this, result, cx| {
                let locale = Locale::current(cx);
                let write = match result {
                    Err(yezi_core::AppError::DraftAlreadyCataloged(id)) => EntryWrite::failed(
                        NoticeTone::Warning,
                        t_args(locale, "pending.from_repo.cataloged", &[("id", &id)]),
                    ),
                    Err(yezi_core::AppError::DraftIdConflict(id)) => EntryWrite::failed(
                        NoticeTone::Warning,
                        t_args(locale, "pending.duplicate_conflict_hint", &[("id", &id)]),
                    ),
                    Err(err) => EntryWrite::failed(
                        NoticeTone::Error,
                        t_args(
                            locale,
                            "pending.save_failed",
                            &[("id", &id), ("error", &err.to_string())],
                        ),
                    ),
                    Ok((receipt, Some(err))) => {
                        let message = t_args(
                            locale,
                            "pending.saved_collect_failed",
                            &[("id", &id), ("error", &err.to_string())],
                        );
                        this.commit_receipt(receipt, NoticeTone::Error, message, cx)
                    }
                    Ok((receipt, None)) => {
                        let key = if collect {
                            "pending.collected"
                        } else {
                            "pending.saved"
                        };
                        let message = t_args(locale, key, &[("id", &id)]);
                        this.commit_receipt(receipt, NoticeTone::Success, message, cx)
                    }
                };
                this.report_entry_write(write, on_done, cx);
            },
        )
        .detach();
    }

    /// 按仓库地址取得资料并存为草稿。`on_done` 返回真表示结果已就地显示，不再弹轻提示。
    pub fn draft_from_repo(
        &mut self,
        repo: String,
        on_done: impl FnOnce(&mut Self, &EntryWrite, &mut Context<Self>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&YeziGlobal::global(cx).core);
        let baseline = self.entry_refresh_sequences();
        spawn_core(
            cx,
            async move {
                Ok(match core.custom().draft_from_repo(&repo).await? {
                    RepoDraft::Created { entry } => {
                        Ok(EntryReceipt::saved(&core, baseline, *entry).await)
                    }
                    rejected => Err(rejected),
                })
            },
            move |this, result: yezi_core::AppResult<Result<EntryReceipt, RepoDraft>>, cx| {
                let write = this.finish_draft_from_repo(result, cx);
                this.report_entry_write(write, on_done, cx);
            },
        )
        .detach();
    }

    fn finish_draft_from_repo(
        &mut self,
        result: yezi_core::AppResult<Result<EntryReceipt, RepoDraft>>,
        cx: &mut Context<Self>,
    ) -> EntryWrite {
        let locale = Locale::current(cx);
        let rejected = |key, id: &str| {
            EntryWrite::failed(NoticeTone::Warning, t_args(locale, key, &[("id", id)]))
        };
        match result {
            Ok(Ok(receipt)) => {
                let message = t_args(locale, "custom.moved_in", &[("id", &receipt.id)]);
                self.commit_receipt(receipt, NoticeTone::Success, message, cx)
            }
            Ok(Err(RepoDraft::DraftExists { id })) => {
                rejected("pending.from_repo.draft_exists", &id)
            }
            Ok(Err(RepoDraft::Cataloged { id })) => rejected("pending.from_repo.cataloged", &id),
            Ok(Err(_)) => rejected("pending.from_repo.invalid", ""),
            Err(error) => EntryWrite::failed(
                NoticeTone::Error,
                t_args(
                    locale,
                    "pending.from_repo.failed",
                    &[("error", &error.to_string())],
                ),
            ),
        }
    }

    /// 变更一个条目的状态，返回是否已开始；同一条目上一次变更没结束时不再开始。
    /// `on_done` 返回真表示结果已就地显示，不再弹轻提示。
    pub fn change_custom_entry(
        &mut self,
        id: &str,
        change: EntryChange,
        on_done: impl FnOnce(&mut Self, &EntryWrite, &mut Context<Self>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(core) = YeziGlobal::try_global(cx).map(|global| Arc::clone(&global.core)) else {
            return false;
        };
        if !self.library.changing_custom_ids.insert(id.to_string()) {
            return false;
        }
        cx.notify();
        let (id, target) = (id.to_string(), id.to_string());
        let applied = change.clone();
        let baseline = self.entry_refresh_sequences();
        spawn_core(
            cx,
            async move {
                let entry = applied.apply(&core, &target)?;
                Ok(EntryReceipt::load(&core, baseline, target, entry).await)
            },
            move |this, result, cx| {
                let write = this.finish_entry_change(&id, &change, result, cx);
                this.report_entry_write(write, on_done, cx);
            },
        )
        .detach();
        true
    }

    fn finish_entry_change(
        &mut self,
        id: &str,
        change: &EntryChange,
        result: yezi_core::AppResult<EntryReceipt>,
        cx: &mut Context<Self>,
    ) -> EntryWrite {
        self.library.changing_custom_ids.remove(id);
        let locale = Locale::current(cx);
        let (tone, done, failed) = change.messages();
        match result {
            Ok(receipt) => {
                self.commit_receipt(receipt, tone, t_args(locale, done, &[("id", id)]), cx)
            }
            Err(error) if error.to_string() == ENTRY_CHANGED => {
                self.reload_custom_apps(cx);
                EntryWrite::failed(NoticeTone::Error, t(locale, ENTRY_CHANGED).to_owned())
            }
            Err(error) => EntryWrite::failed(
                NoticeTone::Error,
                t_args(locale, failed, &[("id", id), ("error", &error.to_string())]),
            ),
        }
    }

    /// 隐藏规则跨越多个读取。若与收录写入或其他刷新重叠，只接受重新读取的结果。
    pub(crate) fn apply_hidden_snapshot(
        &mut self,
        baseline: (u64, u64),
        custom: Vec<CustomAppEntry>,
        catalog: Vec<AppSummary>,
        cx: &mut Context<Self>,
    ) {
        if self.entry_refresh_sequences() != baseline {
            self.reload_custom_apps(cx);
            self.reload_catalog_apps(cx);
            cx.emit(AppEvent::CatalogSynced);
            return;
        }
        self.custom_reload_seq = self.custom_reload_seq.wrapping_add(1);
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        self.catalog.sync_local_library_from_entries(&custom);
        self.library.set_custom_app_entries(custom);
        self.catalog.set_full_catalog_apps(catalog);
        self.hydrate_missing_installed_platforms(cx);
        cx.emit(AppEvent::CatalogSynced);
    }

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
        let baseline = self.entry_refresh_sequences();
        spawn_core(
            cx,
            async move {
                core.updates().set_app_hidden(&id_owned, is_hidden)?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id_owned, custom, catalog))
            },
            move |this, res, cx| {
                match res {
                    Ok((id, custom, catalog)) => {
                        this.refresh_update_rules(cx);
                        this.refresh_updates_after_rule(cx);
                        this.apply_hidden_snapshot(baseline, custom, catalog, cx);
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

    /// Update bookmarks from the durable toggle result without blocking the UI.
    pub fn toggle_favorite(&mut self, app_id: &str, silent: bool, cx: &mut Context<Self>) {
        let app_id = canonical_lookup_id(app_id);
        if app_id.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let social = global.core.social();
        let write_id = app_id.clone();
        let lane = format!("favorite:{app_id}");
        let pending = global.writes.enqueue(
            &global.tokio,
            Arc::clone(&global.core),
            lane.clone(),
            move || {
                let result = social.toggle_favorite(&write_id);
                let confirmed = match &result {
                    Ok(added) => Some(*added),
                    Err(_) => social
                        .get_favorites()
                        .ok()
                        .map(|ids| ids.contains(&write_id)),
                };
                Ok((result, confirmed))
            },
        );
        let revision = self.next_social_revision(&lane);
        cx.spawn(async move |this, cx| {
            let Ok(Ok((result, confirmed))) = pending.await else {
                return;
            };
            let _ = this.update(cx, |store, cx| {
                if store.social_write_serials.get(&lane) != Some(&revision) {
                    return;
                }
                if let Some(added) = confirmed {
                    if added {
                        store.library.favorite_ids.insert(app_id);
                    } else {
                        store.library.favorite_ids.remove(&app_id);
                    }
                }
                if let Err(error) = result {
                    if !silent {
                        store.push_toast_internal(
                            t_args(
                                Locale::current(cx),
                                "toast.favorite_failed",
                                &[("error", &error.to_string())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn next_social_revision(&mut self, key: &str) -> u64 {
        let counter = self.social_write_serials.entry(key.to_owned()).or_default();
        *counter = counter.wrapping_add(1);
        *counter
    }

    pub fn toggle_watch(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let app_id = canonical_lookup_id(app_id);
        if app_id.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let social = global.core.social();
        let write_id = app_id.clone();
        let lane = format!("watch:{app_id}");
        let pending = global.writes.enqueue(
            &global.tokio,
            Arc::clone(&global.core),
            lane.clone(),
            move || {
                let watching = social
                    .get_watched_apps()?
                    .iter()
                    .any(|entry| canonical_lookup_id(&entry.app_id) == write_id);
                if watching {
                    social.unwatch_app(&write_id)?;
                } else {
                    social.watch_app(&write_id)?;
                }
                Ok(!watching)
            },
        );
        self.watch_check.note_change(&app_id);
        let revision = self.next_social_revision(&lane);
        cx.spawn(async move |this, cx| {
            let Ok(result) = pending.await else { return };
            let _ = this.update(cx, |store, cx| {
                if store.social_write_serials.get(&lane) != Some(&revision) {
                    return;
                }
                match result {
                    Ok(watching) => {
                        store.watch_check.note_change(&app_id);
                        if watching {
                            store.library.watched_ids.insert(app_id);
                            store.watch_check.checked = false;
                        } else {
                            store.library.watched_ids.remove(&app_id);
                            store
                                .library
                                .dismissed_watches
                                .retain(|n| canonical_lookup_id(&n.app_id) != app_id);
                            store
                                .library
                                .watch_notifications
                                .retain(|n| canonical_lookup_id(&n.app_id) != app_id);
                        }
                    }
                    Err(error) => store.push_toast_internal(
                        t_args(
                            Locale::current(cx),
                            "toast.watch_failed",
                            &[("error", &error.to_string())],
                        ),
                        NoticeTone::Error,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── 关注：提醒确认、恢复与页签同步 ──────────────────────────────────────

    pub fn dismiss_watch_notification(
        &mut self,
        app_id: &str,
        expected_version: &str,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let app_id = app_id.to_owned();
        let expected_version = expected_version.to_owned();
        let expected = expected_version.clone();
        let wanted_key = key.clone();
        let social = global.core.social();
        let core = Arc::clone(&global.core);
        self.watch_check.note_change(&key);
        spawn_core(
            cx,
            async move {
                core.blocking(move || {
                    let removed =
                        social.dismiss_watch_notification_if_version(&app_id, &expected)?;
                    let current = (!removed)
                        .then(|| social.get_watch_notifications().ok())
                        .flatten()
                        .and_then(|pending| {
                            pending
                                .into_iter()
                                .find(|n| canonical_lookup_id(&n.app_id) == wanted_key)
                        });
                    Ok((current, social.get_dismissed_watch_notifications().ok()))
                })
                .await
            },
            move |store, result, cx| {
                match result {
                    Ok((current, dismissed)) => {
                        if let Some(dismissed) = dismissed {
                            store.library.dismissed_watches = dismissed;
                        }
                        store.watch_check.note_change(&key);
                        store.library.watch_notifications.retain(|n| {
                            canonical_lookup_id(&n.app_id) != key || n.version != expected_version
                        });
                        if let Some(current) = current {
                            store.library.push_watch_notification(current);
                        }
                    }
                    Err(error) => {
                        store.push_toast_internal(error.to_string(), NoticeTone::Error, cx)
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub(crate) fn watch_snapshot_revision(&self) -> (u64, u64) {
        (self.watch_check.generation, self.watch_check.revision)
    }

    pub fn watch_alert_restored(&mut self, app_id: &str, current: Option<WatchUpdatedPayload>) {
        self.watch_check.note_change(app_id);
        let key = canonical_lookup_id(app_id);
        self.library
            .watch_notifications
            .retain(|n| canonical_lookup_id(&n.app_id) != key);
        if let Some(entry) = current {
            self.library.push_watch_notification(entry);
        }
    }

    pub(super) fn reload_session_notifications(&mut self, cx: &mut Context<Self>) {
        self.watch_check.invalidate();
        self.library.watch_notifications.clear();
        self.library.dismissed_watches.clear();
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let revision = self.watch_snapshot_revision();
        spawn_core(
            cx,
            async move {
                let social = core.social();
                core.blocking(move || {
                    Ok((
                        social.get_watch_notifications()?,
                        social.get_dismissed_watch_notifications()?,
                    ))
                })
                .await
            },
            move |store, result, cx| {
                if revision == store.watch_snapshot_revision() {
                    if let Ok((pending, dismissed)) = result {
                        store.library.watch_notifications = pending;
                        store.library.dismissed_watches = dismissed;
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn sync_watched_tab(&mut self, active: bool, cx: &mut Context<Self>) {
        if !self
            .watch_check
            .enter(active, !self.library.watched_ids.is_empty())
        {
            return;
        }
        self.run_watch_check(false, cx);
    }

    pub(super) fn warn_incomplete_check<T>(
        &mut self,
        report: &yezi_core::services::CheckReport<T>,
        cx: &mut Context<Self>,
    ) -> bool {
        if report.unconfirmed == 0 {
            return false;
        }
        let key = if report.rate_limited {
            "toast.check_limited"
        } else {
            "toast.check_partial"
        };
        self.push_toast_internal(
            t_args(
                Locale::current(cx),
                key,
                &[("count", &report.unconfirmed.to_string())],
            ),
            NoticeTone::Warning,
            cx,
        );
        true
    }

    pub fn checking_watched(&self) -> bool {
        self.watch_check.in_flight
    }

    pub fn check_watched_manually(&mut self, cx: &mut Context<Self>) {
        if !self.library.watched_ids.is_empty() && self.watch_check.begin() {
            self.run_watch_check(true, cx);
        }
    }

    fn run_watch_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.watch_check.finish(false);
            return;
        };

        let generation = self.watch_check.generation;
        cx.notify();
        spawn_core(
            cx,
            async move {
                let pending = core.social().check_watched_updates(manual).await?;
                let dismissed = core.social().get_dismissed_watch_notifications().ok();
                Ok::<_, yezi_core::AppError>((pending, dismissed))
            },
            move |this, res, cx| {
                if this.watch_check.generation != generation {
                    return;
                }
                let success = res.is_ok();
                match res {
                    Ok((pending, dismissed)) => {
                        if manual {
                            this.warn_incomplete_check(&pending, cx);
                        }
                        this.watch_check
                            .apply_snapshot(&mut this.library, pending.items, dismissed)
                    }
                    Err(err) if manual => this.push_toast_internal(
                        t_args(
                            Locale::current(cx),
                            "toast.check_failed",
                            &[("error", &err.to_string())],
                        ),
                        NoticeTone::Error,
                        cx,
                    ),
                    Err(_) => {}
                }
                this.watch_check.finish(success);
                cx.notify();
            },
        )
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn inventory_receipts_invalidate_history_even_if_superseded(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, cx| {
                let revision = s.library.history_revision;
                let old = s.library.begin_inventory();
                let new = s.library.begin_inventory();
                assert!(s.accept_inventory(new, cx));
                assert_ne!(s.library.history_revision, revision);
                let revision = s.library.history_revision;
                assert!(!s.accept_inventory(old, cx));
                assert_ne!(s.library.history_revision, revision);
            });
        });
    }

    #[gpui::test]
    fn late_hidden_snapshot_cannot_restore_deleted_row(cx: &mut gpui::TestAppContext) {
        use crate::stores::tests::make_custom_entry;
        cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, cx| {
                let old = make_custom_entry("acme/b", "draft", false, &["windows"]);
                let baseline = s.entry_refresh_sequences();
                let delete = EntryReceipt {
                    baseline,
                    id: old.id.clone(),
                    entry: None,
                    refresh: Ok((vec![], vec![])),
                };
                s.finish_entry_change(
                    "acme/b",
                    &EntryChange::Delete("version".into()),
                    Ok(delete),
                    cx,
                );
                s.apply_hidden_snapshot(baseline, vec![old], vec![], cx);
                assert!(s.library.custom_app_entries.as_ref().unwrap().is_empty());
            });
        });
    }

    #[gpui::test]
    fn late_collect_receipt_does_not_restore_another_deleted_row(cx: &mut gpui::TestAppContext) {
        use crate::stores::tests::{make_custom_entry, make_summary};
        cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, cx| {
                let a = make_custom_entry("acme/a", "collected", false, &["windows"]);
                let b = make_custom_entry("acme/b", "draft", false, &["windows"]);
                let baseline = s.entry_refresh_sequences();
                let collect = EntryReceipt {
                    baseline,
                    id: a.id.clone(),
                    entry: Some(a.clone()),
                    refresh: Ok((vec![a.clone(), b.clone()], vec![])),
                };
                let delete = EntryReceipt {
                    baseline,
                    id: b.id.clone(),
                    entry: None,
                    refresh: Ok((vec![a], vec![make_summary("acme/a", &["windows"])])),
                };
                s.finish_entry_change(
                    "acme/b",
                    &EntryChange::Delete("version".into()),
                    Ok(delete),
                    cx,
                );
                s.finish_entry_change("acme/a", &EntryChange::Collect, Ok(collect), cx);
                let entries = s.library.custom_app_entries.as_ref().unwrap();
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].id, "acme/a");
                assert_eq!(entries[0].status, "collected");
                assert!(s.catalog.catalog_id_set().contains("acme/a"));
            });
        });
    }

    #[gpui::test]
    fn entry_changes_require_a_write_receipt_and_survive_failed_refresh(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, cx| {
                let id = "acme/one";
                let entry = |status| {
                    crate::stores::tests::make_custom_entry(id, status, false, &["windows"])
                };
                let status = |s: &AppStore| {
                    let entries = s.library.custom_app_entries.as_ref().unwrap();
                    entries.first().map(|entry| entry.status.clone())
                };
                s.library.set_custom_app_entries(vec![entry("collected")]);
                let previous = (s.custom_reload_seq, s.catalog_load_seq);
                let mark = EntryChange::MarkSubmitted("https://example.com/1".into());
                s.library.changing_custom_ids.insert(id.into());
                let write = s.finish_entry_change(id, &mark, Err("write denied".into()), cx);
                assert!(!write.done && write.tone == NoticeTone::Error);
                assert!(write.message.contains("write denied"));
                assert!(s.library.changing_custom_ids.is_empty());
                assert_eq!(previous, (s.custom_reload_seq, s.catalog_load_seq));
                assert_eq!(status(s).as_deref(), Some("collected"));

                let receipt = |entry| EntryReceipt {
                    baseline: previous,
                    id: id.into(),
                    entry,
                    refresh: Err("refresh denied".into()),
                };
                let submitted = receipt(Some(entry("submitted")));
                let write = s.finish_entry_change(id, &mark, Ok(submitted), cx);
                assert!(write.done && write.tone == NoticeTone::Warning);
                assert!(write.message.contains("refresh denied"));
                assert_eq!(status(s).as_deref(), Some("submitted"));
                assert_ne!(s.custom_reload_seq, previous.0);
                assert_ne!(s.catalog_load_seq, previous.1);

                // 已删除的行不会因为列表没能刷新而留在页面上。
                let write = s.finish_entry_change(
                    id,
                    &EntryChange::Delete("version".into()),
                    Ok(receipt(None)),
                    cx,
                );
                assert!(write.done && write.entry.is_none());
                assert_eq!(status(s), None);
            });
        });
    }

    #[gpui::test]
    fn repo_drafts_report_rejections_and_keep_the_created_entry(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            let store = cx.new(|cx| AppStore::new(cx));
            store.update(cx, |s, cx| {
                let id = "acme/one".to_string();
                for (rejected, expected) in [
                    (RepoDraft::InvalidRepo, "pending.from_repo.invalid"),
                    (
                        RepoDraft::DraftExists { id: id.clone() },
                        "pending.from_repo.draft_exists",
                    ),
                    (
                        RepoDraft::Cataloged { id: id.clone() },
                        "pending.from_repo.cataloged",
                    ),
                ] {
                    let write = s.finish_draft_from_repo(Ok(Err(rejected)), cx);
                    assert!(!write.done && write.tone == NoticeTone::Warning);
                    assert_eq!(
                        write.message,
                        t_args(Locale::EnUs, expected, &[("id", &id)])
                    );
                }
                let write = s.finish_draft_from_repo(Err("rate limited".into()), cx);
                assert!(write.tone == NoticeTone::Error && write.message.contains("rate limited"));
                assert!(s.library.custom_app_entries.is_none());

                let entry = crate::stores::tests::make_custom_entry(&id, "draft", false, &[]);
                let created = EntryReceipt {
                    baseline: s.entry_refresh_sequences(),
                    id: id.clone(),
                    entry: Some(entry),
                    refresh: Err("refresh denied".into()),
                };
                let write = s.finish_draft_from_repo(Ok(Ok(created)), cx);
                assert!(write.done && write.tone == NoticeTone::Warning);
                assert_eq!(s.library.custom_app_entries.as_ref().unwrap()[0].id, id);
            });
        });
    }

    #[test]
    fn watch_snapshot_preserves_dismissal_and_live_update_while_loading_other_apps() {
        let mut check = WatchCheck::default();
        let mut library = LibraryStore::new();
        let release = |id: &str, version: &str| WatchUpdatedPayload {
            app_id: id.into(),
            version: version.into(),
        };
        assert!(check.enter(true, true));
        check.note_change("org/read");
        library.dismissed_watches.push(WatchDismissedEntry {
            app_id: "org/read".into(),
            version: "v1".into(),
            dismissed_at: 10,
        });
        check.note_change("org/live");
        library.push_watch_notification(release("org/live", "v2"));
        check.note_change("org/removed");
        check.apply_snapshot(
            &mut library,
            vec![
                release("org/read", "v1"),
                release("org/live", "v1"),
                release("org/removed", "v1"),
                release("org/other", "v1"),
            ],
            Some(vec![]),
        );
        assert_eq!(
            library.watch_notifications,
            vec![release("org/live", "v2"), release("org/other", "v1")]
        );
        assert_eq!(library.dismissed_watches[0].app_id, "org/read");
        library.watched_ids.insert("org/read".into());
        assert!(!library.accepts_watch_update(&release("org/read", "v1")));
        assert!(library.accepts_watch_update(&release("org/read", "v2")));
        assert!(!library.accepts_watch_update(&release("org/removed", "v1")));
        check.finish(true);
        assert!(check.changed_ids.is_empty());
    }

    #[test]
    fn watched_tab_checks_once_when_apps_arrive() {
        let mut check = WatchCheck::default();
        assert!(!check.enter(false, true));
        assert!(!check.enter(true, false));
        assert!(check.enter(true, true));
        check.finish(true);
        assert!(!check.enter(false, true));
        assert!(!check.enter(true, true));
    }

    #[test]
    fn manual_watch_check_can_repeat_after_local_entry_or_failure_but_never_overlap() {
        let mut check = WatchCheck::default();
        assert!(check.enter(true, true));
        assert!(!check.begin());
        check.finish(true);
        assert!(check.begin());
        assert!(!check.begin());
        check.finish(false);
        assert!(check.begin());
    }

    #[test]
    fn watched_tab_retries_failure_only_on_reentry() {
        let mut check = WatchCheck::default();
        assert!(check.enter(true, true));
        check.finish(false);
        assert!(!check.enter(true, true));
        assert!(!check.enter(false, true));
        assert!(check.enter(true, true));
    }

    #[test]
    fn watched_tab_new_watch_during_check_allows_next_entry_without_overlap() {
        let mut check = WatchCheck::default();
        assert!(check.enter(true, true));
        check.checked = false;
        assert!(!check.enter(false, true));
        assert!(!check.enter(true, true));
        check.finish(true);
        assert!(!check.enter(true, true));
        assert!(!check.enter(false, true));
        assert!(check.enter(true, true));
    }
}

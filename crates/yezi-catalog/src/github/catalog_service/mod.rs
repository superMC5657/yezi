#[cfg(test)]
mod persistence_tests;
mod search;
mod sources;
mod sync;
#[cfg(test)]
mod tests;

use crate::github::models::{AppRepoCoordinates, CatalogItem};
use crate::github::CatalogService;
use crate::models::AppSummary;
use crate::recommend::CatalogIdf;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

pub use search::category_matches;
pub use sources::{
    has_allowed_license, prepare_manifest, prepare_mirrored_manifest, CatalogSnapshot,
};
pub use sync::is_default_catalog_source;
pub use sync::{ensure_collected_for_pr, CatalogVia, RemoteCatalogFetch};

/// 目录来源标记：远端精选收录库行。
pub const CATALOG_SOURCE_REMOTE: &str = "remote";
/// 目录来源标记：本地收录（`custom_apps` collected 系/`submitted`）补位行。
pub const CATALOG_SOURCE_LOCAL: &str = "local";

/// 单侧目录（远端精选或本地收录）：条目按装载顺序保存，`index` 为 `id → 首次出现下标`，
/// `by_repo` 为小写仓库名 → 下标（升序）；仅在整体替换时重建，详情回写不改 `id`/`repo`。
#[derive(Default)]
pub(crate) struct CatalogBucket {
    items: Vec<CatalogItem>,
    index: HashMap<String, usize>,
    by_repo: HashMap<String, Vec<usize>>,
}

impl CatalogBucket {
    fn new(items: Vec<CatalogItem>) -> Self {
        let mut index = HashMap::with_capacity(items.len());
        let mut by_repo: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            index.entry(item.id.to_lowercase()).or_insert(i);
            by_repo.entry(item.repo.to_lowercase()).or_default().push(i);
        }
        Self {
            items,
            index,
            by_repo,
        }
    }

    fn lookup_index(&self, key: &str) -> Option<usize> {
        if let Some(&i) = self.index.get(key) {
            return Some(i);
        }
        if key.chars().any(char::is_uppercase) {
            return self.index.get(&key.to_lowercase()).copied();
        }
        None
    }

    pub(crate) fn get(&self, key: &str) -> Option<&CatalogItem> {
        self.lookup_index(key).map(|i| &self.items[i])
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut CatalogItem> {
        let i = self.lookup_index(key)?;
        self.items.get_mut(i)
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.lookup_index(key).is_some()
    }

    /// 下标 `i` 是否为该 `id` 在本侧的首次出现（同侧重复 id 只认第一条）。
    fn is_first(&self, i: usize) -> bool {
        self.lookup_index(self.items[i].id.as_str()) == Some(i)
    }
}

/// 目录文本派生量：只依赖名称/仓库/别名/简介，目录整体替换时失效，详情回写不失效。
pub(crate) struct CatalogDerived {
    pub(crate) idf: Arc<CatalogIdf>,
    /// 小写 id → aliases（仅非空），供种子相似度使用。
    pub(crate) aliases: Arc<HashMap<String, Vec<String>>>,
}

/// 远端精选目录 + 本地收录 overlay 的合并存储（远端优先：本地仅补位远端缺席的 id）。
#[derive(Default)]
pub struct CatalogStore {
    remote: CatalogBucket,
    untrusted_ids: HashSet<String>,
    collected: CatalogBucket,
    derived: OnceLock<Arc<CatalogDerived>>,
    generation: u64,
    revision: u64,
}

/// 在写入事务内预读的完整索引。只有提交成功后才可发布。
pub struct CatalogProjection(CatalogStore);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CatalogVersion {
    generation: u64,
    pub(crate) revision: u64,
}

impl CatalogStore {
    /// 合并目录按序遍历：远端全部行在前，本地收录仅取远端缺席且同侧首次出现的行。
    pub(crate) fn merged(&self) -> impl Iterator<Item = (&CatalogItem, MergedOrigin)> + '_ {
        let remote = self.remote.items.iter().map(move |item| {
            (
                item,
                MergedOrigin::Remote {
                    verified: item.is_verified,
                    collected: self.collected.contains(&item.id),
                },
            )
        });
        let local = self
            .collected
            .items
            .iter()
            .enumerate()
            .filter(move |(i, item)| !self.remote.contains(&item.id) && self.collected.is_first(*i))
            .map(|(_, item)| (item, MergedOrigin::Local));
        remote.chain(local)
    }

    /// 按 canonical id 查合并目录（远端优先）。
    pub(crate) fn get(&self, key: &str) -> Option<&CatalogItem> {
        self.remote.get(key).or_else(|| self.collected.get(key))
    }

    /// 按 canonical id 查合并目录及其来源（远端优先）。
    pub(crate) fn get_with_origin(&self, key: &str) -> Option<(&CatalogItem, MergedOrigin)> {
        if let Some(item) = self.remote.get(key) {
            return Some((
                item,
                MergedOrigin::Remote {
                    verified: item.is_verified,
                    collected: self.collected.contains(&item.id),
                },
            ));
        }
        self.collected
            .get(key)
            .map(|item| (item, MergedOrigin::Local))
    }

    /// 合并目录中仓库名（小写）相同的条目里星数最高者；并列取合并顺序中最后一条。
    pub(crate) fn top_by_repo_name(&self, repo_lower: &str) -> Option<&CatalogItem> {
        let remote = self
            .remote
            .by_repo
            .get(repo_lower)
            .into_iter()
            .flatten()
            .map(|&i| &self.remote.items[i]);
        let local = self
            .collected
            .by_repo
            .get(repo_lower)
            .into_iter()
            .flatten()
            .filter(|&&i| {
                self.collected.is_first(i) && !self.remote.contains(&self.collected.items[i].id)
            })
            .map(|&i| &self.collected.items[i]);
        remote.chain(local).max_by_key(|c| c.stars)
    }

    /// 文本派生量（懒构建并缓存到下一次目录整体替换）。
    pub(crate) fn derived(&self) -> Arc<CatalogDerived> {
        self.derived
            .get_or_init(|| {
                let mut aliases: HashMap<String, Vec<String>> = HashMap::new();
                let idf = CatalogIdf::from_catalog_iter(self.merged().map(|(item, _)| {
                    if !item.aliases.is_empty() {
                        aliases.insert(item.id.to_lowercase(), item.aliases.clone());
                    }
                    item
                }));
                Arc::new(CatalogDerived {
                    idf: Arc::new(idf),
                    aliases: Arc::new(aliases),
                })
            })
            .clone()
    }

    fn set_remote(&mut self, items: Vec<CatalogItem>) {
        self.bump_generation();
        self.untrusted_ids.clear();
        self.remote = CatalogBucket::new(items);
        self.derived = OnceLock::new();
    }

    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn set_collected(&mut self, items: Vec<CatalogItem>) {
        self.bump_generation();
        self.collected = CatalogBucket::new(items);
        self.derived = OnceLock::new();
    }
}

/// 读锁内的合并目录画像视图：O(1) 点查 + 缓存的 IDF 与别名。
struct StoreAffinityView<'a> {
    store: &'a CatalogStore,
    derived: Arc<CatalogDerived>,
}

impl crate::recommend::AffinityCatalog for StoreAffinityView<'_> {
    fn item(&self, id_lower: &str) -> Option<&CatalogItem> {
        self.store.get(id_lower)
    }

    fn top_by_repo_name(&self, repo_lower: &str) -> Option<&CatalogItem> {
        self.store.top_by_repo_name(repo_lower)
    }

    fn idf(&self) -> Arc<CatalogIdf> {
        self.derived.idf.clone()
    }

    fn aliases(&self) -> Arc<HashMap<String, Vec<String>>> {
        self.derived.aliases.clone()
    }
}

/// 合并目录行的来源（盖章输入）。
#[derive(Debug, Clone, Copy)]
pub(crate) enum MergedOrigin {
    /// 远端行；`collected` 为本地收录是否也有同 id 行。
    Remote { verified: bool, collected: bool },
    /// 本地收录补位行。
    Local,
}

impl Default for CatalogService {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogService {
    /// 构建纯内存默认实例（种子夹具/单元测试用；运行时主路径请用 `new_empty` + `sync_from_db`）。
    pub fn new() -> Self {
        let items =
            serde_json::from_str(crate::db::catalog::embedded_catalog_json()).unwrap_or_default();
        Self::with_items(items)
    }

    /// 构建空目录实例（生产启动路径：先完成 DB 播种与迁移，再经 `sync_from_db` 从 SQLite 装载）。
    pub fn new_empty() -> Self {
        Self::with_items(Vec::new())
    }

    /// 以给定远端目录构建实例（本地收录为空）。
    pub fn with_items(items: Vec<CatalogItem>) -> Self {
        let mut store = CatalogStore::default();
        store.set_remote(items);
        Self {
            store: RwLock::new(store),
            context: std::sync::Arc::default(),
        }
    }

    /// 目录读锁（中毒时沿用内部数据：写入只有整体替换与单条字段合并，不留半写状态）。
    pub(crate) fn read_store(&self) -> std::sync::RwLockReadGuard<'_, CatalogStore> {
        self.store.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write_store(&self) -> std::sync::RwLockWriteGuard<'_, CatalogStore> {
        self.store.write().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get_catalog_count(&self) -> usize {
        self.read_store().remote.items.len()
    }

    #[cfg(test)]
    pub fn get_remote_catalog_items(&self) -> Vec<CatalogItem> {
        self.read_store().remote.items.clone()
    }

    /// 合并目录（远端在前，本地收录按 id 补位去重）的整份拷贝；只供需要独立持有全库的
    /// 慢路径使用；涉及本机扫描或安装的操作必须走 get_trusted_catalog_items。
    pub fn get_catalog_items(&self) -> Vec<CatalogItem> {
        self.read_store()
            .merged()
            .map(|(item, _)| item.clone())
            .collect()
    }

    /// 供扫描、安装及卸载使用；第三方条目的名称、别名等也不能参与匹配。
    pub fn get_trusted_catalog_items(&self) -> Vec<CatalogItem> {
        let store = self.read_store();
        store
            .merged()
            .filter(|(item, origin)| {
                matches!(origin, MergedOrigin::Local) || !store.untrusted_ids.contains(&item.id)
            })
            .map(|(item, _)| item.clone())
            .collect()
    }

    pub fn get_trusted_catalog_item(&self, id: &str) -> Option<CatalogItem> {
        let key = crate::forge::canonical_app_id(id)?;
        let store = self.read_store();
        if store.untrusted_ids.contains(&key) {
            return store.collected.get(&key).cloned();
        }
        store.get(&key).cloned()
    }

    /// 本地库 overlay 同步（启动与 `custom_apps` 每次变更后调用）：
    /// 输入须已过滤为未归档的 collected 系/`submitted`，库内保存原始 payload。
    pub fn set_collected_items(&self, items: Vec<CatalogItem>) {
        self.write_store().set_collected(items);
    }

    pub fn read_projection(&self, db: &crate::db::Database) -> rusqlite::Result<CatalogProjection> {
        Self::read_projection_from_db(db)
    }

    fn read_projection_from_db(db: &crate::db::Database) -> rusqlite::Result<CatalogProjection> {
        db.in_read_scope(|| {
            Ok(CatalogProjection(CatalogStore {
                revision: db.catalog_projection_revision()?,
                remote: CatalogBucket::new(db.list_catalog_apps()?),
                collected: CatalogBucket::new(db.list_local_library_items()?),
                untrusted_ids: db.untrusted_catalog_ids(sources::official_url())?,
                derived: OnceLock::new(),
                generation: 0,
            }))
        })
    }

    pub fn publish_projection(&self, mut projection: CatalogProjection) {
        let mut store = self.write_store();
        // A writer may be descheduled between COMMIT and publication.
        if projection.0.revision < store.revision {
            return;
        }
        projection.0.generation = store.generation.wrapping_add(1);
        *store = projection.0;
    }

    pub(crate) fn projection_version(&self) -> CatalogVersion {
        let store = self.read_store();
        CatalogVersion {
            generation: store.generation,
            revision: store.revision,
        }
    }

    /// 从 SQLite 同步远端目录与本地库到内存热读索引。读取失败保留上次有效视图并返回错误。
    pub fn sync_from_db(&self, db: &crate::db::Database) -> rusqlite::Result<()> {
        self.publish_projection(self.read_projection(db)?);
        Ok(())
    }

    /// 本地库的变化可能让同 ID 额外源条目显示或隐藏，须同时重读远端。
    pub fn sync_collected_from_db(&self, db: &crate::db::Database) -> rusqlite::Result<()> {
        self.sync_from_db(db)
    }

    #[cfg(test)]
    pub fn get_remote_catalog_item(&self, id: &str) -> Option<CatalogItem> {
        let key = crate::forge::canonical_app_id(id)?;
        self.read_store().remote.get(&key).cloned()
    }

    #[cfg(test)]
    pub fn get_collected_item(&self, id: &str) -> Option<CatalogItem> {
        let key = crate::forge::canonical_app_id(id)?;
        self.read_store().collected.get(&key).cloned()
    }

    /// 目录项检索唯一口：远端精确命中优先，其次本地收录补位。
    pub fn get_catalog_item(&self, id: &str) -> Option<CatalogItem> {
        let key = crate::forge::canonical_app_id(id)?;
        self.read_store().get(&key).cloned()
    }

    /// 借用命中条目执行 `f`（读锁内，零克隆）；未知标识或未收录返回 `None`。
    pub fn with_catalog_item<R>(&self, id: &str, f: impl FnOnce(&CatalogItem) -> R) -> Option<R> {
        let key = crate::forge::canonical_app_id(id)?;
        self.read_store().get(&key).map(f)
    }

    pub(crate) fn is_local_only(&self, id: &str) -> bool {
        let store = self.read_store();
        !store.remote.contains(id) && store.collected.contains(id)
    }

    /// 仅修改本地条目的动态字段，避免打断其他仓库并发中的更新检查。
    pub(crate) fn apply_local_release(&self, id: &str, tag: String, date: Option<String>) -> bool {
        let mut store = self.write_store();
        if store.remote.contains(id) {
            return false;
        }
        let Some(item) = store.collected.get_mut(id) else {
            return false;
        };
        if item.default_version == tag && item.released_at == date {
            return false;
        }
        item.default_version = tag;
        item.released_at = date;
        true
    }

    /// 把本地库每日刷新后的发布信息写入内存条目，返回可见字段是否有变化。目录版本保持不变。
    pub(crate) fn apply_local_releases(&self, refreshed: Vec<CatalogItem>) -> bool {
        let mut store = self.write_store();
        let mut changed = false;
        for new in refreshed {
            if store.remote.contains(&new.id) {
                continue;
            }
            let Some(item) = store.collected.get_mut(&new.id) else {
                continue;
            };
            if item.release_repo != new.release_repo {
                continue;
            }
            changed |= item.stars != new.stars
                || item.forks != new.forks
                || item.default_version != new.default_version
                || item.released_at != new.released_at;
            item.stars = new.stars;
            item.forks = new.forks;
            item.default_version = new.default_version;
            item.released_at = new.released_at;
        }
        changed
    }

    /// 收录成员判定唯一口（写时标记/启动回填/图标分流共用）：远端或本地收录均视为已收录。
    pub fn is_cataloged(&self, id: &str) -> bool {
        let Some(key) = crate::forge::canonical_app_id(id) else {
            return false;
        };
        let store = self.read_store();
        store.remote.contains(&key) || store.collected.contains(&key)
    }

    /// 根据已知远端验证状态与本地收录命中状态为 `AppCore` 盖章。
    fn apply_stamp_flags(
        core: &mut crate::models::AppCore,
        remote_verified: Option<bool>,
        is_collected: bool,
    ) {
        core.is_verified = remote_verified.unwrap_or(false);
        if let Some(verified) = remote_verified {
            if verified || !is_collected {
                core.is_cataloged = Some(true);
                core.source = Some(CATALOG_SOURCE_REMOTE.to_string());
                core.status = None;
                return;
            }
        }
        if is_collected {
            core.is_cataloged = Some(true);
            core.source = Some(CATALOG_SOURCE_LOCAL.to_string());
            core.status = Some(crate::db::custom_apps::CUSTOM_APP_STATUS_COLLECTED.to_string());
        } else {
            core.is_cataloged = Some(false);
            core.source = None;
            core.status = None;
        }
    }

    /// 合并目录行按来源盖章（与 `resolve_catalog_stamp` 同口径，免二次查表）。
    fn stamp_merged(core: &mut crate::models::AppCore, origin: MergedOrigin) {
        match origin {
            MergedOrigin::Remote {
                verified,
                collected,
            } => Self::apply_stamp_flags(core, Some(verified), collected),
            MergedOrigin::Local => Self::apply_stamp_flags(core, None, true),
        }
    }

    /// 合并目录行按来源投影为已盖章的 `AppSummary`。
    pub(super) fn project_merged_summary(item: &CatalogItem, origin: MergedOrigin) -> AppSummary {
        let mut summary = item.to_summary();
        Self::stamp_merged(&mut summary.core, origin);
        summary
    }

    /// 远端目录中归属 `owner`（大小写不敏感）的条目数。
    pub(crate) fn count_remote_by_owner(&self, owner: &str) -> usize {
        self.read_store()
            .remote
            .items
            .iter()
            .filter(|i| i.owner.eq_ignore_ascii_case(owner))
            .count()
    }

    /// 解析并设置应用摘要的收录来源与验证标记。
    fn resolve_catalog_stamp(&self, core: &mut crate::models::AppCore) {
        let Some(key) = crate::forge::canonical_app_id(&core.id) else {
            Self::apply_stamp_flags(core, None, false);
            return;
        };
        let (remote_verified, is_collected) = {
            let store = self.read_store();
            (
                store.remote.get(&key).map(|i| i.is_verified),
                store.collected.contains(&key),
            )
        };
        Self::apply_stamp_flags(core, remote_verified, is_collected);
    }

    /// 收录态盖章（`AppSummary` 投影唯一口）。
    pub fn stamp_summary(&self, summary: &mut AppSummary) {
        self.resolve_catalog_stamp(&mut summary.core);
    }

    /// 收录态盖章（`AppDetail` 投影唯一口，口径与 `stamp_summary` 一致）。
    pub fn stamp_detail(&self, detail: &mut crate::models::AppDetail) {
        self.resolve_catalog_stamp(&mut detail.core);
    }

    /// 目录项转已盖章摘要（列表/详情/搜索统一投影）。
    pub fn item_to_stamped_summary(&self, item: &CatalogItem) -> AppSummary {
        let mut summary = item.to_summary();
        self.stamp_summary(&mut summary);
        summary
    }

    /// 合并目录全量已盖章摘要（单趟 O(N+M) 投影，零 CatalogItem 克隆与零重复归一化）。
    pub fn merged_summaries(&self) -> Vec<AppSummary> {
        self.merged_summaries_filtered(|_| true)
    }

    /// 合并目录中满足 `pred` 的已盖章摘要（合并顺序）：读锁内先过滤，只为命中行构造 `AppSummary`。
    pub fn merged_summaries_filtered<F>(&self, mut pred: F) -> Vec<AppSummary>
    where
        F: FnMut(&CatalogItem) -> bool,
    {
        let store = self.read_store();
        store
            .merged()
            .filter(|(item, _)| pred(item))
            .map(|(item, origin)| Self::project_merged_summary(item, origin))
            .collect()
    }

    /// 基于当前合并目录构建本地亲和度画像：目录 IDF 与别名取缓存（目录整体替换后首次调用时重建），
    /// 条目经索引按需点查，不克隆目录。
    pub fn build_affinity_profile(
        &self,
        raw: &crate::db::RawAffinitySignals,
        now_secs: i64,
        sources: crate::recommend::AffinitySources,
    ) -> crate::recommend::UserAffinityProfile {
        let store = self.read_store();
        let view = StoreAffinityView {
            derived: store.derived(),
            store: &store,
        };
        crate::recommend::UserAffinityProfile::from_catalog(raw, &view, now_secs, sources)
    }

    pub fn update_items(&self, new_items: Vec<CatalogItem>) {
        self.write_store().set_remote(new_items);
    }

    /// 将本地缓存详情（`AppDetail`）的非占位字段合并回填至未收录卡片摘要（`AppCore`）（SSOT）。
    pub(crate) fn apply_detail_to_summary_core(
        core: &mut crate::models::AppCore,
        detail: &crate::models::AppDetail,
    ) {
        if !detail.core.platforms.is_empty() {
            core.platforms = detail.core.platforms.clone();
        }
        if !CatalogItem::is_concrete_version(&core.latest_version)
            && CatalogItem::is_concrete_version(&detail.core.latest_version)
        {
            core.latest_version = detail.core.latest_version.clone();
        }
        if crate::github::models::is_placeholder_description(&core.description)
            && !crate::github::models::is_placeholder_description(&detail.core.description)
        {
            core.description = detail.core.description.clone();
        }
        let cur_en_placeholder = core
            .description_en
            .as_deref()
            .is_none_or(crate::github::models::is_placeholder_description);
        if cur_en_placeholder {
            if let Some(ref en) = detail.core.description_en {
                if !crate::github::models::is_placeholder_description(en) {
                    core.description_en = Some(en.clone());
                }
            }
        }
        if !CatalogItem::is_concrete_license(&core.license)
            && CatalogItem::is_concrete_license(&detail.core.license)
        {
            core.license = detail.core.license.clone();
        }
        let cur_hp_empty = core
            .homepage
            .as_deref()
            .map(|s| s.trim().is_empty())
            .unwrap_or(true);
        if cur_hp_empty {
            if let Some(ref hp) = detail.core.homepage {
                if !hp.trim().is_empty() {
                    core.homepage = Some(hp.clone());
                }
            }
        }
        if core.icon.trim().is_empty() && CatalogItem::is_remote_http_icon(&detail.core.icon) {
            core.icon = detail.core.icon.trim().to_string();
        }
    }

    /// 从应用详情全量回写内存目录项（同时覆盖远端与本地收录同 id 行）：
    /// 同步 `stars`、`forks`、`default_version`、`platforms`、`license`、`homepage` 与缺省时的 `http(s)` 图标。
    /// 这些字段不参与画像分词，文本派生缓存保持有效。
    pub fn update_catalog_item_from_detail(&self, detail: &crate::models::AppDetail) {
        if detail.is_stale == Some(true) {
            return;
        }
        let Some(key) = crate::forge::canonical_app_id(&detail.core.id) else {
            return;
        };
        let mut guard = self.write_store();
        let store = &mut *guard;
        for bucket in [&mut store.remote, &mut store.collected] {
            if let Some(item) = bucket.get_mut(&key) {
                item.merge_from_detail(detail);
            }
        }
    }

    /// 平台懒回填同步内存目录项（与 `db.update_catalog_app_platforms` 保持一致：仅目录原为空时补齐）。
    pub fn update_catalog_item_platforms(&self, id: &str, platforms: &[String]) {
        if platforms.is_empty() {
            return;
        }
        let Some(key) = crate::forge::canonical_app_id(id) else {
            return;
        };
        let mut guard = self.write_store();
        let store = &mut *guard;
        for bucket in [&mut store.remote, &mut store.collected] {
            if let Some(item) = bucket.get_mut(&key) {
                if item.platforms.is_empty() {
                    item.platforms = platforms.to_vec();
                }
            }
        }
    }

    /// Prepare a revised directory only when a blank entry was actually backfilled.
    pub(crate) fn stage_platform_backfill_in_tx(
        db: &crate::db::Database,
        id: &str,
        platforms: &[String],
    ) -> rusqlite::Result<Option<CatalogProjection>> {
        db.require_transaction()?;
        if platforms.is_empty() {
            return Ok(None);
        }
        let Some(key) = crate::forge::canonical_app_id(id) else {
            return Ok(None);
        };
        let cat_updated = db.update_catalog_app_platforms(&key, platforms)?;
        let custom_updated = db.update_custom_app_platforms(&key, platforms)?;
        if !cat_updated && !custom_updated {
            return Ok(None);
        }
        db.bump_catalog_projection_revision_in_tx()?;
        Ok(Some(Self::read_projection_from_db(db)?))
    }

    /// Persist remote and custom platform changes atomically and only then publish.
    pub fn backfill_platforms(
        &self,
        db: &crate::db::Database,
        id: &str,
        platforms: &[String],
    ) -> rusqlite::Result<()> {
        if platforms.is_empty() {
            return Ok(());
        }
        if let Some(projection) = db
            .with_immediate_transaction(|| Self::stage_platform_backfill_in_tx(db, id, platforms))?
        {
            self.publish_projection(projection);
        }
        Ok(())
    }

    /// 轻量 deduce（`get_platforms_lite` 通道 SSOT）：收录库非空平台优先，否则 GitHub release 原始资产 → deduce + 排序。
    /// 空推导明确返回空向量，不做任何兜底；`platforms/valid-asset/sort` 真相源在 `detail_assets`。
    pub(crate) fn deduce_lite_platforms(
        &self,
        id: &str,
        assets: &[crate::github::models::GitHubAssetResponse],
    ) -> Vec<String> {
        let catalog_platforms = self.with_catalog_item(id, |i| i.platforms.clone());
        crate::github::detail_assets::lite_platforms_for_github_assets(
            assets,
            catalog_platforms.as_deref(),
        )
    }

    /// 仅受信目录与用户本地收录可以指定独立的发布仓。
    pub fn get_release_coordinates(&self, id: &str) -> Result<AppRepoCoordinates, String> {
        let mut coords = self.get_repo_coordinates(id)?;
        if let Some(item) = self.get_trusted_catalog_item(id) {
            let target = item.effective_release_repo()?;
            if let Some((owner, repo)) = target.split_once('/') {
                coords.owner = owner.to_owned();
                coords.repo = repo.to_owned();
            }
        }
        Ok(coords)
    }

    /// 解析仓库坐标：收录库内按 canonical id 精确命中；
    /// 目录之外的 GitHub 仓库（在线搜索结果）由统一解析器合成外部坐标（external_synth）。
    /// 未知标识直接拒绝，不透传。
    pub fn get_repo_coordinates(&self, id: &str) -> Result<AppRepoCoordinates, String> {
        let clean = crate::forge::canonical_app_id(id)
            .ok_or_else(|| format!("无法识别的应用标识: {}", id))?;
        let in_catalog = self
            .read_store()
            .get(&clean)
            .map(|item| AppRepoCoordinates {
                owner: item.owner.clone(),
                repo: item.repo.clone(),
                name: item.name.clone(),
                description: item.description.clone(),
                icon: item.icon.clone(),
                icon_bg: item.icon_bg.clone(),
            });
        if let Some(coords) = in_catalog {
            Ok(coords)
        } else if let Some(coord) = crate::forge::RepositoryUrlParser::parse(&clean) {
            // external_synth：在线搜索返回的目录外 GitHub 坐标（search 回退路径）
            if coord.forge == crate::forge::ForgeType::GitHub {
                Ok(AppRepoCoordinates {
                    owner: coord.owner,
                    name: coord.repo.clone(),
                    repo: coord.repo,
                    description: "GitHub 社区开源项目".to_string(),
                    icon: String::new(),
                    icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
                })
            } else {
                Err(format!("未识别的仓库坐标: {}", id))
            }
        } else {
            Err(format!("收录库中不存在该应用: {}", id))
        }
    }
}

/// 详情页「相似开源项目」计算入参（支持已收录与未收录外部仓库）。
pub struct SimilarAppSeed<'a> {
    pub clean_id: &'a str,
    pub name: Option<&'a str>,
    pub owner: Option<&'a str>,
    pub category: Option<&'a str>,
    pub description: Option<&'a str>,
    pub description_en: Option<&'a str>,
}

/// 单条相似开源项目匹配结果（未回填 DB 确认图标前的目录态投影）。
pub struct SimilarAppMatch {
    pub app: AppSummary,
    pub similarity: f64,
    pub reasons: Vec<crate::recommend::Reason>,
}

/// `CatalogService::find_similar_apps` 计算产物。
pub struct SimilarAppsPlan {
    pub target_id: String,
    pub target_alternatives: Vec<String>,
    pub items: Vec<SimilarAppMatch>,
}

//! 纯派生选择器：目录合并、ID 别名归一、平台过滤计数、已装平台兜底链与侧栏角标口径唯一真源。

use crate::stores::platform_filter::{
    is_platform_loading, match_platform_set, match_platform_set_with_loading, PlatformCounts,
    PlatformId,
};
use crate::theme::DEFAULT_ICON_BG;
use std::collections::{BTreeSet, HashMap, HashSet};
use yezi_core::db::CustomAppEntry;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppCore, AppSummary, InstalledApp, UpdateItem, UpdateRule};

/// 自维护本地收录状态判定（`collected` 与磁盘残留 `local_collected` 同义）。
pub fn is_collected_status(status: Option<&str>) -> bool {
    matches!(status, Some("collected" | "local_collected"))
}

/// 判定状态是否属于本地库成员（已收录或已提交）。
pub fn is_local_library_status(status: Option<&str>) -> bool {
    is_collected_status(status) || matches!(status, Some("submitted"))
}

/// 为行生成全部别名键（`canonical_lookup_id` 及 GitHub 兼容 `owner/repo` 键；非 GitHub Forge 不与 GitHub 碰撞）。
pub fn row_alias_keys(
    id: &str,
    owner: Option<&str>,
    repo: Option<&str>,
    forge: Option<&str>,
) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push_unique = |val: String| {
        if !val.is_empty() && !keys.contains(&val) {
            keys.push(val);
        }
    };

    let canon = canonical_lookup_id(id);
    let is_non_github_prefixed = canon.contains(':');
    let is_explicit_non_github = forge
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|f| !f.eq_ignore_ascii_case("github"));

    if !canon.is_empty() {
        push_unique(canon.clone());
    }
    if !is_non_github_prefixed && !is_explicit_non_github {
        if let (Some(o), Some(r)) = (owner.map(str::trim), repo.map(str::trim)) {
            if !o.is_empty() && !r.is_empty() {
                push_unique(canonical_lookup_id(&format!("{o}/{r}")));
            }
        }
    }
    keys
}

pub fn has_id_alias_match(
    id: &str,
    owner: Option<&str>,
    repo: Option<&str>,
    forge: Option<&str>,
    set: &HashSet<String>,
) -> bool {
    if set.is_empty() {
        return false;
    }
    row_alias_keys(id, owner, repo, forge)
        .into_iter()
        .any(|k| set.contains(&k))
}

fn format_utc_ymd(epoch_secs: i64) -> Option<String> {
    if epoch_secs <= 0 {
        return None;
    }
    let days = epoch_secs.div_euclid(86_400);
    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some(format!("{year:04}-{m:02}-{d:02}"))
}

/// 将未归档本地库 `CustomAppEntry` 投影为 `AppSummary`（`source="local"`，`is_cataloged=true`，`is_verified=false`）。
pub fn custom_entry_to_summary(entry: &CustomAppEntry) -> AppSummary {
    let status = if is_collected_status(Some(entry.status.as_str())) {
        "collected".to_string()
    } else if entry.status == "submitted" {
        "submitted".to_string()
    } else {
        entry.status.clone()
    };
    let added_at = entry
        .item
        .added_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| format_utc_ymd(entry.created_at));

    AppSummary {
        core: AppCore {
            id: entry.item.id.clone(),
            name: if entry.item.name.trim().is_empty() {
                entry.item.repo.clone()
            } else {
                entry.item.name.clone()
            },
            description_en: entry.item.description_en.clone(),
            owner: entry.item.owner.clone(),
            repo: entry.item.repo.clone(),
            icon: entry.item.icon.clone(),
            icon_bg: if entry.item.icon_bg.trim().is_empty() {
                DEFAULT_ICON_BG.to_string()
            } else {
                entry.item.icon_bg.clone()
            },
            description: entry.item.description.clone(),
            stars: entry.item.stars,
            forks: entry.item.forks,
            license: entry.item.license.clone(),
            latest_version: entry.item.default_version.clone(),
            category: entry.item.category.clone(),
            category_name: entry.item.category_name.clone(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: entry.item.homepage.clone(),
            platforms: entry.item.platforms.clone(),
            is_cataloged: Some(true),
            source: Some("local".to_string()),
            status: Some(status),
            added_at,
            alternatives: entry.item.alternatives.clone(),
        },
    }
}

fn app_matches_query(app: &AppSummary, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    let c = &app.core;
    c.name.to_ascii_lowercase().contains(query_lower)
        || c.id.to_ascii_lowercase().contains(query_lower)
        || c.owner.to_ascii_lowercase().contains(query_lower)
        || c.repo.to_ascii_lowercase().contains(query_lower)
        || c.description.to_lowercase().contains(query_lower)
        || c.description_en
            .as_deref()
            .is_some_and(|d| d.to_lowercase().contains(query_lower))
        || c.category.eq_ignore_ascii_case(query_lower)
        || c.category_name.to_lowercase() == query_lower
        || c.alternatives
            .iter()
            .any(|alt| alt.to_lowercase().contains(query_lower))
}

fn mark_local_source(app: &AppSummary, status_override: Option<&str>) -> AppSummary {
    let mut next = app.clone();
    next.core.source = Some("local".to_string());
    next.core.is_cataloged = Some(true);
    if let Some(st) = status_override {
        next.core.status = Some(st.to_string());
    } else if next.core.status.is_none() {
        next.core.status = Some("collected".to_string());
    }
    next
}

/// 合并远端目录与本地自维护库条目（远端优先去重，保留 `source="local"` / `status` / `added_at`；蓝标 `is_verified` 优先）。
/// 传入非空 `search_query` 时按词过滤本地补位行。
pub fn select_merged_catalog_apps(
    remote: &[AppSummary],
    local_library: &[AppSummary],
    show_custom: bool,
    search_query: Option<&str>,
) -> Vec<AppSummary> {
    if !show_custom || local_library.is_empty() {
        return remote.to_vec();
    }

    let q = search_query
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let is_searching = !q.is_empty();

    let mut seen_ids = HashSet::with_capacity(remote.len());
    for r in remote {
        let key = canonical_lookup_id(&r.core.id);
        if !key.is_empty() {
            seen_ids.insert(key);
        }
    }

    let mut local_alias_status: HashMap<String, String> = HashMap::new();
    let mut additions: Vec<AppSummary> = Vec::new();
    let mut added_keys = HashSet::new();

    for local in local_library {
        let status = local
            .core
            .status
            .clone()
            .unwrap_or_else(|| "collected".to_string());
        if !is_local_library_status(Some(status.as_str())) {
            continue;
        }
        let id_key = canonical_lookup_id(&local.core.id);
        if id_key.is_empty() {
            continue;
        }
        for alias in row_alias_keys(
            &local.core.id,
            Some(local.core.owner.as_str()),
            Some(local.core.repo.as_str()),
            local.core.forge.as_deref(),
        ) {
            local_alias_status
                .entry(alias)
                .or_insert_with(|| status.clone());
        }
        if seen_ids.contains(&id_key) || !added_keys.insert(id_key) {
            continue;
        }
        if is_searching && !app_matches_query(local, &q) {
            continue;
        }
        additions.push(mark_local_source(local, Some(status.as_str())));
    }

    let mut out = Vec::with_capacity(remote.len() + additions.len());
    for r in remote {
        if r.core.is_verified || r.core.source.as_deref() == Some("custom") {
            out.push(r.clone());
            continue;
        }
        let matched_status = row_alias_keys(
            &r.core.id,
            Some(r.core.owner.as_str()),
            Some(r.core.repo.as_str()),
            r.core.forge.as_deref(),
        )
        .into_iter()
        .find_map(|k| local_alias_status.get(&k).cloned());

        if let Some(status) = matched_status {
            out.push(mark_local_source(r, Some(status.as_str())));
        } else {
            out.push(r.clone());
        }
    }
    out.extend(additions);
    out
}

pub fn build_catalog_id_set(catalog_apps: &[AppSummary]) -> HashSet<String> {
    let mut set = HashSet::with_capacity(catalog_apps.len() * 2);
    for a in catalog_apps {
        for key in row_alias_keys(
            &a.core.id,
            Some(a.core.owner.as_str()),
            Some(a.core.repo.as_str()),
            a.core.forge.as_deref(),
        ) {
            set.insert(key);
        }
    }
    set
}

pub type LocalAliasStatus = HashMap<String, String>;

/// First matching local row wins, including when an earlier catalog row
/// supplies the alias and an explicit library entry repeats it.
pub fn build_local_alias_status<'a>(
    local_rows: impl IntoIterator<Item = &'a AppSummary>,
) -> LocalAliasStatus {
    crate::frame_trace::count("19.local_index_builds");
    let mut status_by_alias = HashMap::new();
    for item in local_rows {
        let status = item.core.status.as_deref().unwrap_or("collected");
        if !is_local_library_status(Some(status)) {
            continue;
        }
        for alias in row_alias_keys(
            &item.core.id,
            Some(item.core.owner.as_str()),
            Some(item.core.repo.as_str()),
            item.core.forge.as_deref(),
        ) {
            status_by_alias
                .entry(alias)
                .or_insert_with(|| status.to_string());
        }
    }
    status_by_alias
}

fn local_hit_status<'a>(row: &AppSummary, index: &'a LocalAliasStatus) -> Option<&'a str> {
    if index.is_empty() {
        return None;
    }
    row_alias_keys(
        &row.core.id,
        Some(row.core.owner.as_str()),
        Some(row.core.repo.as_str()),
        row.core.forge.as_deref(),
    )
    .into_iter()
    .find_map(|key| index.get(&key).map(String::as_str))
}

/// 为单行标注 `is_cataloged` 与未验证本地收录 `source="local"` 标记（蓝标 `is_verified` 优先）。
pub fn annotate_is_cataloged(
    row: &AppSummary,
    catalog_ids: &HashSet<String>,
    local_lookup: &LocalAliasStatus,
) -> AppSummary {
    if row.core.source.as_deref() == Some("custom") {
        return row.clone();
    }
    if row.core.is_verified {
        let mut next = row.clone();
        next.core.is_cataloged = Some(
            has_id_alias_match(
                &row.core.id,
                Some(row.core.owner.as_str()),
                Some(row.core.repo.as_str()),
                row.core.forge.as_deref(),
                catalog_ids,
            ) || row.core.is_cataloged == Some(true),
        );
        return next;
    }

    if let Some(status) = local_hit_status(row, local_lookup) {
        return mark_local_source(row, Some(status));
    }

    let in_catalog = has_id_alias_match(
        &row.core.id,
        Some(row.core.owner.as_str()),
        Some(row.core.repo.as_str()),
        row.core.forge.as_deref(),
        catalog_ids,
    );
    let mut next = row.clone();
    next.core.is_cataloged = Some(in_catalog);
    next
}

/// 为在线搜索结果批量标注 `is_cataloged` 与本地收录 `source="local"`。
pub fn annotate_online_cataloged(
    online_apps: &[AppSummary],
    catalog_ids: &HashSet<String>,
    local_lookup: &LocalAliasStatus,
) -> Vec<AppSummary> {
    online_apps
        .iter()
        .map(|row| annotate_is_cataloged(row, catalog_ids, local_lookup))
        .collect()
}

/// 重标历史行（如最近浏览）的本地收录标记；`local_apps == None` 时原样透传防止误清缓存盖章。
pub fn restamp_local_marks(
    rows: &[AppSummary],
    catalog_ids: &HashSet<String>,
    local_apps: Option<&LocalAliasStatus>,
) -> Vec<AppSummary> {
    let Some(locals) = local_apps else {
        return rows.to_vec();
    };
    rows.iter()
        .map(|row| {
            if row.core.is_verified || row.core.source.as_deref() == Some("custom") {
                return row.clone();
            }
            if let Some(status) = local_hit_status(row, locals) {
                return mark_local_source(row, Some(status));
            }
            let in_catalog = has_id_alias_match(
                &row.core.id,
                Some(row.core.owner.as_str()),
                Some(row.core.repo.as_str()),
                row.core.forge.as_deref(),
                catalog_ids,
            );
            let mut next = row.clone();
            if next.core.source.as_deref() == Some("local") {
                next.core.source = None;
                next.core.status = None;
            }
            next.core.is_cataloged = Some(in_catalog);
            next
        })
        .collect()
}

/// 按当前设备平台选择过滤应用列表（加载中行在非空选择下保持可见，空选择 `∅` 恒返回空）。
pub fn select_platform_filtered_apps(
    apps: &[AppSummary],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> Vec<AppSummary> {
    if selected.is_empty() {
        return Vec::new();
    }
    apps.iter()
        .filter(|a| {
            match_platform_set_with_loading(
                Some(a.core.id.as_str()),
                &a.core.platforms,
                selected,
                resolved_other_ids,
            )
        })
        .cloned()
        .collect()
}

/// 统计列表各平台的分布计数（每个应用在同一平台桶内至多计 1 次；加载中行暂不计入 `other`）。
pub fn select_platform_counts(
    apps: &[AppSummary],
    resolved_other_ids: &HashSet<String>,
) -> PlatformCounts {
    count_platform_rows(
        apps.iter()
            .map(|app| (app.core.id.as_str(), app.core.platforms.as_slice())),
        resolved_other_ids,
    )
}

pub(crate) fn count_platform_rows<'a>(
    rows: impl IntoIterator<Item = (&'a str, &'a [String])>,
    resolved_other_ids: &HashSet<String>,
) -> PlatformCounts {
    let mut counts = PlatformCounts::default();
    for (key, platforms) in rows {
        if platforms.is_empty() {
            if !is_platform_loading(Some(key), platforms, resolved_other_ids) {
                counts.inc(PlatformId::Other);
            }
            continue;
        }
        let mut seen = BTreeSet::new();
        for raw in platforms {
            if let Some(pid) = PlatformId::parse(raw) {
                if seen.insert(pid) {
                    counts.inc(pid);
                }
            }
        }
    }
    counts
}

/// 按行别名键去重并合并多组应用的平台并集（供搜索态等侧栏平台计数消费）。
pub fn merge_apps_for_platform_counts(
    base_apps: &[AppSummary],
    extra_apps: &[AppSummary],
) -> Vec<AppSummary> {
    let mut alias_to_idx: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<AppSummary> = Vec::new();

    let mut append_or_merge = |app: &AppSummary| {
        let keys = row_alias_keys(
            &app.core.id,
            Some(app.core.owner.as_str()),
            Some(app.core.repo.as_str()),
            app.core.forge.as_deref(),
        );
        let existing_idx = keys.iter().find_map(|k| alias_to_idx.get(k).copied());
        let Some(idx) = existing_idx else {
            let idx = out.len();
            out.push(app.clone());
            for k in keys {
                alias_to_idx.insert(k, idx);
            }
            return;
        };
        for k in keys {
            alias_to_idx.entry(k).or_insert(idx);
        }
        let existing = &mut out[idx];
        if app.core.platforms.is_empty() {
            if existing.core.platforms.is_empty()
                && !existing.core.id.contains('/')
                && app.core.id.contains('/')
            {
                *existing = app.clone();
            }
            return;
        }
        if existing.core.platforms.is_empty() {
            *existing = app.clone();
            return;
        }
        let mut seen: BTreeSet<String> = existing
            .core
            .platforms
            .iter()
            .map(|p| p.trim().to_ascii_lowercase())
            .collect();
        for p in &app.core.platforms {
            let norm = p.trim().to_ascii_lowercase();
            if seen.insert(norm) {
                existing.core.platforms.push(p.clone());
            }
        }
    };

    for app in base_apps {
        append_or_merge(app);
    }
    for app in extra_apps {
        append_or_merge(app);
    }
    out
}

/// 生成 `canonical_lookup_id` -> `AppSummary` 快速查表索引。
pub fn build_apps_by_id(apps: &[AppSummary]) -> HashMap<String, AppSummary> {
    crate::frame_trace::count("build.catalog");
    let mut map = HashMap::with_capacity(apps.len());
    for app in apps {
        let key = canonical_lookup_id(&app.core.id);
        if !key.is_empty() {
            map.entry(key).or_insert_with(|| app.clone());
        }
    }
    map
}

/// 当前运行时的宿主平台。
pub const fn host_platform() -> PlatformId {
    #[cfg(target_os = "windows")]
    {
        PlatformId::Windows
    }
    #[cfg(target_os = "macos")]
    {
        PlatformId::Macos
    }
    #[cfg(target_os = "linux")]
    {
        PlatformId::Linux
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        PlatformId::Other
    }
}

/// 按安装方式推断兜底平台（`msi/setup_exe/winget -> windows` 等），无法判定的回退宿主平台。
pub fn infer_installed_fallback_platforms(install_method: &str, host: PlatformId) -> Vec<String> {
    let key = install_method.trim().to_ascii_lowercase();
    let inferred = match key.as_str() {
        "msi" | "setup_exe" | "winget" => PlatformId::Windows,
        "dmg" | "pkg" => PlatformId::Macos,
        "deb" | "rpm" | "appimage" => PlatformId::Linux,
        _ => host,
    };
    vec![inferred.as_str().to_string()]
}

/// 已装应用的平台解析结果行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlatformRow {
    pub id: String,
    pub platforms: Vec<String>,
}

/// 已装应用的平台解析链：
/// 1. 优先查 `full_merged_catalog_apps`（`apps_by_id`）；
/// 2. 缺失再查 `get_cached_app_details_batch` 缓存结果（含被隐藏目录项回退）；
/// 3. 仍缺失或平台为空则按 `install_method` 回退宿主平台，杜绝空平台筛选穿透。
pub fn resolve_installed_platform_rows(
    installed_apps: &[InstalledApp],
    apps_by_id: &HashMap<String, AppSummary>,
    cached_details_by_id: &HashMap<String, AppSummary>,
    host: PlatformId,
) -> Vec<InstalledPlatformRow> {
    crate::frame_trace::count("build.platform");
    installed_apps
        .iter()
        .map(|inst| {
            let key = canonical_lookup_id(&inst.app_id);
            let platforms = if let Some(catalog_entry) = apps_by_id.get(&key) {
                if !catalog_entry.core.platforms.is_empty() {
                    catalog_entry.core.platforms.clone()
                } else if let Some(cached) = cached_details_by_id.get(&key) {
                    if !cached.core.platforms.is_empty() {
                        cached.core.platforms.clone()
                    } else {
                        infer_installed_fallback_platforms(&inst.install_method, host)
                    }
                } else {
                    infer_installed_fallback_platforms(&inst.install_method, host)
                }
            } else if let Some(cached) = cached_details_by_id.get(&key) {
                if !cached.core.platforms.is_empty() {
                    cached.core.platforms.clone()
                } else {
                    infer_installed_fallback_platforms(&inst.install_method, host)
                }
            } else {
                infer_installed_fallback_platforms(&inst.install_method, host)
            };
            InstalledPlatformRow {
                id: inst.app_id.clone(),
                platforms,
            }
        })
        .collect()
}

fn build_installed_row_lookup(
    rows: &[InstalledPlatformRow],
) -> HashMap<String, &InstalledPlatformRow> {
    let mut map = HashMap::with_capacity(rows.len());
    for row in rows {
        let key = canonical_lookup_id(&row.id);
        if !key.is_empty() {
            map.entry(key).or_insert(row);
        }
    }
    map
}

/// 按解析后的平台行过滤已装应用（`selected` 为空时恒返回空，防止未命中行穿透）。
pub fn select_platform_filtered_installed(
    installed_apps: &[InstalledApp],
    rows: &[InstalledPlatformRow],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> Vec<InstalledApp> {
    if selected.is_empty() {
        return Vec::new();
    }
    let by_id = build_installed_row_lookup(rows);
    installed_apps
        .iter()
        .filter(|inst| {
            let key = canonical_lookup_id(&inst.app_id);
            match by_id.get(&key) {
                Some(row) => match_platform_set_with_loading(
                    Some(row.id.as_str()),
                    &row.platforms,
                    selected,
                    resolved_other_ids,
                ),
                None => false,
            }
        })
        .cloned()
        .collect()
}

/// 按已装应用对应的平台行过滤可用更新；无对应已装行的更新项一并排除。
pub fn select_platform_filtered_updates(
    updates: &[UpdateItem],
    rows: &[InstalledPlatformRow],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> Vec<UpdateItem> {
    if selected.is_empty() {
        return Vec::new();
    }
    let by_id = build_installed_row_lookup(rows);
    updates
        .iter()
        .filter(|u| {
            let key = canonical_lookup_id(&u.app_id);
            by_id.get(&key).is_some_and(|row| {
                match_platform_set_with_loading(
                    Some(row.id.as_str()),
                    &row.platforms,
                    selected,
                    resolved_other_ids,
                )
            })
        })
        .cloned()
        .collect()
}

/// [`sidebar_updates_count`] 的输入：已装/更新/规则数据、详情回填表与平台筛选上下文。
#[derive(Debug, Clone, Copy)]
pub struct SidebarUpdatesInput<'a> {
    pub installed_apps: &'a [InstalledApp],
    pub updates: &'a [UpdateItem],
    pub rules: &'a [UpdateRule],
    pub apps_by_id: &'a HashMap<String, AppSummary>,
    pub cached_details_by_id: &'a HashMap<String, AppSummary>,
    pub selected: &'a BTreeSet<PlatformId>,
    pub resolved_other_ids: &'a HashSet<String>,
    pub host: PlatformId,
}

/// 侧栏「我的应用」角标：当前 `selected_platforms` 下可更新且未 `is_frozen`、未 `is_hidden` 的已安装应用数。
pub fn sidebar_updates_count(input: &SidebarUpdatesInput<'_>) -> usize {
    let SidebarUpdatesInput {
        installed_apps,
        updates,
        rules,
        apps_by_id,
        cached_details_by_id,
        selected,
        resolved_other_ids,
        host,
    } = *input;
    if selected.is_empty() || installed_apps.is_empty() || updates.is_empty() {
        return 0;
    }
    let rows =
        resolve_installed_platform_rows(installed_apps, apps_by_id, cached_details_by_id, host);
    let filtered_installed =
        select_platform_filtered_installed(installed_apps, &rows, selected, resolved_other_ids);
    let filtered_updates =
        select_platform_filtered_updates(updates, &rows, selected, resolved_other_ids);

    let rules_by_id: HashMap<String, &UpdateRule> = rules
        .iter()
        .map(|r| (canonical_lookup_id(&r.app_id), r))
        .collect();
    let update_keys: HashSet<String> = filtered_updates
        .iter()
        .map(|u| canonical_lookup_id(&u.app_id))
        .collect();

    filtered_installed
        .iter()
        .filter(|inst| {
            let key = canonical_lookup_id(&inst.app_id);
            if !update_keys.contains(&key) {
                return false;
            }
            if let Some(rule) = rules_by_id.get(&key) {
                if rule.is_hidden || rule.is_frozen {
                    return false;
                }
            }
            true
        })
        .count()
}

/// 收藏页视图供应列表：全量合并目录（已平台过滤）∪ 未收录已水合占位行（同口径平台过滤 + `canonical_lookup_id` 去重）。
pub fn select_favorites_view_apps(
    catalog_platform_filtered: &[AppSummary],
    uncataloged_extra_apps: &[AppSummary],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> Vec<AppSummary> {
    if selected.is_empty() {
        return Vec::new();
    }
    if uncataloged_extra_apps.is_empty() {
        return catalog_platform_filtered.to_vec();
    }
    let mut seen: HashSet<String> = catalog_platform_filtered
        .iter()
        .map(|a| canonical_lookup_id(&a.core.id))
        .filter(|k| !k.is_empty())
        .collect();

    let mut out = catalog_platform_filtered.to_vec();
    for extra in uncataloged_extra_apps {
        if !match_platform_set_with_loading(
            Some(extra.core.id.as_str()),
            &extra.core.platforms,
            selected,
            resolved_other_ids,
        ) {
            continue;
        }
        let key = canonical_lookup_id(&extra.core.id);
        if !key.is_empty() && seen.insert(key) {
            out.push(extra.clone());
        }
    }
    out
}

/// 已装记录是否为 Node 全局包（`npm` / `pnpm` / `yarn` / `bun`）：以 `install_scope` 为准，
/// 缺失 `install_scope` 的存量记录回退按 `install_method` 判定。
pub fn is_node_pm_app(app: &InstalledApp) -> bool {
    match app.install_scope {
        Some(scope) => scope == yezi_core::models::InstallScope::NodePm,
        None => yezi_core::scanner::NodePm::from_method(&app.install_method).is_some(),
    }
}

/// 已装记录能否直接「启动」：需有可执行安装路径，或为 Node 包管理器纳管的 CLI。
pub fn installed_app_can_launch(app: &InstalledApp) -> bool {
    let path = app.install_path.trim().trim_matches('"');
    !path.is_empty() || is_node_pm_app(app)
}

/// 按 canonical id 查找已装记录并判断能否启动。
#[cfg(test)]
pub fn can_launch_installed(installed_apps: &[InstalledApp], app_id: &str) -> bool {
    let key = canonical_lookup_id(app_id);
    if key.is_empty() {
        return false;
    }
    installed_apps
        .iter()
        .find(|inst| canonical_lookup_id(&inst.app_id) == key)
        .is_some_and(installed_app_can_launch)
}

/// 侧栏「星标/收藏」角标：当前 `selected_platforms` 下的去重收藏数（含未收录已水合条目，不受页内/顶栏搜索词影响）。
pub fn sidebar_favorites_count(
    favorite_ids: &BTreeSet<String>,
    full_merged_catalog_apps: &[AppSummary],
    uncataloged_extra_apps: &[AppSummary],
    selected: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> usize {
    if selected.is_empty() || favorite_ids.is_empty() {
        return 0;
    }
    let mut remaining: HashSet<String> = favorite_ids
        .iter()
        .map(|id| canonical_lookup_id(id))
        .filter(|k| !k.is_empty())
        .collect();
    let mut count = 0;
    for app in full_merged_catalog_apps
        .iter()
        .chain(uncataloged_extra_apps)
    {
        if match_platform_set_with_loading(
            Some(&app.core.id),
            &app.core.platforms,
            selected,
            resolved_other_ids,
        ) && remaining.remove(&canonical_lookup_id(&app.core.id))
        {
            count += 1;
            if remaining.is_empty() {
                break;
            }
        }
    }
    count
}

/// 收录页四个互斥顶层分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingBucket {
    Draft,
    ToSubmit,
    Submitted,
    Archived,
}

/// 收录页各分组按当前平台筛选后的计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PendingGroupCounts {
    pub draft: usize,
    pub to_submit: usize,
    pub submitted: usize,
    pub archived: usize,
}

impl PendingGroupCounts {
    /// 未归档三组之和（`draft + to_submit + submitted`）。
    pub const fn unarchived_total(&self) -> usize {
        self.draft + self.to_submit + self.submitted
    }
}

pub fn classify_pending_bucket(entry: &CustomAppEntry) -> PendingBucket {
    if entry.archived {
        return PendingBucket::Archived;
    }
    if entry.status == "submitted" {
        return PendingBucket::Submitted;
    }
    if is_collected_status(Some(entry.status.as_str())) {
        return PendingBucket::ToSubmit;
    }
    PendingBucket::Draft
}

/// 统计收录页四组在当前 `selected_platforms` 下的数量。
pub fn select_pending_group_counts(
    entries: &[CustomAppEntry],
    selected: &BTreeSet<PlatformId>,
) -> PendingGroupCounts {
    let mut counts = PendingGroupCounts::default();
    if selected.is_empty() {
        return counts;
    }
    for entry in entries {
        if !match_platform_set(&entry.item.platforms, selected) {
            continue;
        }
        match classify_pending_bucket(entry) {
            PendingBucket::Draft => counts.draft += 1,
            PendingBucket::ToSubmit => counts.to_submit += 1,
            PendingBucket::Submitted => counts.submitted += 1,
            PendingBucket::Archived => counts.archived += 1,
        }
    }
    counts
}

/// 侧栏「收录」角标：当前 `selected_platforms` 下未归档（`draft + to_submit + submitted`）条目数。
pub fn sidebar_pending_count(entries: &[CustomAppEntry], selected: &BTreeSet<PlatformId>) -> usize {
    select_pending_group_counts(entries, selected).unarchived_total()
}

#[cfg(test)]
mod installed_rows_tests {
    use super::*;
    use yezi_core::models::VersionSource;

    fn installed(id: &str, method: &str, path: &str) -> InstalledApp {
        InstalledApp {
            app_id: id.to_string(),
            app_name: id.to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 0,
            install_method: method.to_string(),
            install_scope: None,
            install_path: path.to_string(),
            asset_name: String::new(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    #[test]
    fn empty_catalog_platforms_without_cache_use_install_method_fallback() {
        let inst = installed("acme/demo", "portable", "C:/apps/demo.exe");
        let summary: AppSummary = serde_json::from_str(
            r#"{"id":"acme/demo","name":"demo","owner":"acme","repo":"demo","icon":"",
               "icon_bg":"","description":"","stars":0,"forks":0,"license":"",
               "latest_version":"","category":"","category_name":"","is_verified":false,
               "platforms":[]}"#,
        )
        .expect("minimal AppSummary json");
        let apps_by_id = HashMap::from([(canonical_lookup_id("acme/demo"), summary)]);
        let rows = resolve_installed_platform_rows(
            std::slice::from_ref(&inst),
            &apps_by_id,
            &HashMap::new(),
            PlatformId::Windows,
        );
        assert_eq!(
            rows[0].platforms,
            infer_installed_fallback_platforms("portable", PlatformId::Windows)
        );
        assert!(!rows[0].platforms.is_empty());
    }

    #[test]
    fn can_launch_requires_install_path_or_node_pm() {
        let apps = vec![
            installed("acme/gui", "portable", "C:/apps/gui.exe"),
            installed("acme/nopath", "portable", "  "),
        ];
        assert!(can_launch_installed(&apps, "ACME/gui"));
        assert!(!can_launch_installed(&apps, "acme/nopath"));
        assert!(!can_launch_installed(&apps, "acme/absent"));
    }
}

//! 收录工作台纯逻辑模型：
//! 1. 四状态分桶（`Draft` / `ToSubmit` / `Submitted` / `Archived`）与平台筛选联动；
//! 2. `DraftLenient` 与 `SubmitStrict` 双档校验（通过 `draft-validation-cases.json` 全量契约测试）；
//! 3. 折叠段偏好 `ui.pending.section_prefs` 解析/序列化；
//! 4. 仓库坐标、`identifiers`、`csv` 解析与空白/复制草稿构建。

use crate::stores::{
    classify_pending_bucket, match_platform_set, select_pending_group_counts,
    select_platform_counts, PendingBucket, PendingGroupCounts, PlatformCounts, PlatformId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use yezi_core::db::custom_apps::CustomAppEntry;
use yezi_core::forge::{
    canonical_app_id_from_parts, ForgeType, RepositoryUrlParser, UniversalRepoCoord,
};
use yezi_core::github::models::CatalogItem;
use yezi_core::models::{AppCore, AppSummary};
use yezi_core::services::catalog_custom::LicenseAllowlist;

pub const PENDING_SECTIONS_PREF_KEY: &str = "ui.pending.section_prefs";

pub const PRESET_CATEGORIES: &[(&str, &str)] = &[
    ("dev", "categories.cat_dev_name"),
    ("media", "categories.cat_media_name"),
    ("office", "categories.cat_office_name"),
    ("security", "categories.cat_security_name"),
    ("graphics", "categories.cat_graphics_name"),
    ("network", "categories.cat_network_name"),
    ("system", "categories.cat_system_name"),
    ("reading", "categories.cat_reading_name"),
    ("ops", "categories.cat_ops_name"),
    ("games", "categories.cat_games_name"),
];

pub const SUPPORTED_PLATFORM_CHOICES: &[(&str, &str)] = &[
    ("windows", "Windows"),
    ("macos", "macOS"),
    ("linux", "Linux"),
];

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSectionPrefs {
    #[serde(default = "default_true")]
    pub b: bool,
    #[serde(default)]
    pub c: bool,
}

impl Default for PendingSectionPrefs {
    fn default() -> Self {
        Self { b: true, c: false }
    }
}

/// 草稿表单可折叠段：`Supplement`（补充信息，持久键 `b`）与 `Runtime`（运行配置，持久键 `c`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftSection {
    Supplement,
    Runtime,
}

impl PendingSectionPrefs {
    pub fn is_open(&self, section: DraftSection) -> bool {
        match section {
            DraftSection::Supplement => self.b,
            DraftSection::Runtime => self.c,
        }
    }

    pub fn toggle(&mut self, section: DraftSection) {
        let slot = match section {
            DraftSection::Supplement => &mut self.b,
            DraftSection::Runtime => &mut self.c,
        };
        *slot = !*slot;
    }
}

pub fn parse_pending_section_prefs(raw: Option<&str>) -> PendingSectionPrefs {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return PendingSectionPrefs::default();
    };
    serde_json::from_str::<PendingSectionPrefs>(s).unwrap_or_default()
}

pub fn serialize_pending_section_prefs(prefs: &PendingSectionPrefs) -> String {
    serde_json::to_string(prefs).unwrap_or_else(|_| r#"{"b":true,"c":false}"#.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationErrors {
    pub identity: Option<&'static str>,
    pub name: Option<&'static str>,
    pub description: Option<&'static str>,
    pub category: Option<&'static str>,
    pub homepage: Option<&'static str>,
    pub license: Option<&'static str>,
}

impl ValidationErrors {
    pub fn is_empty(&self) -> bool {
        self.identity.is_none()
            && self.name.is_none()
            && self.description.is_none()
            && self.category.is_none()
            && self.homepage.is_none()
            && self.license.is_none()
    }

    pub fn first_blocking_field(&self) -> Option<(&'static str, &'static str)> {
        if let Some(k) = self.identity {
            return Some(("identity", k));
        }
        if let Some(k) = self.name {
            return Some(("name", k));
        }
        if let Some(k) = self.description {
            return Some(("description", k));
        }
        if let Some(k) = self.category {
            return Some(("category", k));
        }
        if let Some(k) = self.homepage {
            return Some(("homepage", k));
        }
        if let Some(k) = self.license {
            return Some(("license", k));
        }
        None
    }
}

pub fn expected_canonical_id(
    forge: ForgeType,
    forge_host: Option<&str>,
    owner: &str,
    repo: &str,
) -> String {
    let owner_clean = owner.trim();
    let repo_clean = repo.trim();
    if owner_clean.is_empty() || repo_clean.is_empty() {
        return String::new();
    }
    if forge == ForgeType::GitHub
        && forge_host
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .is_none()
    {
        return canonical_app_id_from_parts(owner_clean, repo_clean);
    }
    let host = forge_host
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| forge.default_host())
        .to_lowercase();
    UniversalRepoCoord {
        forge,
        host,
        owner: owner_clean.to_string(),
        repo: repo_clean.to_string(),
    }
    .to_app_id()
    .to_lowercase()
}

/// 从草稿 `id` 还原托管源与自定义宿主（GitHub 及默认宿主返回 `None`），供表单保留源站信息并生成规范 `id`。
pub fn forge_from_item_id(id: &str) -> (ForgeType, Option<String>) {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return (ForgeType::GitHub, None);
    }
    match RepositoryUrlParser::parse(trimmed) {
        Some(coord) => {
            let host = (coord.host != coord.forge.default_host()).then_some(coord.host);
            (coord.forge, host)
        }
        None => (ForgeType::GitHub, None),
    }
}

pub fn validate_for_draft(item: &CatalogItem) -> ValidationErrors {
    validation_errors(item, None)
}

pub fn validate_for_submit(item: &CatalogItem, allowlist: &LicenseAllowlist) -> ValidationErrors {
    validation_errors(item, Some(allowlist))
}

fn validation_errors(item: &CatalogItem, strict: Option<&LicenseAllowlist>) -> ValidationErrors {
    use yezi_core::services::{draft_field_errors, DraftFieldError::*};
    let mut errors = ValidationErrors::default();
    for error in draft_field_errors(item, strict) {
        match error {
            OwnerRequired => errors.identity = Some("pending.errors.owner_required"),
            RepoRequired => errors.identity = Some("pending.errors.repo_required"),
            CoordSlash => errors.identity = Some("pending.errors.coord_slash"),
            CoordWhitespace => errors.identity = Some("pending.errors.coord_whitespace"),
            ForgeUnsupported(_) => errors.identity = Some("pending.errors.forge_unsupported"),
            InvalidId(id) if id.trim().is_empty() => {
                errors.identity = Some("pending.errors.id_required")
            }
            InvalidId(_) | IdMismatch(..) | NonCanonical(..) => {
                errors.identity = Some("pending.errors.id_mismatch")
            }
            NameRequired => errors.name = Some("pending.errors.name_required"),
            DescriptionRequired => errors.description = Some("pending.errors.description_required"),
            CategoryRequired => errors.category = Some("pending.errors.category_required"),
            InvalidCategory(..) => errors.category = Some("pending.errors.category_invalid"),
            HomepageRequired => errors.homepage = Some("pending.errors.homepage_required"),
            HomepageScheme => errors.homepage = Some("pending.errors.homepage_scheme"),
            LicenseRequired => errors.license = Some("pending.errors.license_required"),
            LicenseOsi(_) => errors.license = Some("pending.errors.license_osi"),
        }
    }
    errors
}

#[derive(Clone, Debug, Default)]
pub struct PendingBuckets {
    pub filtered_counts: PendingGroupCounts,
    pub total_counts: PendingGroupCounts,
    pub draft: Vec<CustomAppEntry>,
    pub to_submit: Vec<CustomAppEntry>,
    pub submitted: Vec<CustomAppEntry>,
    pub archived: Vec<CustomAppEntry>,
}

impl PendingBuckets {
    pub fn entries_for(&self, bucket: PendingBucket) -> &[CustomAppEntry] {
        match bucket {
            PendingBucket::Draft => &self.draft,
            PendingBucket::ToSubmit => &self.to_submit,
            PendingBucket::Submitted => &self.submitted,
            PendingBucket::Archived => &self.archived,
        }
    }
}

pub fn partition_pending_entries(
    entries: &[CustomAppEntry],
    selected_platforms: &BTreeSet<PlatformId>,
) -> PendingBuckets {
    let all_platforms = PlatformId::all_set();
    let total_counts = select_pending_group_counts(entries, &all_platforms);
    let filtered_counts = select_pending_group_counts(entries, selected_platforms);

    let mut out = PendingBuckets {
        filtered_counts,
        total_counts,
        ..PendingBuckets::default()
    };

    for entry in entries {
        if !match_platform_set(&entry.item.platforms, selected_platforms) {
            continue;
        }
        match classify_pending_bucket(entry) {
            PendingBucket::Draft => out.draft.push(entry.clone()),
            PendingBucket::ToSubmit => out.to_submit.push(entry.clone()),
            PendingBucket::Submitted => out.submitted.push(entry.clone()),
            PendingBucket::Archived => out.archived.push(entry.clone()),
        }
    }

    out
}

/// 智能默认着陆分组：`draft -> to_submit -> submitted -> archived`（优先在当前平台下非空的组，次选全局非空的组）。
pub fn pick_default_pending_bucket(buckets: &PendingBuckets) -> PendingBucket {
    let order = [
        PendingBucket::Draft,
        PendingBucket::ToSubmit,
        PendingBucket::Submitted,
        PendingBucket::Archived,
    ];
    for b in order {
        if !buckets.entries_for(b).is_empty() {
            return b;
        }
    }
    let totals = buckets.total_counts;
    if totals.draft > 0 {
        PendingBucket::Draft
    } else if totals.to_submit > 0 {
        PendingBucket::ToSubmit
    } else if totals.submitted > 0 {
        PendingBucket::Submitted
    } else if totals.archived > 0 {
        PendingBucket::Archived
    } else {
        PendingBucket::Draft
    }
}

/// 转正归档只更新条目，预览徽标以归档标记和收录状态为准。
pub fn pending_preview_summary(entry: &CustomAppEntry) -> AppSummary {
    let item = &entry.item;
    AppSummary {
        core: AppCore {
            id: item.id.clone(),
            name: item.name.clone(),
            description_en: item.description_en.clone(),
            owner: item.owner.clone(),
            repo: item.repo.clone(),
            icon: item.icon.clone(),
            icon_bg: item.icon_bg.clone(),
            description: item.description.clone(),
            stars: item.stars,
            forks: item.forks,
            license: item.license.clone(),
            latest_version: item.default_version.clone(),
            is_verified: entry.archived,
            forge: None,
            forge_host: None,
            homepage: item.homepage.clone(),
            platforms: item.platforms.clone(),
            category: item.category.clone(),
            category_name: item.category_name.clone(),
            is_cataloged: Some(false),
            source: None,
            status: Some(entry.status.clone()),
            added_at: item.added_at.clone(),
            released_at: item.released_at.clone(),
            alternatives: item.alternatives.clone(),
        },
    }
}

/// 统计当前分组签内条目的侧边栏平台分布（6 平台全覆盖，不受平台筛选影响）；
/// 收录池为空时返回 `None` 交还侧栏全局计数。
pub fn compute_pending_platform_counts(
    entries: &[CustomAppEntry],
    active_bucket: PendingBucket,
    resolved_other_ids: &HashSet<String>,
) -> Option<PlatformCounts> {
    if entries.is_empty() {
        return None;
    }
    let scope_summaries: Vec<AppSummary> = entries
        .iter()
        .filter(|e| classify_pending_bucket(e) == active_bucket)
        .map(|e| AppSummary {
            core: AppCore {
                id: e.id.clone(),
                name: e.item.name.clone(),
                description_en: e.item.description_en.clone(),
                owner: e.item.owner.clone(),
                repo: e.item.repo.clone(),
                icon: e.item.icon.clone(),
                icon_bg: e.item.icon_bg.clone(),
                description: e.item.description.clone(),
                stars: e.item.stars,
                forks: e.item.forks,
                license: e.item.license.clone(),
                latest_version: e.item.default_version.clone(),
                is_verified: e.item.is_verified,
                forge: None,
                forge_host: None,
                homepage: e.item.homepage.clone(),
                platforms: e.item.platforms.clone(),
                category: e.item.category.clone(),
                category_name: e.item.category_name.clone(),
                is_cataloged: Some(false),
                source: None,
                status: Some(e.status.clone()),
                added_at: e.item.added_at.clone(),
                released_at: e.item.released_at.clone(),
                alternatives: e.item.alternatives.clone(),
            },
        })
        .collect();

    Some(select_platform_counts(&scope_summaries, resolved_other_ids))
}

pub fn make_blank_draft_item() -> CatalogItem {
    CatalogItem {
        id: String::new(),
        name: String::new(),
        owner: String::new(),
        repo: String::new(),
        icon: String::new(),
        icon_bg: crate::theme::DEFAULT_ICON_BG.to_string(),
        description: String::new(),
        description_en: None,
        category: "dev".to_string(),
        category_name: String::new(),
        aliases: Vec::new(),
        alternatives: Vec::new(),
        default_version: String::new(),
        added_at: None,
        released_at: None,
        license: String::new(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: None,
        install_dirs: Vec::new(),
        search_subdirs: Vec::new(),
        publishers: Vec::new(),
        platforms: vec!["windows".to_string()],
        identifiers: HashMap::new(),
    }
}

pub fn duplicate_archived_as_draft(source: &CatalogItem) -> CatalogItem {
    let mut copy = source.clone();
    copy.id = String::new();
    copy.owner = String::new();
    copy.repo = String::new();
    copy.added_at = None;
    copy.released_at = None;
    copy.is_verified = false;
    copy
}

pub fn csv_to_list(raw: &str) -> Vec<String> {
    raw.split([',', '，'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

pub fn list_to_csv(items: &[String]) -> String {
    items.join(", ")
}

pub fn format_identifiers_text(map: &HashMap<String, Vec<String>>) -> String {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    keys.into_iter()
        .filter_map(|k| {
            let vals = map.get(k)?;
            if vals.is_empty() {
                None
            } else {
                Some(format!("{}={}", k, vals.join(", ")))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_identifiers_text(raw: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((plat, rest)) = trimmed.split_once('=') {
            let key = plat.trim().to_lowercase();
            let vals = csv_to_list(rest);
            if !key.is_empty() && !vals.is_empty() {
                out.insert(key, vals);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct ParityFixture {
        gate: ParityGate,
        cases: Vec<ParityCase>,
    }

    #[derive(Clone, Deserialize)]
    struct ParityGate {
        enabled: bool,
        allowed: Vec<String>,
    }

    #[derive(Deserialize)]
    struct ParityCase {
        name: String,
        mode: String,
        gate: Option<ParityGate>,
        item: ParityItem,
        expect: ParityExpect,
    }

    #[derive(Deserialize)]
    struct ParityItem {
        id: String,
        owner: String,
        repo: String,
        name: String,
        description: String,
        category: String,
        homepage: Option<String>,
        license: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        install_dirs: Vec<String>,
        #[serde(default)]
        search_subdirs: Vec<String>,
        #[serde(default)]
        publishers: Vec<String>,
        #[serde(default)]
        platforms: Vec<String>,
        #[serde(default)]
        identifiers: HashMap<String, Vec<String>>,
    }

    #[derive(Deserialize)]
    struct ParityExpect {
        ok: bool,
        field: Option<String>,
    }

    #[test]
    fn gpui_draft_validation_matches_core_fixture_parity_cases() {
        let raw = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/draft-validation-cases.json"
        ));
        let fixture: ParityFixture = serde_json::from_str(raw).unwrap();
        assert!(!fixture.cases.is_empty());

        for case in &fixture.cases {
            let gate_cfg = case.gate.clone().unwrap_or_else(|| fixture.gate.clone());
            let allowlist = LicenseAllowlist {
                enabled: gate_cfg.enabled,
                allowed: gate_cfg.allowed,
            };
            let mut item = make_blank_draft_item();
            item.id = case.item.id.clone();
            item.owner = case.item.owner.clone();
            item.repo = case.item.repo.clone();
            item.name = case.item.name.clone();
            item.description = case.item.description.clone();
            item.category = case.item.category.clone();
            item.homepage = case.item.homepage.clone();
            item.license = case.item.license.clone();
            item.aliases = case.item.aliases.clone();
            item.install_dirs = case.item.install_dirs.clone();
            item.search_subdirs = case.item.search_subdirs.clone();
            item.publishers = case.item.publishers.clone();
            item.platforms = case.item.platforms.clone();
            item.identifiers = case.item.identifiers.clone();

            let errors = match case.mode.as_str() {
                "draft" => validate_for_draft(&item),
                "submit" => validate_for_submit(&item, &allowlist),
                other => panic!("unexpected mode {other}"),
            };
            match (errors.is_empty(), case.expect.ok) {
                (true, true) => {}
                (false, false) => {
                    let (field, _) = errors.first_blocking_field().unwrap();
                    assert_eq!(
                        field,
                        case.expect.field.as_deref().unwrap_or(""),
                        "case '{}' mismatched blocking field",
                        case.name
                    );
                }
                (true, false) => panic!("case '{}' expected failure", case.name),
                (false, true) => panic!("case '{}' expected ok, got {:?}", case.name, errors),
            }
        }
    }

    #[test]
    fn smart_default_bucket_lands_on_first_non_empty_in_priority_order() {
        let mut e = CustomAppEntry {
            id: "a/b".to_string(),
            item: make_blank_draft_item(),
            status: "collected".to_string(),
            pr_url: None,
            created_at: 1,
            updated_at: 1,
            archived: false,
        };
        e.item.id = "a/b".to_string();
        e.item.platforms = vec!["windows".to_string()];

        let selected: BTreeSet<PlatformId> = [PlatformId::Windows].into_iter().collect();
        let buckets = partition_pending_entries(&[e], &selected);
        assert_eq!(
            pick_default_pending_bucket(&buckets),
            PendingBucket::ToSubmit
        );
    }

    fn entry(id: &str, status: &str, archived: bool, platforms: &[&str]) -> CustomAppEntry {
        let mut item = make_blank_draft_item();
        item.id = id.to_string();
        item.platforms = platforms.iter().map(|s| (*s).to_string()).collect();
        CustomAppEntry {
            id: id.to_string(),
            item,
            status: status.to_string(),
            pr_url: None,
            created_at: 1,
            updated_at: 1,
            archived,
        }
    }

    #[test]
    fn preview_badge_follows_library_status_and_archive_takes_priority() {
        use crate::components::{resolve_verified_badge_variant, VerifiedBadgeVariant::*};

        for (status, expected) in [
            ("draft", None),
            ("collected", Some(Local)),
            ("local_collected", Some(Local)),
            ("submitted", Some(Local)),
        ] {
            let mut row = entry("a/app", status, false, &[]);
            for (archived, badge) in [(false, expected), (true, Some(Verified))] {
                row.archived = archived;
                let core = pending_preview_summary(&row).core;
                assert_eq!(
                    resolve_verified_badge_variant(
                        core.is_verified,
                        core.source.as_deref(),
                        core.status.as_deref(),
                    ),
                    badge,
                    "{status}, archived={archived}"
                );
            }
        }
    }

    #[test]
    fn platform_counts_scope_to_active_tab_and_cover_mobile_platforms() {
        let entries = vec![
            entry("a/draft", "draft", false, &["android"]),
            entry("a/collected", "collected", false, &["ios", "windows"]),
            entry("a/archived", "submitted", true, &["linux"]),
        ];
        let none = HashSet::new();
        let draft = compute_pending_platform_counts(&entries, PendingBucket::Draft, &none).unwrap();
        assert_eq!((draft.android, draft.ios, draft.windows), (1, 0, 0));
        let to_submit =
            compute_pending_platform_counts(&entries, PendingBucket::ToSubmit, &none).unwrap();
        assert_eq!(
            (to_submit.ios, to_submit.windows, to_submit.android),
            (1, 1, 0)
        );
        let submitted =
            compute_pending_platform_counts(&entries, PendingBucket::Submitted, &none).unwrap();
        assert_eq!(submitted, PlatformCounts::default());
        assert_eq!(
            compute_pending_platform_counts(&[], PendingBucket::Draft, &none),
            None
        );

        let buckets = partition_pending_entries(&entries, &BTreeSet::new());
        assert_eq!(buckets.total_counts.draft, 1);
        assert_eq!(buckets.total_counts.to_submit, 1);
        assert_eq!(buckets.filtered_counts.unarchived_total(), 0);
    }

    #[test]
    fn non_github_forge_ids_fail_with_dedicated_error_and_restore_forge() {
        let mut item = make_blank_draft_item();
        item.owner = "acme".to_string();
        item.repo = "atlas".to_string();
        item.id = expected_canonical_id(ForgeType::Codeberg, None, "acme", "atlas");
        assert_eq!(
            validate_for_draft(&item).identity,
            Some("pending.errors.forge_unsupported")
        );
        assert_eq!(forge_from_item_id(&item.id), (ForgeType::Codeberg, None));
        let gitea = expected_canonical_id(ForgeType::Gitea, Some("git.example.com"), "a", "b");
        assert_eq!(
            forge_from_item_id(&gitea),
            (ForgeType::Gitea, Some("git.example.com".to_string()))
        );
        assert_eq!(forge_from_item_id("acme/atlas"), (ForgeType::GitHub, None));
        item.id = "acme/atlas".to_string();
        assert!(validate_for_draft(&item).is_empty());
    }

    #[test]
    fn pending_section_prefs_roundtrip_preserves_b_and_c() {
        let prefs = PendingSectionPrefs { b: true, c: false };
        let json = serialize_pending_section_prefs(&prefs);
        assert_eq!(parse_pending_section_prefs(Some(&json)), prefs);
        assert_eq!(
            parse_pending_section_prefs(Some("not json")),
            PendingSectionPrefs::default()
        );
    }
}

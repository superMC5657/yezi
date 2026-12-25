//! `AppImportModal` 的纯数据类型与无副作用辅助函数。

use super::*;

pub(super) const MAX_REASON_TAGS: usize = 3;
/// 自定义扫描路径上限（与 `CONTEXT.md` 及设置页存储分组「至多 20 项」一致）。
pub(super) const MAX_CUSTOM_SCAN_DIRS: usize = 20;

/// 判断扫描匹配项是否达到高置信默认勾选阈值。
pub fn is_high_confidence(item: &AppMatchResult) -> bool {
    !requires_desktop_choice(item)
        && (item.confidence_tier == ConfidenceTier::High
            || item.confidence >= TIER_HIGH_CONFIDENCE_THRESHOLD)
}

/// 归集条目全部候选来源：索引 `0` 为主来源，其后为次优候选列表。
pub fn candidates_of(item: &AppMatchResult) -> Vec<MatchedSourceCandidate> {
    let mut out = Vec::with_capacity(1 + item.alternative_sources.len());
    out.push(item.primary_candidate());
    out.extend(item.alternative_sources.iter().cloned());
    out
}

/// 返回条目当前激活候选（越界时回落主来源 `0`）。
pub fn active_candidate_of(
    item: &AppMatchResult,
    selected_idx: Option<usize>,
) -> (Vec<MatchedSourceCandidate>, usize, MatchedSourceCandidate) {
    let candidates = candidates_of(item);
    let idx = selected_idx.filter(|&i| i < candidates.len()).unwrap_or(0);
    let active = candidates[idx].clone();
    (candidates, idx, active)
}

pub(super) fn desktop_binding_of(candidate: &MatchedSourceCandidate) -> Option<&str> {
    (candidate.scanned.source_kind == Some(SourceKind::Desktop)
        && candidate
            .resolved_executable_path
            .as_deref()
            .is_some_and(|p| p.starts_with('/')))
    .then_some(
        candidate
            .scanned
            .package_name
            .as_deref()
            .filter(|name| !name.is_empty()),
    )
    .flatten()
}

pub(super) fn requires_desktop_choice(item: &AppMatchResult) -> bool {
    desktop_binding_of(&item.primary_candidate()).is_some()
        || item
            .alternative_sources
            .iter()
            .any(|candidate| desktop_binding_of(candidate).is_some())
}

pub(super) fn can_select_source(item: &AppMatchResult, selected_idx: Option<usize>) -> bool {
    if !requires_desktop_choice(item) {
        return true;
    }
    match selected_idx {
        Some(0) => desktop_binding_of(&item.primary_candidate()).is_some(),
        Some(idx) => item
            .alternative_sources
            .get(idx - 1)
            .is_some_and(|c| desktop_binding_of(c).is_some()),
        None => false,
    }
}

/// 按所选来源构造纳管请求：Node 包以目录为路径并带 `install_method` + `package_name`，便携目录按 `portable_zip` 纳管。
pub fn import_request_of(
    item: &AppMatchResult,
    active: &MatchedSourceCandidate,
) -> ImportAppRequest {
    let kind = active.scanned.source_kind;
    let node_pm = kind.is_some_and(SourceKind::is_node_pm);
    let binding_package = desktop_binding_of(active);
    let install_path = if kind == Some(SourceKind::SharedDir) {
        active.scanned.install_location.clone()
    } else if node_pm || active.scanned.link_target.is_some() {
        active
            .scanned
            .install_location
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| active.resolved_executable_path.clone())
    } else {
        active
            .resolved_executable_path
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| active.scanned.install_location.clone())
    };
    let install_method = match kind {
        Some(sk) if sk.is_node_pm() => Some(sk.to_method_str().to_string()),
        Some(SourceKind::PortableDir) => Some("portable_zip".to_string()),
        Some(SourceKind::SharedDir) => Some("shared_dir".to_string()),
        _ => None,
    };
    let package_name = if node_pm {
        active.scanned.package_name.clone()
    } else {
        binding_package.map(str::to_owned)
    };

    ImportAppRequest {
        deb_entry_choice: desktop_binding_of(active).and(active.deb_entry_choice.clone()),
        expected_link_target: active.scanned.link_target.clone(),
        app_id: item.catalog_id.clone(),
        app_name: item.name.clone(),
        version: active.local_version.clone(),
        install_path,
        uninstall_command: if binding_package.is_some() {
            None
        } else {
            active.scanned.uninstall_string.clone()
        },
        installed_at: active.scanned.installed_at,
        install_method,
        package_name,
    }
}

pub(super) trait SourceKindStrExt {
    fn to_method_str(self) -> &'static str;
}
impl SourceKindStrExt for SourceKind {
    fn to_method_str(self) -> &'static str {
        match self {
            Self::Registry => "registry",
            Self::Scoop => "scoop",
            Self::Shortcut => "shortcut",
            Self::Desktop => "desktop",
            Self::Appimage => "appimage",
            Self::MacosApp => "macos_app",
            Self::PortableDir => "portable_dir",
            Self::SharedDir => "shared_dir",
            Self::CustomDir => "custom_dir",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }
}

pub fn source_kind_i18n_key(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Registry => "import_modal.sources.registry",
        SourceKind::Scoop => "import_modal.sources.scoop",
        SourceKind::Shortcut => "import_modal.sources.shortcut",
        SourceKind::Desktop => "import_modal.sources.desktop",
        SourceKind::Appimage => "import_modal.sources.appimage",
        SourceKind::MacosApp => "import_modal.sources.macos_app",
        SourceKind::PortableDir => "import_modal.sources.portable_dir",
        SourceKind::SharedDir => "import_modal.sources.shared_dir",
        SourceKind::CustomDir => "import_modal.sources.custom_dir",
        SourceKind::Npm => "import_modal.sources.npm",
        SourceKind::Pnpm => "import_modal.sources.pnpm",
        SourceKind::Yarn => "import_modal.sources.yarn",
        SourceKind::Bun => "import_modal.sources.bun",
    }
}

pub fn match_reason_i18n_key(reason: MatchReason) -> &'static str {
    match reason {
        MatchReason::ExactName => "import_modal.reasons.exact_name",
        MatchReason::PrefixName => "import_modal.reasons.prefix_name",
        MatchReason::Alias => "import_modal.reasons.alias",
        MatchReason::Executable => "import_modal.reasons.executable",
        MatchReason::BundleId => "import_modal.reasons.bundle_id",
        MatchReason::InstallDir => "import_modal.reasons.install_dir",
        MatchReason::Publisher => "import_modal.reasons.publisher",
        MatchReason::Version => "import_modal.reasons.version",
        MatchReason::RepositoryCoord => "import_modal.reasons.repository_coord",
        MatchReason::PortableDirId => "import_modal.reasons.portable_dir_id",
    }
}

/// 本机检测名与收录名不同（忽略大小写与首尾空白）时返回本机名。
pub fn detected_name_of<'a>(
    candidate: &'a MatchedSourceCandidate,
    catalog_name: &str,
) -> Option<&'a str> {
    let local = candidate.scanned.display_name.trim();
    if local.is_empty() || local.eq_ignore_ascii_case(catalog_name.trim()) {
        None
    } else {
        Some(local)
    }
}

/// 从扫描结果中提取默认勾选集合（高置信度条目）。
pub fn default_selected_ids(matches: &[AppMatchResult]) -> BTreeSet<String> {
    matches
        .iter()
        .filter(|item| is_high_confidence(item))
        .map(|item| item.catalog_id.clone())
        .collect()
}

/// 按当前选中集合与每条激活候选生成批量导入请求。
pub fn build_import_requests(
    matches: &[AppMatchResult],
    selected_ids: &BTreeSet<String>,
    selected_source_by_id: &HashMap<String, usize>,
) -> Vec<ImportAppRequest> {
    matches
        .iter()
        .filter(|m| {
            selected_ids.contains(&m.catalog_id)
                && can_select_source(m, selected_source_by_id.get(&m.catalog_id).copied())
        })
        .map(|m| {
            let idx = selected_source_by_id.get(&m.catalog_id).copied();
            let (_, _, active) = active_candidate_of(m, idx);
            import_request_of(m, &active)
        })
        .collect()
}

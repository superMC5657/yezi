//! 纯版本比较与安装方式分类辅助（零 IO，全平台通用）。

/// 剥离纯粹非数字的仓库组件 tag 前缀（如 `rust-v0.167.0` → `0.167.0`、`sdk-typescript-v0.1.30` → `0.1.30`），
/// 保持复合非 SemVer tag（如 `v26.02-v1.5.7-R2`）原样不变以免误判。
fn strip_component_tag_prefix(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    for (i, win) in bytes.windows(3).enumerate() {
        if win[0] == b'-' && (win[1] == b'v' || win[1] == b'V') && win[2].is_ascii_digit() {
            let prefix = &raw[..i];
            if !prefix.is_empty()
                && prefix.as_bytes()[0].is_ascii_alphabetic()
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic() || matches!(b, b'-' | b'_'))
            {
                return &raw[i + 2..];
            }
        }
    }
    raw
}

/// An exact package version, optionally prefixed as a component release tag.
/// Comparison-only aliases such as two- and four-part numbers cannot be pinned.
pub fn exact_release_version(tag: &str) -> Option<semver::Version> {
    let version = strip_component_tag_prefix(tag);
    let raw = if version == tag {
        tag.strip_prefix(['v', 'V']).unwrap_or(tag)
    } else {
        version
    };
    semver::Version::parse(raw).ok()
}

/// 判断 `latest` 是否严格高于 `current`（SemVer 优先，4 段纯数字末段为 0 视为 3 段，2 段纯数字补 `.0`）。
/// 任一侧为空（版本未知）返回 `false`；仅两侧都不可解析为 SemVer 时退化为归一化字符串不等；
/// 单侧不可解析返回 `false` 以防误报。
pub fn is_version_newer(current: &str, latest: &str) -> bool {
    if current.trim().is_empty() || latest.trim().is_empty() {
        return false;
    }

    /// 归一化：去组件前缀与 `v`/`V` 前缀与空白；4 段式纯数字 MSI 且末段为 0 时截断为 3 段；
    /// 无后缀的 2 段纯数字（`0.16`、`10.38`）补成 3 段，以便与 PE 版本资源的 `0.15.0` 比较。
    fn normalize(s: &str) -> String {
        let stripped = strip_component_tag_prefix(s.trim());
        let clean = stripped.trim_start_matches(['v', 'V']).trim();
        let parts: Vec<&str> = clean.split('.').collect();
        if parts.len() == 2
            && parts.iter().all(|p| {
                !p.is_empty()
                    && p.bytes().all(|b| b.is_ascii_digit())
                    && (p.len() == 1 || !p.starts_with('0'))
            })
        {
            return format!("{}.{}.0", parts[0], parts[1]);
        }
        if parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            && parts[3].trim_start_matches('0').is_empty()
        {
            return parts[..3].join(".");
        }
        clean.to_string()
    }

    let cur = normalize(current);
    let lat = normalize(latest);
    match (semver::Version::parse(&cur), semver::Version::parse(&lat)) {
        (Ok(c), Ok(l)) => l > c,
        (Err(_), Err(_)) => cur != lat,
        _ => false,
    }
}

/// Hidden entries stay eligible for the rule-management view.
pub fn update_allowed(tag: &str, rule: Option<&crate::models::UpdateRule>) -> bool {
    !rule.is_some_and(|r| {
        r.is_frozen
            || r.skipped_version.as_deref().is_some_and(|s| {
                s.trim().trim_start_matches('v') == tag.trim().trim_start_matches('v')
            })
    })
}

/// 判断 `installed_apps.install_method` 是否属于 Node 全局包管理器（npm / pnpm / yarn / bun）。
pub fn is_node_pm_install_method(method: &str) -> bool {
    let m = method.trim();
    ["npm", "pnpm", "yarn", "bun"]
        .into_iter()
        .any(|pm| pm.eq_ignore_ascii_case(m))
}

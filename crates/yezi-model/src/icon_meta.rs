//! 图标事件载荷与 README 正文插图过滤纯逻辑（零 IO/HTTP 依赖）。

use std::path::PathBuf;

/// 补探上下文（携带各调用方独立的世代计数器 `gen`）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum IconFetchCtx {
    Search { search_id: String, gen: u64 },
    Trend { board: String, gen: u64 },
    Starred { gen: u64 },
    Launchpad { gen: u64 },
}

/// 图标就绪事件载荷（`CoreEvent::IconReady`）。
/// `path` 为本地缓存绝对路径（写盘失败时为空）；`url` 为探测命中的远端图标 URL；
/// `level` 为 2/3/4；`via` 为 `"live"` 或 `"m2"`。
#[derive(Debug, Clone, serde::Serialize)]
pub struct IconReadyPayload {
    /// 小写 `owner/repo`（与 DB 主键同源）。
    pub id: String,
    pub path: PathBuf,
    pub url: String,
    pub level: i32,
    /// `"live"` 或 `"m2"`。
    pub via: String,
    pub context: IconFetchCtx,
}

/// Local Tauri image presentation transport is never a persistable remote URL.
pub fn is_local_asset_presentation_url(value: &str) -> bool {
    let value = value.trim();
    if value
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("yezi-asset:"))
    {
        return true;
    }
    if !value.split_once(':').is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    }) {
        return false;
    }
    url::Url::parse(value)
        .ok()
        .and_then(|url| {
            url.host_str().map(|host| {
                host.trim_end_matches('.')
                    .eq_ignore_ascii_case("yezi-asset.localhost")
            })
        })
        .unwrap_or(false)
}

/// README 正文插图关键词表（用于 `is_readme_body_image` 按文件名 stem 精确排除）。
pub const BODY_IMAGE_KEYWORDS: &[&str] = &[
    "screenshot",
    "preview",
    "banner",
    "badge",
    "demo",
    "diagram",
    "architecture",
    "cover",
    "workflow",
    "license",
];

/// 判断路径或 URL 是否为 README 正文插图（屏蔽 `shields.io` 及精确匹配的插图文件名，含 `logo`/`icon` 放行）。
pub fn is_readme_body_image(path_or_url: &str) -> bool {
    let lower_full = path_or_url.to_ascii_lowercase();
    if lower_full.contains("shields.io") {
        return true;
    }
    let trimmed = path_or_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let no_frag = trimmed.split(['#', '?']).next().unwrap_or(trimmed);
    let path = if let Some(idx) = no_frag.find("://") {
        let after = &no_frag[idx + 3..];
        after.find('/').map(|i| &after[i + 1..]).unwrap_or("")
    } else {
        no_frag
    };
    let filename = path.rsplit('/').next().unwrap_or(path).trim();
    if filename.is_empty() {
        return false;
    }
    let stem = filename
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(filename)
        .to_ascii_lowercase();
    let stem = stem.trim();
    if stem.is_empty() {
        return false;
    }
    if stem.contains("logo") || stem.contains("icon") {
        return false;
    }
    BODY_IMAGE_KEYWORDS
        .iter()
        .any(|k| *k == stem || (stem.len() == k.len() + 1 && stem.strip_suffix('s') == Some(*k)))
}

//! Tauri WebView 资产传输：受限的 `yezi-asset` 二进制协议与旧 `data:` IPC 适配。
//! 协议只从运行时限定的 `icons` 与 `cache/assets` 目录句柄读取合法图片。

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tauri::http::{Method, Request, Response, StatusCode};
use yezi_core::icons::{detect_image_mime, is_valid_image, IconCycleResult as CoreIconCycleResult};
use yezi_core::launchpad::LaunchpadFeedResponse;
use yezi_core::models::{AppDetail, AppSummary, HydratedRepoCard, StarredPageResult, UpdateItem};
use yezi_core::recommend::FeaturedPage;
use yezi_core::services::{
    ConfirmedIcon, FeedPage, OnlineSearchResult, RecentlyViewedApp, SimilarAppsResponse,
};

// This protocol can only resolve relative paths from pinned directory handles.
// Never turn a URI back into an ambient filesystem path for opening.
const MAX_ASSET_BYTES: u64 = 5 * 1024 * 1024;
const MAX_SVG_BYTES: usize = 256 * 1024;
const MAX_URL_PATH: usize = 2048;
const MAX_COMPONENTS: usize = 12;
const SVG_NS: &str = "http://www.w3.org/2000/svg";

#[derive(Clone, Copy)]
pub(crate) enum AssetScope {
    Icons,
    Cache,
}

impl AssetScope {
    fn prefix(self) -> &'static str {
        match self {
            Self::Icons => "icons",
            Self::Cache => "cache",
        }
    }
}

#[derive(Clone, Copy)]
enum AssetOrigin {
    LocalScheme,
    LocalhostHttp,
}

impl AssetOrigin {
    fn current() -> Self {
        if cfg!(any(windows, target_os = "android")) {
            Self::LocalhostHttp
        } else {
            Self::LocalScheme
        }
    }

    fn scheme(self) -> &'static str {
        match self {
            Self::LocalScheme => "yezi-asset",
            Self::LocalhostHttp => "http",
        }
    }

    fn authority(self) -> &'static str {
        match self {
            Self::LocalScheme => "localhost",
            Self::LocalhostHttp => "yezi-asset.localhost",
        }
    }
}

struct AssetRoot {
    base: PathBuf,
    child: &'static str,
    configured: PathBuf,
    opened: OnceLock<OpenedRoot>,
}

struct OpenedRoot {
    canonical: PathBuf,
    dir: Dir,
}

impl AssetRoot {
    fn new(base: PathBuf, child: &'static str) -> Self {
        let configured = base.join(child);
        Self {
            base,
            child,
            configured,
            opened: OnceLock::new(),
        }
    }

    fn open_root(&self) -> std::io::Result<OpenedRoot> {
        // The bootstrap-provided parent is trusted (including OS path aliases).
        // Neither the application directory nor its serving child may be a link.
        let base_name = self
            .base
            .file_name()
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        let parent = self.base.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        let parent = std::fs::canonicalize(parent)?;
        let dir = Dir::open_ambient_dir(&parent, cap_std::ambient_authority())?
            .open_dir_nofollow(base_name)?
            .open_dir_nofollow(self.child)?;
        Ok(OpenedRoot {
            canonical: parent.join(base_name).join(self.child),
            dir,
        })
    }

    fn get(&self) -> std::io::Result<&OpenedRoot> {
        if let Some(value) = self.opened.get() {
            return Ok(value);
        }
        let opened = self.open_root()?;
        // Do not cache failed acquisition: the cache child can be created lazily.
        Ok(self.opened.get_or_init(|| opened))
    }
}

pub(crate) struct AssetRoots {
    icons: AssetRoot,
    cache: AssetRoot,
    readers: tokio::sync::Semaphore,
}

impl AssetRoots {
    pub(crate) fn new(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let roots = Self {
            icons: AssetRoot::new(data_dir, "icons"),
            // Body, README and other unrelated cache entries are not assets.
            cache: AssetRoot::new(cache_dir, "assets"),
            readers: tokio::sync::Semaphore::new(8),
        };
        let _ = roots.icons.get();
        let _ = roots.cache.get();
        roots
    }

    fn root(&self, scope: AssetScope) -> &AssetRoot {
        match scope {
            AssetScope::Icons => &self.icons,
            AssetScope::Cache => &self.cache,
        }
    }
}

fn valid_component(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }));
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && !s.ends_with(['.', ' '])
        && !reserved
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '/' | '\\' | '%' | ':' | '<' | '>' | '"' | '|' | '?' | '*'
                )
        })
}

fn encode_component(s: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            encoded.push(b.into());
        } else {
            encoded.push('%');
            encoded.push(HEX[(b >> 4) as usize].into());
            encoded.push(HEX[(b & 15) as usize].into());
        }
    }
    encoded
}

fn decode_component(s: &str) -> Option<String> {
    let mut raw = s.bytes();
    let mut bytes = Vec::with_capacity(s.len());
    while let Some(b) = raw.next() {
        bytes.push(if b == b'%' {
            let a = char::from(raw.next()?).to_digit(16)?;
            let b = char::from(raw.next()?).to_digit(16)?;
            ((a << 4) | b) as u8
        } else {
            b
        });
    }
    let decoded = String::from_utf8(bytes).ok()?;
    (valid_component(&decoded) && encode_component(&decoded) == s).then_some(decoded)
}

fn bounded_file_info(file: &cap_std::fs::File) -> Option<(u64, u64)> {
    let metadata = file.metadata().ok()?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || !(1..=MAX_ASSET_BYTES).contains(&metadata.len())
    {
        return None;
    }
    // Identity distinguishes same-length atomic replacements, including those
    // preserving mtime. The status-change timestamp also covers in-place writes
    // on Unix. No body read, allocation or hashing is needed on the IPC path.
    let mut h = std::hash::DefaultHasher::new();
    (
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.modified().ok()?.into_std(),
    )
        .hash(&mut h);
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt as _;
        (metadata.ctime(), metadata.ctime_nsec()).hash(&mut h);
    }
    Some((metadata.len(), h.finish()))
}

fn open_asset(root: &OpenedRoot, components: &[&str]) -> Option<cap_std::fs::File> {
    let (leaf, dirs) = components.split_last()?;
    if components.len() > MAX_COMPONENTS || !components.iter().all(|s| valid_component(s)) {
        return None;
    }
    // Descend one normal component at a time without following symlinks.
    let mut parent = None;
    for component in dirs {
        let child = parent
            .as_ref()
            .unwrap_or(&root.dir)
            .open_dir_nofollow(component)
            .ok()?;
        parent = Some(child);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No).nonblock(true);
    parent
        .as_ref()
        .unwrap_or(&root.dir)
        .open_with(leaf, &options)
        .ok()
}

fn url_for_path(
    path: &Path,
    scope: AssetScope,
    roots: &AssetRoots,
    origin: AssetOrigin,
) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let root = roots.root(scope);
    let opened = root.get().ok()?;
    let relative = path
        .strip_prefix(&root.configured)
        .or_else(|_| path.strip_prefix(&opened.canonical))
        .ok()?;
    let components = relative
        .components()
        .map(|part| match part {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let file = open_asset(opened, &components)?;
    let (_, version) = bounded_file_info(&file)?;
    let path = components
        .iter()
        .map(|part| encode_component(part))
        .collect::<Vec<_>>()
        .join("/");
    if path.len() + scope.prefix().len() + 2 > MAX_URL_PATH {
        return None;
    }
    Some(format!(
        "{}://{}/{}/{path}?v={version:016x}",
        origin.scheme(),
        origin.authority(),
        scope.prefix()
    ))
}

/// Encoder for the IPC migration in ticket 39; no file body enters IPC.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "38 installs the protocol; 39 switches the IPC encoder"
    )
)]
pub(crate) fn path_to_asset_url(
    path: &Path,
    scope: AssetScope,
    roots: &AssetRoots,
) -> Option<String> {
    url_for_path(path, scope, roots, AssetOrigin::current())
}

// Keep SVG delivery down to static XML. No element or attribute that introduces
// script, CSS stylesheets, animation, HTML or network resources is admitted.
// Removable compatibility fallback before 39 remains the existing IPC path.
const SVG_ELEMENTS: &str = "svg g path rect circle ellipse line polyline polygon title desc defs \
    clipPath mask linearGradient radialGradient stop pattern symbol use text tspan";
const SVG_ATTRIBUTES: &str = "id viewBox version width height d x y x1 y1 x2 y2 rx ry cx cy r fx fy \
    fr points role aria-label aria-hidden preserveAspectRatio transform fill-rule fill-opacity \
    stroke-width stroke-linecap stroke-linejoin stroke-dasharray stroke-dashoffset stroke-miterlimit \
    stroke-opacity clip-rule clipPathUnits maskUnits maskContentUnits gradientTransform gradientUnits \
    spreadMethod offset stop-color stop-opacity opacity color vector-effect patternUnits \
    patternContentUnits patternTransform text-anchor font-size font-family font-weight dominant-baseline dx dy";

fn static_svg_only(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_SVG_BYTES {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 8192,
        ..Default::default()
    };
    let Ok(doc) =
        roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
    else {
        return false;
    };
    doc.root_element().has_tag_name("svg")
        && doc.descendants().all(|node| {
            if !node.is_element() {
                return !node.is_pi();
            }
            let tag = node.tag_name();
            matches!(tag.namespace(), None | Some(SVG_NS))
                && SVG_ELEMENTS
                    .split_ascii_whitespace()
                    .any(|t| t == tag.name())
                && node.attributes().all(|a| safe_svg_attribute(tag.name(), a))
        })
}

fn safe_svg_attribute(element: &str, attr: roxmltree::Attribute<'_, '_>) -> bool {
    let name = attr.name();
    let value = attr.value().trim();
    if name == "href" {
        return matches!(
            element,
            "use" | "linearGradient" | "radialGradient" | "pattern"
        ) && matches!(
            attr.namespace(),
            None | Some("http://www.w3.org/1999/xlink")
        ) && local_svg_ref(value);
    }
    if attr.namespace().is_some() || value.contains('\\') {
        return false;
    }
    if matches!(name, "fill" | "stroke" | "clip-path" | "mask") {
        return !value.contains(['(', ')'])
            || value
                .strip_prefix("url(")
                .and_then(|v| v.strip_suffix(')'))
                .is_some_and(local_svg_ref)
            || ["rgb(", "rgba(", "hsl(", "hsla("].iter().any(|p| {
                value
                    .strip_prefix(p)
                    .and_then(|v| v.strip_suffix(')'))
                    .is_some_and(|v| {
                        v.bytes().all(|b| {
                            b.is_ascii_digit() || matches!(b, b' ' | b',' | b'.' | b'%' | b'-')
                        })
                    })
            });
    }
    SVG_ATTRIBUTES.split_ascii_whitespace().any(|a| a == name)
}

fn local_svg_ref(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|id| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    })
}

fn asset_mime(bytes: &[u8]) -> Option<&'static str> {
    if !is_valid_image(bytes) {
        return None;
    }
    let mime = detect_image_mime(bytes);
    (mime != "image/svg+xml" || static_svg_only(bytes)).then_some(mime)
}

fn empty_asset(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Cache-Control", "no-store")
        .body(Vec::new())
        .expect("static asset error headers")
}

fn serve_asset(roots: &AssetRoots, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() != Method::GET
        || !request.body().is_empty()
        || request.uri().scheme_str() != Some("yezi-asset")
        || request.uri().authority().map(|s| s.as_str()) != Some("localhost")
    {
        return empty_asset(StatusCode::FORBIDDEN);
    }
    let raw = request.uri().path();
    if raw.len() > MAX_URL_PATH {
        return empty_asset(StatusCode::FORBIDDEN);
    }
    let Some((prefix, path)) = raw.strip_prefix('/').and_then(|raw| raw.split_once('/')) else {
        return empty_asset(StatusCode::FORBIDDEN);
    };
    let scope = match prefix {
        "icons" => AssetScope::Icons,
        "cache" => AssetScope::Cache,
        _ => return empty_asset(StatusCode::FORBIDDEN),
    };
    let Some(parts) = path
        .split('/')
        .map(decode_component)
        .collect::<Option<Vec<_>>>()
    else {
        return empty_asset(StatusCode::FORBIDDEN);
    };
    if parts.len() > MAX_COMPONENTS {
        return empty_asset(StatusCode::FORBIDDEN);
    }
    let Some(version) = request
        .uri()
        .query()
        .and_then(|q| q.strip_prefix("v="))
        .filter(|v| {
            v.len() == 16
                && v.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .and_then(|v| u64::from_str_radix(v, 16).ok())
    else {
        return empty_asset(StatusCode::FORBIDDEN);
    };
    let Ok(root) = roots.root(scope).get() else {
        return empty_asset(StatusCode::NOT_FOUND);
    };
    let parts: Vec<_> = parts.iter().map(String::as_str).collect();
    let Some(mut file) = open_asset(root, &parts) else {
        return empty_asset(StatusCode::NOT_FOUND);
    };
    let Some((len, revision)) = bounded_file_info(&file) else {
        return empty_asset(StatusCode::NOT_FOUND);
    };
    if revision != version {
        return empty_asset(StatusCode::NOT_FOUND);
    }
    let mut bytes = Vec::with_capacity(len as usize);
    if Read::by_ref(&mut file)
        .take(MAX_ASSET_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 != len
        || bounded_file_info(&file) != Some((len, revision))
    {
        return empty_asset(StatusCode::NOT_FOUND);
    }
    let Some(mime) = asset_mime(&bytes) else {
        return empty_asset(StatusCode::NOT_FOUND);
    };
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .header("Cache-Control", "public, max-age=31536000, immutable")
        .header("X-Content-Type-Options", "nosniff")
        .header(
            "Content-Security-Policy",
            "default-src 'none'; sandbox; frame-ancestors 'none'; base-uri 'none'",
        )
        .body(bytes)
        .expect("static asset response headers")
}

pub(crate) fn handle_asset_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    use tauri::Manager as _;
    let Some(roots) = ctx
        .app_handle()
        .try_state::<Arc<AssetRoots>>()
        .map(|s| Arc::clone(s.inner()))
    else {
        responder.respond(empty_asset(StatusCode::NOT_FOUND));
        return;
    };
    tauri::async_runtime::spawn(async move {
        let permit = roots.readers.acquire().await;
        let response = match permit {
            Ok(permit) => {
                let request_roots = Arc::clone(&roots);
                let response = tauri::async_runtime::spawn_blocking(move || {
                    // Wry restores the local scheme before invoking handlers
                    // on WebView2, despite the browser's http:// URL.
                    serve_asset(&request_roots, &request)
                })
                .await;
                drop(permit);
                response.unwrap_or_else(|_| empty_asset(StatusCode::NOT_FOUND))
            }
            Err(_) => empty_asset(StatusCode::NOT_FOUND),
        };
        responder.respond(response);
    });
}

/// 仅当 `path` 严格位于 `allowed_dir` 内部且为有效图片文件时，编码为 `data:<mime>;base64,...` URI。
pub fn path_to_data_uri_in_dir(path: &Path, allowed_dir: &Path) -> Option<String> {
    use base64::Engine as _;
    let canon_dir = std::fs::canonicalize(allowed_dir).ok()?;
    let canon_path = std::fs::canonicalize(path).ok()?;
    if !canon_path.starts_with(&canon_dir) || !canon_path.is_file() {
        return None;
    }
    let bytes = std::fs::read(&canon_path).ok()?;
    if bytes.is_empty() || !is_valid_image(&bytes) {
        return None;
    }
    let mime = detect_image_mime(&bytes);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

/// Tauri Web 前端契约兼容的图标轮换结构（`url` 为 `data:` URI，空串表示回退占位）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TauriIconCycleResult {
    pub url: String,
    pub remote_url: String,
    pub level: i32,
    pub source: String,
    pub is_fallback: bool,
    pub total_levels: usize,
    pub is_cataloged: bool,
}

impl TauriIconCycleResult {
    pub fn from_core(core: CoreIconCycleResult, icons_dir: &Path) -> Self {
        let url = core
            .path
            .as_deref()
            .and_then(|p| path_to_data_uri_in_dir(p, icons_dir))
            .unwrap_or_default();
        Self {
            url,
            remote_url: core.remote_url,
            level: core.level,
            source: core.source,
            is_fallback: core.is_fallback,
            total_levels: core.total_levels,
            is_cataloged: core.is_cataloged,
        }
    }
}

/// 若字符串为位于 `icons_dir` 内的本地绝对文件路径，则转为 `data:` URI；
/// 远端 URL / 既有 `data:` URI / 空串 / 目录外路径原样保留（不越界读取磁盘）。
pub fn adapt_icon_str(icon: &mut String, icons_dir: &Path) {
    let trimmed = icon.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("data:")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        if let Some(uri) = path_to_data_uri_in_dir(path, icons_dir) {
            *icon = uri;
        }
    }
}

pub fn adapt_opt_icon(icon: &mut Option<String>, icons_dir: &Path) {
    if let Some(ref mut s) = icon {
        adapt_icon_str(s, icons_dir);
    }
}

pub fn adapt_summary(app: &mut AppSummary, icons_dir: &Path) {
    adapt_icon_str(&mut app.core.icon, icons_dir);
}

pub fn adapt_summaries(apps: &mut [AppSummary], icons_dir: &Path) {
    for app in apps {
        adapt_summary(app, icons_dir);
    }
}

pub fn adapt_detail(detail: &mut AppDetail, icons_dir: &Path) {
    adapt_icon_str(&mut detail.core.icon, icons_dir);
}

pub fn adapt_repo_card(card: &mut HydratedRepoCard, icons_dir: &Path) {
    adapt_summary(&mut card.summary, icons_dir);
}

pub fn adapt_feed_page(page: &mut FeedPage, icons_dir: &Path) {
    adapt_summaries(&mut page.items, icons_dir);
}

pub fn adapt_online_search(res: &mut OnlineSearchResult, icons_dir: &Path) {
    adapt_summaries(&mut res.rows, icons_dir);
}

pub fn adapt_starred_page(res: &mut StarredPageResult, icons_dir: &Path) {
    adapt_summaries(&mut res.rows, icons_dir);
}

pub fn adapt_featured_page(page: &mut FeaturedPage, icons_dir: &Path) {
    for pick in &mut page.hero {
        adapt_summary(&mut pick.app, icons_dir);
    }
    for shelf in &mut page.shelves {
        for pick in &mut shelf.items {
            adapt_summary(&mut pick.app, icons_dir);
        }
    }
}

pub fn adapt_similar_apps(res: &mut SimilarAppsResponse, icons_dir: &Path) {
    for item in &mut res.items {
        adapt_summary(&mut item.app, icons_dir);
    }
}

pub fn adapt_launchpad_feed(res: &mut LaunchpadFeedResponse, icons_dir: &Path) {
    for entry in &mut res.spotlight {
        adapt_summary(&mut entry.summary, icons_dir);
    }
    for entry in &mut res.items {
        adapt_summary(&mut entry.summary, icons_dir);
    }
}

pub fn adapt_recently_viewed(items: &mut [RecentlyViewedApp], icons_dir: &Path) {
    for item in items {
        adapt_summary(&mut item.summary, icons_dir);
    }
}

pub fn adapt_update_item(item: &mut UpdateItem, icons_dir: &Path) {
    adapt_opt_icon(&mut item.icon, icons_dir);
}

pub fn adapt_update_items(items: &mut [UpdateItem], icons_dir: &Path) {
    for item in items {
        adapt_update_item(item, icons_dir);
    }
}

pub fn confirmed_icon_to_string(icon: ConfirmedIcon, icons_dir: &Path) -> Option<String> {
    match icon {
        ConfirmedIcon::LocalPath(p) => path_to_data_uri_in_dir(&p, icons_dir),
        ConfirmedIcon::RemoteUrl(url) => Some(url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE,
    ];

    #[test]
    fn adapt_icon_str_encodes_inside_icons_dir_and_rejects_outside_paths() {
        let base =
            std::env::temp_dir().join(format!("yezi-icon-codec-test-{}", std::process::id()));
        let icons_dir = base.join("icons");
        let outside_dir = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&icons_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let inside_file = icons_dir.join("ok.png");
        let outside_file = outside_dir.join("secret.png");
        std::fs::write(&inside_file, MINIMAL_PNG).unwrap();
        std::fs::write(&outside_file, MINIMAL_PNG).unwrap();

        let mut inside_str = inside_file.to_string_lossy().into_owned();
        adapt_icon_str(&mut inside_str, &icons_dir);
        assert!(inside_str.starts_with("data:image/png;base64,"));

        let orig_outside = outside_file.to_string_lossy().into_owned();
        let mut outside_str = orig_outside.clone();
        adapt_icon_str(&mut outside_str, &icons_dir);
        assert_eq!(outside_str, orig_outside);

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod asset_protocol_tests {
    use super::*;
    use base64::Engine as _;

    fn png(second: bool) -> Vec<u8> {
        let data = if second {
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAAD0lEQVR4AQEEAPv/ANIAAAJ6ANPFru8lAAAAAElFTkSuQmCC"
        } else {
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAAD0lEQVR4AQEEAPv/AIAAAAGEAIFZbtZXAAAAAElFTkSuQmCC"
        };
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap()
    }

    struct Fixture {
        temp: tempfile::TempDir,
        icons: PathBuf,
        assets: PathBuf,
        roots: AssetRoots,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let data = temp.path().join("data");
            let cache = temp.path().join("cache");
            let icons = data.join("icons");
            let assets = cache.join("assets");
            std::fs::create_dir_all(&icons).unwrap();
            std::fs::create_dir_all(&assets).unwrap();
            let roots = AssetRoots::new(data, cache);
            Self {
                temp,
                icons,
                assets,
                roots,
            }
        }

        fn request(&self, url: &str) -> Response<Vec<u8>> {
            serve_asset(&self.roots, &Request::get(url).body(Vec::new()).unwrap())
        }

        fn url(&self, path: &Path, scope: AssetScope, origin: AssetOrigin) -> String {
            url_for_path(path, scope, &self.roots, origin).unwrap()
        }
    }

    #[test]
    fn round_trips_original_image_bytes_with_expected_webview_url_shapes() {
        let f = Fixture::new();
        let icon = f.icons.join("中文 Logo.png");
        let png = png(false);
        std::fs::write(&icon, &png).unwrap();
        let dir = f.assets.join("a0");
        std::fs::create_dir(&dir).unwrap();
        let cached = dir.join("badge.PNG");
        std::fs::write(&cached, &png).unwrap();
        for (label, origin, prefix) in [
            ("Linux", AssetOrigin::LocalScheme, "yezi-asset://localhost"),
            ("macOS", AssetOrigin::LocalScheme, "yezi-asset://localhost"),
            (
                "Windows",
                AssetOrigin::LocalhostHttp,
                "http://yezi-asset.localhost",
            ),
        ] {
            for (file, scope, suffix) in [
                (
                    &icon,
                    AssetScope::Icons,
                    "icons/%E4%B8%AD%E6%96%87%20Logo.png",
                ),
                (&cached, AssetScope::Cache, "cache/a0/badge.PNG"),
            ] {
                let url = f.url(file, scope, origin);
                assert!(
                    url.starts_with(&format!("{prefix}/{suffix}?v=")),
                    "{label}: {url}"
                );
                // Simulate Wry's incoming URI, apart from the address used by
                // the WebView. This is a routing unit test, not a native run.
                let handler_url =
                    url.replacen("http://yezi-asset.localhost/", "yezi-asset://localhost/", 1);
                let response = f.request(&handler_url);
                assert_eq!(response.status(), StatusCode::OK, "{label}");
                assert_eq!(response.headers()["Content-Type"], "image/png");
                assert_eq!(
                    response.headers()["Cache-Control"],
                    "public, max-age=31536000, immutable"
                );
                assert_eq!(response.headers()["X-Content-Type-Options"], "nosniff");
                assert_eq!(response.body(), &png);
            }
        }
        let runtime_encoded = path_to_asset_url(&icon, AssetScope::Icons, &f.roots).unwrap();
        assert_eq!(
            runtime_encoded,
            f.url(&icon, AssetScope::Icons, AssetOrigin::current())
        );
        assert!(path_to_asset_url(&icon, AssetScope::Cache, &f.roots).is_none());
        assert!(path_to_asset_url(&cached, AssetScope::Icons, &f.roots).is_none());
        assert!(path_to_asset_url(&f.assets, AssetScope::Cache, &f.roots).is_none());
    }

    #[test]
    fn same_length_atomic_replacement_invalidates_version_even_when_mtime_is_preserved() {
        let f = Fixture::new();
        let origin = AssetOrigin::LocalScheme;
        let icon = f.icons.join("rotate.png");
        let old = png(false);
        let next = png(true);
        assert_eq!(old.len(), next.len());
        assert_ne!(old, next);
        std::fs::write(&icon, &old).unwrap();
        let previous_time = icon.metadata().unwrap().modified().unwrap();
        let previous_url = f.url(&icon, AssetScope::Icons, origin);
        assert_eq!(f.request(&previous_url).body(), &old);

        let swap = f.icons.join("replacement.png");
        std::fs::write(&swap, &next).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&swap)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(previous_time))
            .unwrap();
        std::fs::rename(swap, &icon).unwrap();
        assert_eq!(icon.metadata().unwrap().modified().unwrap(), previous_time);
        let next_url = f.url(&icon, AssetScope::Icons, origin);
        assert_ne!(next_url, previous_url);
        let old_response = f.request(&previous_url);
        assert_eq!(old_response.status(), StatusCode::NOT_FOUND);
        assert!(old_response.body().is_empty());
        assert_eq!(f.request(&next_url).body(), &next);
    }

    #[test]
    fn rejects_unrecognized_or_ambiguous_requests_without_returning_bytes() {
        let f = Fixture::new();
        for path in [
            "/unknown/pic.png",
            "/icons/../pic.png",
            "/icons//pic.png",
            "/icons/%2E%2E/pic.png",
            "/icons/%2Fpic.png",
            "/icons/%5Cpic.png",
            "/icons/%252E%252E/pic.png",
            "/icons/a%3Ab.png",
            "/icons/a%00b.png",
            "/icons/NUL.png",
        ] {
            let url = format!("yezi-asset://localhost{path}?v=0000000000000000");
            let response = f.request(&url);
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
            assert!(response.body().is_empty());
        }
        for url in [
            "yezi-asset://example.invalid/icons/absent.png?v=0000000000000000",
            "yezi-asset://localhost/icons/absent.png",
            "yezi-asset://localhost/icons/absent.png?v=garbage",
        ] {
            assert_eq!(f.request(url).status(), StatusCode::FORBIDDEN);
        }
        assert_eq!(
            serve_asset(
                &f.roots,
                &Request::post("yezi-asset://localhost/icons/absent.png?v=0000000000000000")
                    .body(Vec::new())
                    .unwrap(),
            )
            .status(),
            StatusCode::FORBIDDEN,
        );
    }

    #[test]
    fn only_bounded_images_and_static_svg_are_served() {
        let f = Fixture::new();
        let origin = AssetOrigin::LocalScheme;
        for (name, body) in [
            ("notes.txt", &b"plain text"[..]),
            ("not-an-image.png", &b"<html><p>ordinary HTML</p></html>"[..]),
            ("unsupported.svg", &br#"<svg xmlns="http://www.w3.org/2000/svg"><foreignObject><p>plain markup</p></foreignObject></svg>"#[..]),
            ("external-reference.svg", &br#"<svg xmlns="http://www.w3.org/2000/svg"><use href="/another.svg"/></svg>"#[..]),
        ] {
            let path = f.icons.join(name);
            std::fs::write(&path, body).unwrap();
            let response = f.request(&f.url(&path, AssetScope::Icons, origin));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{name}");
            assert!(response.body().is_empty());
        }
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" role="img" viewBox="0 0 24 24"><title>Fixture</title><path fill="currentColor" d="M0 0 h24 v24 z"/></svg>"#;
        let file = f.icons.join("a.svg");
        std::fs::write(&file, svg).unwrap();
        let response = f.request(&f.url(&file, AssetScope::Icons, origin));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["Content-Type"], "image/svg+xml");
        assert!(response.headers()["Content-Security-Policy"]
            .to_str()
            .unwrap()
            .contains("sandbox"));
        assert_eq!(response.body(), svg);
        let oversized = f.icons.join("big.png");
        let mut file = std::fs::File::create(&oversized).unwrap();
        std::io::Write::write_all(&mut file, &png(false)).unwrap();
        file.set_len(MAX_ASSET_BYTES + 1).unwrap();
        assert!(path_to_asset_url(&oversized, AssetScope::Icons, &f.roots).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_and_out_of_scope_hard_link_even_after_file_replacement() {
        let f = Fixture::new();
        let origin = AssetOrigin::LocalScheme;
        let outside = f.temp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let image = outside.join("separate.png");
        std::fs::write(&image, png(true)).unwrap();
        let served = f.icons.join("rotating.png");
        std::fs::write(&served, png(false)).unwrap();
        let old_url = f.url(&served, AssetScope::Icons, origin);
        std::fs::remove_file(&served).unwrap();
        std::os::unix::fs::symlink(&image, &served).unwrap();
        assert!(path_to_asset_url(&served, AssetScope::Icons, &f.roots).is_none());
        assert_eq!(f.request(&old_url).status(), StatusCode::NOT_FOUND);

        std::os::unix::fs::symlink(&outside, f.icons.join("linked-dir")).unwrap();
        assert!(path_to_asset_url(
            &f.icons.join("linked-dir/separate.png"),
            AssetScope::Icons,
            &f.roots
        )
        .is_none());
        let link = f.icons.join("hard.png");
        std::fs::hard_link(&image, &link).unwrap();
        assert!(path_to_asset_url(&link, AssetScope::Icons, &f.roots).is_none());
    }

    #[test]
    fn csp_adds_only_the_scoped_image_origins() {
        let cfg: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = cfg["app"]["security"]["csp"].as_str().unwrap();
        let mut directives = csp.split(';').map(str::split_ascii_whitespace);
        let imgs: Vec<_> = directives
            .by_ref()
            .find(|rule| rule.clone().next() == Some("img-src"))
            .unwrap()
            .skip(1)
            .collect();
        assert!(imgs.contains(&"data:"));
        assert!(imgs.contains(&"yezi-asset:"));
        assert!(imgs.contains(&"http://yezi-asset.localhost"));
        assert!(!imgs
            .iter()
            .any(|src| ["http:", "https:", "*"].contains(src)));
        assert!(!directives
            .flatten()
            .any(|src| src == "yezi-asset:" || src == "http://yezi-asset.localhost"));
    }

    #[test]
    fn missing_roots_are_initialized_lazily_without_granting_the_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let cache = tmp.path().join("cache");
        let roots = AssetRoots::new(data.clone(), cache);
        let good = data.join("icons/good.png");
        assert!(path_to_asset_url(&good, AssetScope::Icons, &roots).is_none());
        std::fs::create_dir_all(good.parent().unwrap()).unwrap();
        std::fs::write(&good, png(false)).unwrap();
        let outside = data.join("other.png");
        std::fs::write(&outside, png(false)).unwrap();
        assert!(path_to_asset_url(&good, AssetScope::Icons, &roots).is_some());
        assert!(path_to_asset_url(&outside, AssetScope::Icons, &roots).is_none());
    }
}

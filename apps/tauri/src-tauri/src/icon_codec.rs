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
use yezi_core::models::{
    AppDetail, AppSummary, HydratedRepoCard, SharedUpdateItem, StarredPageResult,
};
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

// Admission is a compiled release decision, never a setting, URL parameter, or IPC input.
const VERIFIED_WEBVIEWS: &[(&str, &str)] = &[];

pub(crate) struct AssetRoots {
    icons: AssetRoot,
    cache: AssetRoot,
    readers: tokio::sync::Semaphore,
    verified_webview: bool,
}

impl AssetRoots {
    pub(crate) fn new(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let roots = Self {
            icons: AssetRoot::new(data_dir, "icons"),
            // Body, README and other unrelated cache entries are not assets.
            cache: AssetRoot::new(cache_dir, "assets"),
            readers: tokio::sync::Semaphore::new(8),
            verified_webview: VERIFIED_WEBVIEWS
                .contains(&(std::env::consts::OS, std::env::consts::ARCH)),
        };
        let _ = roots.icons.get();
        let _ = roots.cache.get();
        roots
    }

    #[cfg(test)]
    pub(crate) fn activate_verified_fixture(&mut self) {
        self.verified_webview = true;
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

/// Build a versioned display handle without reading or transferring the file body.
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

/// The only presenter used by IPC and events. Legacy display remains the release
/// default until each target's native WebView passes the protocol acceptance.
#[derive(Clone)]
pub(crate) struct AssetPresenter {
    roots: Option<Arc<AssetRoots>>,
    icons_dir: PathBuf,
    cache_dir: PathBuf,
}

impl AssetPresenter {
    pub(crate) fn for_app<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        rt: &yezi_core::runtime::CoreRuntime,
    ) -> Self {
        use tauri::Manager as _;
        Self {
            roots: app
                .try_state::<Arc<AssetRoots>>()
                .map(|state| Arc::clone(state.inner())),
            icons_dir: rt.icons().icons_dir(),
            cache_dir: rt.icons().cache_dir(),
        }
    }

    pub(crate) fn uses_protocol(&self) -> bool {
        self.roots
            .as_ref()
            .is_some_and(|roots| roots.verified_webview)
    }

    pub(crate) fn protocol_url(&self, path: &Path, scope: AssetScope) -> Option<String> {
        let roots = self.roots.as_ref().filter(|roots| roots.verified_webview)?;
        path_to_asset_url(path, scope, roots)
    }

    pub(crate) fn present(&self, path: &Path, scope: AssetScope) -> Option<String> {
        self.protocol_url(path, scope).or_else(|| {
            // Dynamic badges and older out-of-protocol cache entries retain the
            // existing bounded-root display path on any platform.
            let root = match scope {
                AssetScope::Icons => &self.icons_dir,
                AssetScope::Cache => &self.cache_dir,
            };
            path_to_data_uri_in_dir(path, root)
        })
    }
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
    pub(crate) fn from_core(core: CoreIconCycleResult, presenter: &AssetPresenter) -> Self {
        let url = core
            .path
            .as_deref()
            .and_then(|p| presenter.present(p, AssetScope::Icons))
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
pub(crate) fn adapt_icon_str(icon: &mut String, presenter: &AssetPresenter) {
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
        if let Some(uri) = presenter.present(path, AssetScope::Icons) {
            *icon = uri;
        } else if presenter.uses_protocol() {
            // An unpresentable filesystem path is not a WebView display value.
            icon.clear();
        }
    }
}

pub(crate) fn adapt_summary(app: &mut AppSummary, presenter: &AssetPresenter) {
    adapt_icon_str(&mut app.core.icon, presenter);
}

pub(crate) fn adapt_summaries(apps: &mut [AppSummary], presenter: &AssetPresenter) {
    for app in apps {
        adapt_summary(app, presenter);
    }
}

pub(crate) fn adapt_detail(detail: &mut AppDetail, presenter: &AssetPresenter) {
    adapt_icon_str(&mut detail.core.icon, presenter);
}

pub(crate) fn adapt_repo_card(card: &mut HydratedRepoCard, presenter: &AssetPresenter) {
    adapt_summary(&mut card.summary, presenter);
}

pub(crate) fn adapt_feed_page(page: &mut FeedPage, presenter: &AssetPresenter) {
    adapt_summaries(&mut page.items, presenter);
}

pub(crate) fn adapt_online_search(res: &mut OnlineSearchResult, presenter: &AssetPresenter) {
    adapt_summaries(&mut res.rows, presenter);
}

pub(crate) fn adapt_starred_page(res: &mut StarredPageResult, presenter: &AssetPresenter) {
    adapt_summaries(&mut res.rows, presenter);
}

pub(crate) fn adapt_featured_page(page: &mut FeaturedPage, presenter: &AssetPresenter) {
    for pick in &mut page.hero {
        adapt_summary(&mut pick.app, presenter);
    }
    for shelf in &mut page.shelves {
        for pick in &mut shelf.items {
            adapt_summary(&mut pick.app, presenter);
        }
    }
}

pub(crate) fn adapt_similar_apps(res: &mut SimilarAppsResponse, presenter: &AssetPresenter) {
    for item in &mut res.items {
        adapt_summary(&mut item.app, presenter);
    }
}

pub(crate) fn adapt_launchpad_feed(res: &mut LaunchpadFeedResponse, presenter: &AssetPresenter) {
    for entry in &mut res.spotlight {
        adapt_summary(&mut entry.summary, presenter);
    }
    for entry in &mut res.items {
        adapt_summary(&mut entry.summary, presenter);
    }
}

pub(crate) fn adapt_recently_viewed(items: &mut [RecentlyViewedApp], presenter: &AssetPresenter) {
    for item in items {
        adapt_summary(&mut item.summary, presenter);
    }
}

/// 只把本地路径交给阻塞池。任务失败时原始快照仍在调用方。
pub(crate) async fn adapt_update_icons(
    items: &mut [SharedUpdateItem],
    presenter: &AssetPresenter,
) -> yezi_core::AppResult<()> {
    let mut paths: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let icon = item.icon.as_ref()?;
            Path::new(icon.trim())
                .is_absolute()
                .then(|| (index, icon.clone()))
        })
        .collect();
    if paths.is_empty() {
        return Ok(());
    }
    let presenter = presenter.clone();
    let encoded = tokio::task::spawn_blocking(move || {
        for (_, icon) in &mut paths {
            adapt_icon_str(icon, &presenter);
        }
        paths
    })
    .await
    .map_err(|err| yezi_core::AppError::new(err.to_string()))?;
    for (index, icon) in encoded {
        let item = &mut items[index];
        if item.icon.as_ref() != Some(&icon) {
            Arc::make_mut(item).icon = Some(icon);
        }
    }
    Ok(())
}

pub(crate) fn confirmed_icon_to_string(
    icon: ConfirmedIcon,
    presenter: &AssetPresenter,
) -> Option<String> {
    match icon {
        ConfirmedIcon::LocalPath(p) => presenter.present(&p, AssetScope::Icons),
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
        let presenter = AssetPresenter {
            roots: None,
            icons_dir: icons_dir.clone(),
            cache_dir: outside_dir.clone(),
        };
        adapt_icon_str(&mut inside_str, &presenter);
        assert!(inside_str.starts_with("data:image/png;base64,"));

        let orig_outside = outside_file.to_string_lossy().into_owned();
        let mut outside_str = orig_outside.clone();
        adapt_icon_str(&mut outside_str, &presenter);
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
    fn rejects_images_outside_both_asset_roots() {
        let f = Fixture::new();
        let outside = f.temp.path().join("outside.png");
        std::fs::write(&outside, png(false)).unwrap();
        for scope in [AssetScope::Icons, AssetScope::Cache] {
            assert!(path_to_asset_url(&outside, scope, &f.roots).is_none());
        }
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

#[cfg(test)]
mod asset_search_ipc_tests {
    use super::*;
    use base64::Engine as _;
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::{ipc::InvokeResponseBody, WebviewWindowBuilder};
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

    const IMAGE_TEXT: usize = 48 * 1024;

    fn asset_image(index: usize) -> Vec<u8> {
        let mut asset = base64::engine::general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAAD0lEQVR4AQEEAPv/AIAAAAGEAIFZbtZXAAAAAElFTkSuQmCC")
            .unwrap();
        let iend = asset.split_off(asset.len() - 12);
        let mut text = format!("Comment\0fixture-{index:04} ").into_bytes();
        text.resize(IMAGE_TEXT, b'x');
        asset.extend_from_slice(&(text.len() as u32).to_be_bytes());
        let start = asset.len();
        asset.extend_from_slice(b"tEXt");
        asset.extend_from_slice(&text);
        let mut crc = !0u32;
        for byte in &asset[start..] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        asset.extend_from_slice(&(!crc).to_be_bytes());
        asset.extend_from_slice(&iend);
        asset
    }

    /// Catalog search projects remote catalog metadata by design. Measure that
    /// real response separately from the actual confirmed icon IPC that reads
    /// disk-backed icons for the same bundled IDs.
    #[test]
    fn search_apps_empty_actual_ipc_response_body() {
        let fixture = tempfile::tempdir().unwrap();
        let data = fixture.path().join("data");
        let cache = fixture.path().join("cache");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut opts = BootstrapOptions::new(rt.handle().clone());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.data_dir = Some(data.clone());
        opts.cache_dir = Some(cache.clone());
        let core = rt.block_on(async { CoreRuntime::bootstrap(opts).unwrap() });
        let icons = core.icons().icons_dir();
        std::fs::create_dir_all(&icons).unwrap();
        let bundled = core.state.catalog.search_local_catalog("");
        let expected_rows = serde_json::from_str::<Vec<serde::de::IgnoredAny>>(
            yezi_core::config::embedded_catalog_json(),
        )
        .unwrap()
        .len();
        assert!(expected_rows > 0);
        assert_eq!(bundled.len(), expected_rows);
        let ids = bundled
            .iter()
            .map(|row| row.core.id.clone())
            .collect::<Vec<_>>();
        let cycles = bundled
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let filename = format!("icon-{i:04}.png");
                let remote = row.core.icon.trim();
                let remote = if remote.is_empty() {
                    format!("https://example.invalid/{filename}")
                } else {
                    remote.to_owned()
                };
                std::fs::write(icons.join(&filename), asset_image(i)).unwrap();
                yezi_core::db::AppIconCycle {
                    app_id: row.core.id.clone(),
                    owner: row.core.owner.clone(),
                    repo: row.core.repo.clone(),
                    level: 1,
                    is_cataloged: true,
                    l1_url: remote.clone(),
                    selected_url: remote,
                    cache_file: filename,
                    updated_at: 1_700_000_000,
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>();
        core.state
            .db()
            .unwrap()
            .upsert_icon_cycles_batch(&cycles)
            .unwrap();

        let invoke = |verified| {
            let mut roots = AssetRoots::new(data.clone(), cache.clone());
            assert!(
                !roots.verified_webview,
                "fixture must cover shipped compatibility policy"
            );
            if verified {
                roots.activate_verified_fixture();
            }
            let app = mock_builder()
                .manage(core.clone())
                .manage(Arc::new(roots))
                .invoke_handler(tauri::generate_handler![
                    crate::commands::search_apps,
                    crate::commands::get_confirmed_icons_batch
                ])
                .build(mock_context(noop_assets()))
                .unwrap();
            let window = WebviewWindowBuilder::new(&app, "main", Default::default())
                .build()
                .unwrap();
            let read = |cmd: &str, args| match get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: window.url().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(args),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .unwrap()
            {
                InvokeResponseBody::Json(body) => body,
                InvokeResponseBody::Raw(_) => panic!("expected exact JSON IPC body"),
            };
            (
                read("search_apps", serde_json::json!({"query": ""})),
                read("get_confirmed_icons_batch", serde_json::json!({"ids": ids})),
            )
        };

        let legacy = invoke(false);
        let candidate = invoke(true);
        assert_eq!(
            legacy.0, candidate.0,
            "the real search command doesn't hydrate local icon paths"
        );
        let rows: Vec<serde_json::Value> = serde_json::from_str(&legacy.0).unwrap();
        assert_eq!(rows.len(), expected_rows);
        assert!(rows.iter().all(|row| {
            let value = row["icon"].as_str().unwrap();
            value.is_empty() || value.starts_with("http://") || value.starts_with("https://")
        }));
        let old: Vec<String> = serde_json::from_str(&legacy.1).unwrap();
        let new: Vec<String> = serde_json::from_str(&candidate.1).unwrap();
        assert_eq!(old.len(), expected_rows);
        assert_eq!(new.len(), expected_rows);
        let expected_origin = if cfg!(windows) {
            "http://yezi-asset.localhost/"
        } else {
            "yezi-asset://localhost/"
        };
        for (i, (a, b)) in old.iter().zip(&new).enumerate() {
            let encoded = a.strip_prefix("data:image/png;base64,").unwrap();
            assert_eq!(
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .unwrap(),
                asset_image(i)
            );
            assert!(b.starts_with(&format!("{expected_origin}icons/icon-{i:04}.png?v=")));
        }
        assert!(candidate.1.len() * 10 < legacy.1.len());
        println!("ASSET_IPC rows={} search_legacy_bytes={} search_protocol_bytes={} icons_legacy_bytes={} icons_protocol_bytes={}",
            expected_rows, legacy.0.len(), candidate.0.len(), legacy.1.len(), candidate.1.len());
        if let Some(path) = std::env::var_os("YEZI_ASSET_IPC_FIXTURE_OUT") {
            let path = PathBuf::from(path);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("search-legacy.json"), legacy.0).unwrap();
            std::fs::write(path.join("search-protocol.json"), candidate.0).unwrap();
            std::fs::write(path.join("legacy.json"), legacy.1).unwrap();
            std::fs::write(path.join("protocol.json"), candidate.1).unwrap();
        }
    }
}

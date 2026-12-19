//! 图标探测原语：SimpleIcons 品牌库与 Git Trees 全库评分，负责查找 URL 并校验字节。

use reqwest::header::HeaderMap;
use serde::Deserialize;
use yezi_net::executor::{send, success_body, BodyMode};

/// 探测命中结果（SimpleIcons CDN 或 `raw.githubusercontent.com` URL）。
#[derive(Clone)]
pub(crate) struct ProbedIcon {
    pub url: String,
    pub source: &'static str,
}

/// 由仓库名派生 Simple Icons slug 候选（小写去分隔符优先，保留原样其次）。
pub(crate) fn derive_slugs(repo: &str) -> Vec<String> {
    let lower = repo.trim().to_lowercase();
    let stripped: String = lower
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    // 纯符号名无法派生有效 slug。
    if stripped.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(2);
    if !stripped.is_empty() {
        out.push(stripped);
    }
    if !lower.is_empty() && lower != out.first().map(String::as_str).unwrap_or("") {
        out.push(lower);
    }
    out
}

pub(crate) use yezi_model::icon_meta::is_readme_body_image;

/// 启发式评分仓库文件是否为应用主图标（非 png/svg/ico 返回 -100，正分才采用）。
pub(crate) fn score_candidate(file_path: &str, size: Option<u64>, repo: &str) -> i32 {
    let lower = file_path.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    if ext != "png" && ext != "svg" && ext != "ico" {
        return -100;
    }
    if lower.contains("node_modules/")
        || lower.contains("vendor/")
        || lower.contains("tests/")
        || lower.contains("test/")
        || lower.contains(".github/")
        || lower.contains("dist/")
        || lower.contains("target/")
        || lower.contains("ui-lightness")
        || lower.contains("jquery")
    {
        return -100;
    }
    if is_readme_body_image(file_path) {
        return -50;
    }
    if lower.contains("aprilfools") || lower.contains("xmas") || lower.contains("christmas") {
        return -30;
    }
    // 排除 Git LFS 指针文本文件（~130 字节）。
    if size.is_some_and(|s| s < MIN_IMAGE_BYTES as u64) {
        return -100;
    }

    let mut score = 0i32;
    let filename = lower.rsplit('/').next().unwrap_or(&lower);
    let clean_repo: String = repo
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();

    // 1. 文件名核心匹配。
    if [
        "icon.png",
        "app-icon.png",
        "app_icon.png",
        "logo.png",
        "applogo.png",
    ]
    .contains(&filename)
    {
        score += 100;
    } else if ["icon.svg", "logo.svg", "app-icon.svg", "app_icon.svg"].contains(&filename) {
        score += 95;
    } else if !clean_repo.is_empty()
        && (filename == format!("{clean_repo}.png") || filename == format!("{clean_repo}.svg"))
    {
        score += 90;
    } else if ["icon.ico", "app.ico", "logo.ico", "7ziplogo.ico"].contains(&filename) {
        score += 70;
    } else if filename.contains("icon") || filename.contains("logo") {
        score += 50;
    }

    // 压低单色/线框 UI 字形分数，避免误选为应用主图标。
    if lower.contains("monochrome") || lower.contains("symbolic") {
        score -= 40;
    }
    if filename.contains("-line") {
        score -= 30;
    }

    if lower.contains("512")
        || lower.contains("large")
        || lower.contains("hi-res")
        || lower.contains("hires")
        || lower.contains("1024")
    {
        score += 40;
    } else if lower.contains("256") {
        score += 30;
    } else if lower.contains("128") {
        score += 20;
    } else if lower.contains("64") {
        score += 10;
    } else if lower.contains("32") {
        score += 5;
    } else if lower.contains("16") {
        score -= 20;
    }

    if lower.starts_with("res/")
        || lower.starts_with("assets/")
        || lower.starts_with("resources/")
        || lower.starts_with("media/")
        || lower.starts_with("public/")
    {
        score += 25;
    }
    if lower.contains("/app/")
        || lower.contains("/icon/")
        || lower.contains("/icons/")
        || lower.contains("src-tauri/icons")
    {
        score += 20;
    }
    if lower.contains("desktop")
        || lower.contains("packaging")
        || lower.contains("gtk/icons")
        || lower.contains("extra/logo")
    {
        score += 15;
    }

    score
}

fn raw_url(owner: &str, repo: &str, branch: &str, file_path: &str) -> String {
    // branch 整体编码以保留含 `/` 的分支名，file_path 按段编码以保留路径分隔符。
    let encoded_path = file_path
        .trim_start_matches('/')
        .split('/')
        .map(urlencoding::encode)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "https://raw.githubusercontent.com/{}/{}/{}/{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch),
        encoded_path
    )
}

/// 首包验图上限：Range 首 32KB，避免全量下载大图。
const PROBE_RANGE_BYTES: usize = 32 * 1024;
/// 最小合法图片字节（评分里的 300 同源）。
const MIN_IMAGE_BYTES: usize = 300;

fn content_type_is_image(ctype: &str) -> bool {
    ctype.starts_with("image/") || ctype.contains("octet-stream") || ctype.contains("svg")
}

/// 头部预检：content-type 为图 + 声明长度（若有）≥300B。
/// HEAD / Range / 全量 GET 三处复用，避免分散的 `content_type_is_image + 300` 判断。
fn headers_hit(ctype: &str, len_opt: Option<usize>) -> bool {
    content_type_is_image(ctype) && len_opt.is_none_or(|n| n >= MIN_IMAGE_BYTES)
}

/// 首包 magic 校验：二进制头（png/jpeg/gif/ico/webp/bmp）或 svg 文本头。
/// 未知类型回退为“首包非空即过”，最终仍由 content-type + 长度兜底。
fn magic_is_image(chunk: &[u8], ctype: &str) -> bool {
    if chunk.starts_with(&[0x89, b'P', b'N', b'G']) {
        return true;
    }
    if chunk.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return true;
    }
    if chunk.starts_with(b"GIF8") {
        return true;
    }
    if chunk.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return true;
    }
    if chunk.starts_with(b"BM") {
        return true;
    }
    if chunk.len() >= 12 && chunk.starts_with(b"RIFF") && chunk[8..12.min(chunk.len())] == *b"WEBP"
    {
        return true;
    }
    // SVG 是文本：首包内找 `<svg` / `<?xml`（大小写不敏感）。
    let head = String::from_utf8_lossy(&chunk[..chunk.len().min(1024)]).to_lowercase();
    if head.contains("<svg") || head.contains("<?xml") {
        return true;
    }
    // octet-stream 无明确类型时，有可识别二进制头才算过；否则按 ctype 放行
    //（CDN 不返回标准 magic 时走此路，长度阈值仍卡掉 LFS 指针等小文件）。
    !ctype.contains("octet-stream")
}

/// 确定性 HTTP 不存在状态码（404/410），收到后立即短路避免后续 Range/全量请求放大。
pub(crate) fn is_terminal_http_miss(status: reqwest::StatusCode) -> bool {
    matches!(
        status,
        reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::GONE
    )
}

enum RangeProbeOutcome {
    Verified(Option<(usize, String)>),
    NeedFallback,
}

/// 校验远程 URL 是否为有效图片（≥300B），依次尝试 HEAD、Range 首 32KB、全量 GET。
async fn verify_image(
    client: &reqwest::Client,
    url: &str,
    timeout: std::time::Duration,
) -> Option<(usize, String)> {
    tokio::time::timeout(timeout, verify_image_inner(client, url))
        .await
        .ok()
        .flatten()
}

async fn verify_image_inner(client: &reqwest::Client, url: &str) -> Option<(usize, String)> {
    if let Ok(head_res) = client
        .head(url)
        .header("User-Agent", crate::forge::http::BROWSER_UA_VALUE)
        .send()
        .await
    {
        if is_terminal_http_miss(head_res.status()) {
            return None;
        }
        if head_res.status().is_success() {
            let ctype = head_res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let len = head_res
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<usize>().ok());
            if !headers_hit(&ctype, len) {
                return None;
            }
            if let Some(len) = len {
                match fetch_range_head(client, url).await {
                    RangeProbeOutcome::Verified(hit) => return hit,
                    RangeProbeOutcome::NeedFallback => {
                        return Some((len, ctype));
                    }
                }
            }
            if let RangeProbeOutcome::Verified(hit) = fetch_range_head(client, url).await {
                return hit;
            }
        } else {
            if let RangeProbeOutcome::Verified(hit) = fetch_range_head(client, url).await {
                return hit;
            }
        }
    } else {
        if let RangeProbeOutcome::Verified(hit) = fetch_range_head(client, url).await {
            return hit;
        }
    }
    let resp = send(
        client
            .get(url)
            .header("User-Agent", crate::forge::http::BROWSER_UA_VALUE),
        yezi_net::client_registry::api_request_timeout(),
        5 * 1024 * 1024,
        success_body,
    )
    .await
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !headers_hit(&ctype, None) {
        return None;
    }
    let bytes = &resp.body;
    if bytes.len() < MIN_IMAGE_BYTES {
        return None;
    }
    if !magic_is_image(&bytes[..bytes.len().min(1024)], &ctype) {
        return None;
    }
    Some((bytes.len(), ctype))
}

/// 投稿预检自定义图标 Range 拉取上限（64 KiB）。
pub(crate) const PREFLIGHT_ICON_RANGE_CAP: usize = 64 * 1024;

fn parse_total_len_headers(headers: &HeaderMap) -> Option<usize> {
    headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.rsplit('/').next())
        .and_then(|s| s.parse::<usize>().ok())
        .or_else(|| {
            headers
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<usize>().ok())
        })
}

/// Range 请求拉取首 32KB 验证 content-type 与魔数；服务端忽略 Range 返回全量时仅取首块截断。
async fn fetch_range_head(client: &reqwest::Client, url: &str) -> RangeProbeOutcome {
    let request = client
        .get(url)
        .header("User-Agent", crate::forge::http::BROWSER_UA_VALUE)
        .header(
            reqwest::header::RANGE,
            format!("bytes=0-{}", PROBE_RANGE_BYTES - 1),
        );
    let Ok(resp) = send(
        request,
        yezi_net::client_registry::api_request_timeout(),
        PROBE_RANGE_BYTES,
        |resp| {
            if resp.status().is_success() {
                BodyMode::PrefixUntil(|bytes| bytes.len() >= MIN_IMAGE_BYTES)
            } else {
                BodyMode::Skip
            }
        },
    )
    .await
    else {
        return RangeProbeOutcome::NeedFallback;
    };
    let status = resp.status();
    if is_terminal_http_miss(status) {
        return RangeProbeOutcome::Verified(None);
    }
    if !(status.is_success() || status.as_u16() == 206) {
        return RangeProbeOutcome::NeedFallback;
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    // content-range 声明的总长度可直接用于“≥300B”判定，避免读 body；
    // 服务器忽略 Range 回 200 时退到 content-length，同样免 body 预检。
    let total_len = parse_total_len_headers(resp.headers());
    if !headers_hit(&ctype, total_len) {
        return RangeProbeOutcome::Verified(None);
    }
    let first = &resp.body;
    if first.is_empty() {
        return RangeProbeOutcome::NeedFallback;
    }
    if first.len() < MIN_IMAGE_BYTES && total_len.is_none_or(|n| n < MIN_IMAGE_BYTES) {
        return RangeProbeOutcome::Verified(None);
    }
    let head = &first[..first.len().min(1024)];
    // `magic_is_image` 内已含 octet-stream 严格分支：明确 image/* 无已知 magic 时放行
    //（如渐进式 jpeg 变体）。
    if !magic_is_image(head, &ctype) {
        return RangeProbeOutcome::Verified(None);
    }
    // 返回服务端声明的总长度（若有），否则返回已下载的首包长度，保证 ≥300。
    let reported = total_len.unwrap_or(first.len()).max(first.len());
    RangeProbeOutcome::Verified(Some((reported, ctype)))
}

/// D8 首包验图（token-less 图标池）：校验扩展名、HEAD 预检（404/410 短路 + Content-Type/长度），
/// 再发 `Range: bytes=0-65535` 读取至多 64 KiB，校验长度 ≥300B 与图片魔数。
pub(crate) async fn verify_custom_icon_d8(client: &reqwest::Client, url: &str) -> bool {
    if !crate::icons::url_ext_allowed(url) {
        return false;
    }
    let timeout = crate::config::api_timeout_capped(std::time::Duration::from_secs(8));
    if let Ok(head_res) = client
        .head(url)
        .headers(crate::forge::http::icon_headers())
        .timeout(timeout)
        .send()
        .await
    {
        if is_terminal_http_miss(head_res.status()) {
            return false;
        }
        if head_res.status().is_success() {
            if let Some(len) = head_res
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<usize>().ok())
            {
                if len < MIN_IMAGE_BYTES {
                    return false;
                }
            }
            let ctype = head_res
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .unwrap_or("");
            if !ctype.is_empty() && !content_type_is_image(ctype) {
                return false;
            }
        }
    }

    let request = client
        .get(url)
        .headers(crate::forge::http::icon_headers())
        .header(
            reqwest::header::RANGE,
            format!("bytes=0-{}", PREFLIGHT_ICON_RANGE_CAP - 1),
        );
    let Ok(resp) = send(request, timeout, PREFLIGHT_ICON_RANGE_CAP, |resp| {
        if resp.status().is_success() {
            BodyMode::PrefixUntil(|head| {
                head.len() >= MIN_IMAGE_BYTES && crate::icons::sniff_image_mime(head).is_some()
            })
        } else {
            BodyMode::Skip
        }
    })
    .await
    else {
        return false;
    };
    let status = resp.status();
    if !(status.is_success() || status.as_u16() == 206) {
        return false;
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or("");
    if !ctype.is_empty() && !content_type_is_image(ctype) {
        return false;
    }
    if parse_total_len_headers(resp.headers()).is_some_and(|n| n < MIN_IMAGE_BYTES) {
        return false;
    }

    resp.body.len() >= MIN_IMAGE_BYTES && crate::icons::sniff_image_mime(&resp.body).is_some()
}

#[derive(Debug, Deserialize)]
struct GitTree {
    tree: Vec<GitTreeNode>,
}

#[derive(Debug, Deserialize)]
struct GitTreeNode {
    path: Option<String>,
    #[serde(rename = "type")]
    node_type: Option<String>,
    size: Option<u64>,
}

/// 快路径 SimpleIcons 单 slug 最多 1500ms，包含回退与读响应体。
pub(crate) fn simple_icon_timeout() -> std::time::Duration {
    crate::config::api_timeout_capped(std::time::Duration::from_millis(1500))
}

fn branch_probe_timeout() -> std::time::Duration {
    crate::config::api_timeout_capped(std::time::Duration::from_secs(5))
}

/// 慢路径 Git Trees 超时（未配置回退 12s）。
fn trees_timeout() -> std::time::Duration {
    crate::config::api_timeout_or(std::time::Duration::from_secs(12))
}

const MAX_KNOWN_DEFAULT_BRANCHES: usize = 512;

pub(crate) fn remember_repo_default_branch(
    owner: &str,
    repo: &str,
    branch: &str,
    token: Option<&str>,
) {
    let Some(context) = crate::CatalogContext::scoped() else {
        return;
    };
    let scope = crate::request_scope::CredentialKey::current(token);
    if !scope.is_current() {
        return;
    }
    let branch = branch.trim();
    let id = crate::forge::canonical_app_id_from_parts(owner, repo);
    if branch.is_empty() || id.is_empty() || id == "/" {
        return;
    }
    let key = (scope, id);
    let mut map = context
        .probe_branches
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_KNOWN_DEFAULT_BRANCHES && !map.contains_key(&key) {
        if let Some(first) = map.keys().next().cloned() {
            map.remove(&first);
        }
    }
    map.insert(key, branch.to_owned());
}

fn known_repo_default_branch(owner: &str, repo: &str, token: Option<&str>) -> Option<String> {
    let context = crate::CatalogContext::scoped()?;
    let key = (
        crate::request_scope::CredentialKey::current(token),
        crate::forge::canonical_app_id_from_parts(owner, repo),
    );
    let map = context.probe_branches.lock().ok()?;
    map.get(&key).cloned()
}

/// 归一化探测分支列表，缺失或为空时回退 `["HEAD"]`。
pub(crate) fn normalize_probe_branches(default_branch: Option<&str>) -> Vec<String> {
    if let Some(b) = default_branch.map(str::trim).filter(|s| !s.is_empty()) {
        vec![b.to_string()]
    } else {
        vec!["HEAD".to_string()]
    }
}

/// 解析仓库默认分支供 L3 探测使用，优先复用内存缓存，未命中时查询仓库 API。
pub(crate) async fn resolve_probe_branches(
    client: &reqwest::Client,
    headers: &HeaderMap,
    owner: &str,
    repo: &str,
) -> Vec<String> {
    struct IconBranch;
    let Some(signals) = crate::RuntimeSignals::scoped() else {
        return resolve_probe_branches_once(client, headers, owner, repo).await;
    };
    let scope = crate::request_scope::CredentialKey::current(probe_token(Some(headers)));
    if !scope.is_current() {
        return Vec::new();
    }
    let key = (
        crate::forge::canonical_app_id_from_parts(owner, repo),
        scope.clone(),
    );
    let table = signals
        .request_flights()
        .get::<IconBranch, _, Vec<String>>();
    let result = table
        .run(key, || {
            resolve_probe_branches_once(client, headers, owner, repo)
        })
        .await;
    if !scope.is_current() {
        return Vec::new();
    }
    result.as_ref().clone()
}

async fn resolve_probe_branches_once(
    client: &reqwest::Client,
    headers: &HeaderMap,
    owner: &str,
    repo: &str,
) -> Vec<String> {
    if let Some(known) = known_repo_default_branch(owner, repo, probe_token(Some(headers))) {
        return vec![known];
    }
    let repo_api = crate::github::github_repo_endpoint(owner, repo);
    if let Ok(resp) = send(
        client.get(&repo_api).headers(headers.clone()),
        branch_probe_timeout(),
        MAX_TREE_BYTES,
        success_body,
    )
    .await
    {
        if resp.status().is_success() {
            if let Ok(v) = resp.json::<serde_json::Value>() {
                let branch = v.get("default_branch").and_then(|x| x.as_str());
                if let Some(b) = branch.map(str::trim).filter(|s| !s.is_empty()) {
                    remember_repo_default_branch(owner, repo, b, probe_token(Some(headers)));
                    return normalize_probe_branches(Some(b));
                }
            }
        }
    }
    normalize_probe_branches(None)
}

/// repo+owner 去重 slug 单循环：先 repo 后 owner，去重后逐个试探。
pub(crate) fn dedup_slugs(owner: &str, repo: &str) -> Vec<String> {
    let mut out = derive_slugs(repo);
    for s in derive_slugs(owner) {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Trees 目录响应体字节上限（熔断超大 monorepo）。
pub(crate) const MAX_TREE_BYTES: usize = 2 * 1024 * 1024;
/// Trees 目录节点数上限。
pub(crate) const MAX_TREE_NODES: usize = 20_000;

/// 判断累加下一分块后是否仍在 `cap` 上限内。
#[cfg(test)]
pub(crate) fn tree_body_within_cap(accumulated: usize, next_chunk: usize, cap: usize) -> bool {
    accumulated.saturating_add(next_chunk) <= cap
}

/// 快路径：SimpleIcons 品牌库（免鉴权），每 slug 超时经配置（未设置回退 1500ms），命中即返。
/// 并发 buffered(3) 验图，按 slug 顺序取首个有效，语义与逐个串行一致（去重后通常 ≤2 个）。
pub(crate) async fn probe_simple_icons(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Option<ProbedIcon> {
    struct PublicProbe;
    let Some(signals) = crate::RuntimeSignals::scoped() else {
        return probe_simple_icons_once(client, owner, repo).await;
    };
    let scope = crate::request_scope::CredentialKey::current(None);
    if !scope.is_current() {
        return None;
    }
    let key = (
        crate::forge::canonical_app_id_from_parts(owner, repo),
        scope.clone(),
    );
    let table = signals
        .request_flights()
        .get::<PublicProbe, _, Option<ProbedIcon>>();
    let result = table
        .run(key, || probe_simple_icons_once(client, owner, repo))
        .await;
    if !scope.is_current() {
        return None;
    }
    result.as_ref().clone()
}

async fn probe_simple_icons_once(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Option<ProbedIcon> {
    use futures_util::StreamExt as _;
    let slugs = dedup_slugs(owner, repo);
    if slugs.is_empty() {
        return None;
    }
    let timeout = simple_icon_timeout();
    let checks: Vec<(String, Option<(usize, String)>)> =
        futures_util::stream::iter(slugs.into_iter().map(|slug| {
            let cdn = format!("https://cdn.simpleicons.org/{slug}");
            async move {
                let hit = verify_image(client, &cdn, timeout).await;
                (cdn, hit)
            }
        }))
        .buffered(3)
        .collect()
        .await;
    for (cdn, hit) in checks {
        if let Some((_, ctype)) = hit {
            if ctype.contains("svg") || ctype.starts_with("image/") {
                return Some(ProbedIcon {
                    url: cdn,
                    source: "simple-icons",
                });
            }
        }
    }
    None
}

/// 慢路径：Git Trees 全库评分（需鉴权头），通过响应体大小与节点数上限熔断超大仓库。
pub(crate) async fn probe_trees(
    client: &reqwest::Client,
    headers: &HeaderMap,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Option<ProbedIcon> {
    struct IconTree;
    let Some(signals) = crate::RuntimeSignals::scoped() else {
        return probe_trees_once(client, headers, owner, repo, branch).await;
    };
    let scope = crate::request_scope::CredentialKey::current(probe_token(Some(headers)));
    if !scope.is_current() {
        return None;
    }
    let key = (
        crate::forge::canonical_app_id_from_parts(owner, repo),
        scope.clone(),
        branch.to_owned(),
    );
    let table = signals
        .request_flights()
        .get::<IconTree, _, Option<ProbedIcon>>();
    let result = table
        .run(key, || {
            probe_trees_once(client, headers, owner, repo, branch)
        })
        .await;
    if !scope.is_current() {
        return None;
    }
    result.as_ref().clone()
}

async fn probe_trees_once(
    client: &reqwest::Client,
    headers: &HeaderMap,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Option<ProbedIcon> {
    let tree_url = format!(
        "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch)
    );
    let req = client.get(&tree_url).headers(headers.clone());
    if let Ok(resp) = send(req, trees_timeout(), MAX_TREE_BYTES, success_body).await {
        if resp.status().is_success() {
            let tree: GitTree = resp.json().ok()?;
            if tree.tree.len() > MAX_TREE_NODES {
                return None;
            }
            let mut best: Option<(i32, u64, String)> = None;
            for node in tree
                .tree
                .iter()
                .filter(|n| n.node_type.as_deref() == Some("blob") && n.path.is_some())
            {
                let p = node.path.as_deref().unwrap_or("");
                let s = score_candidate(p, node.size, repo);
                if s > 0 && node.size.is_none_or(|z| z >= MIN_IMAGE_BYTES as u64) {
                    let cand = (s, node.size.unwrap_or(0), p.to_string());
                    if best
                        .as_ref()
                        .is_none_or(|b| cand.0 > b.0 || (cand.0 == b.0 && cand.1 > b.1))
                    {
                        best = Some(cand);
                    }
                }
            }
            if let Some((_, _size, path)) = best {
                return Some(ProbedIcon {
                    url: raw_url(owner, repo, branch, &path),
                    source: "trees",
                });
            }
        }
    }
    None
}

fn probe_token(headers: Option<&HeaderMap>) -> Option<&str> {
    headers?
        .get(reqwest::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')
        .map(|(_, value)| value)
}

/// 图标探测主入口（Simple Icons 品牌库 → Git Trees 全库评分）。
/// `icon_client` 专用于 Simple Icons CDN 通道，`api_client` 专用于带鉴权头的 GitHub API Trees 通道；
/// `headers` 传 `Some` 带 token 鉴权头则含 Trees 级；传 `None` 只做免鉴权级。
pub(crate) async fn probe_repo_logo(
    icon_client: &reqwest::Client,
    api_client: &reqwest::Client,
    headers: Option<&HeaderMap>,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Option<ProbedIcon> {
    // 先快后慢：快命中即返，不阻塞慢路径；无 token 只走快路径。
    if let Some(hit) = probe_simple_icons(icon_client, owner, repo).await {
        return Some(hit);
    }
    // 2. Git Trees 全库评分（需鉴权头；无 token 时跳过以保护匿名配额）。
    if let Some(hdrs) = headers {
        if let Some(hit) = probe_trees(api_client, hdrs, owner, repo, branch).await {
            return Some(hit);
        }
    }

    None
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;

#[cfg(test)]
#[tokio::test]
async fn branch_memos_do_not_cross_catalogs_or_login_generations() {
    let a = std::sync::Arc::new(crate::CatalogContext::default());
    let b = std::sync::Arc::new(crate::CatalogContext::default());
    let sa = crate::RuntimeSignals::with_hub(std::sync::Arc::default());
    let sb = crate::RuntimeSignals::with_hub(std::sync::Arc::default());
    sa.replace_oauth_session(Some("fixture-shared"));
    sb.replace_oauth_session(Some("fixture-shared"));
    let (left, right) = tokio::join!(
        sa.scope(a.scope(async {
            remember_repo_default_branch("acme", "tool", "alpha", Some("fixture-shared"));
            known_repo_default_branch("acme", "tool", Some("fixture-shared"))
        })),
        sb.scope(b.scope(async {
            assert!(known_repo_default_branch("acme", "tool", Some("fixture-shared")).is_none());
            remember_repo_default_branch("acme", "tool", "bravo", Some("fixture-shared"));
            known_repo_default_branch("acme", "tool", Some("fixture-shared"))
        })),
    );
    assert_eq!(left.as_deref(), Some("alpha"));
    assert_eq!(right.as_deref(), Some("bravo"));
    sa.replace_oauth_session(Some("fixture-shared"));
    sa.scope(a.scope(async {
        assert!(known_repo_default_branch("acme", "tool", Some("fixture-shared")).is_none());
    }))
    .await;
    sb.scope(b.scope(async {
        assert_eq!(
            known_repo_default_branch("acme", "tool", Some("fixture-shared")).as_deref(),
            Some("bravo")
        );
    }))
    .await;
}

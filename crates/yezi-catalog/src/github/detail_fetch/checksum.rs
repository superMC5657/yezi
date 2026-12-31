use crate::models::{AppDetail, ReleaseAsset};
use reqwest::header::{HeaderMap, HeaderValue, USER_AGENT};
use std::collections::HashMap;
use yezi_assets::TargetHost;

/// 校验清单拉取硬超时：留足跨国系统代理经 `github.com` 302 跳转至
/// `objects.githubusercontent.com` 的握手时间，避免误判超时触发未校验门禁。
pub(crate) const CHECKSUM_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);
/// 单个校验清单允许读取的最大字节数（1 MiB），防止误下大文件或恶意超长响应打爆内存。
pub(crate) const MAX_CHECKSUM_BYTES: usize = 1024 * 1024;
/// 聚合清单与单资产 `.sha256` 文件的并发拉取数量上限（遵守 D6 有限并发）。
const MAX_AGGREGATE_CHECKSUM_FETCHES: usize = 4;
const MAX_PER_ASSET_CHECKSUM_FETCHES: usize = 8;

/// 消极缓存判定 seam：版本未变 + 24h 内 fresh + 有资产但 sha256 全缺时，
/// checksum 抓取整路跳过。
pub(crate) fn should_skip_checksum_fetch(
    cached_detail: Option<&AppDetail>,
    version_changed: bool,
    now_secs: i64,
) -> bool {
    !version_changed
        && cached_detail
            .map(|c| {
                let fresh = c
                    .cached_at
                    .map(|t| now_secs - t < 24 * 3600)
                    .unwrap_or(false);
                fresh && !c.releases.is_empty() && c.releases.iter().all(|r| r.sha256.is_none())
            })
            .unwrap_or(false)
}

/// checksum 下载直链请求头：仅 UA。release 资产直链不是 GitHub API，
/// 不携带 API `Accept`、`Authorization` 与任何 `If-None-Match`。
fn checksum_download_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static(crate::github::http::GH_USER_AGENT),
    );
    headers
}

/// checksum 抓取 seam：消极缓存命中整路跳过，否则以干净下载头经 [`extract_checksums_map`]
/// 返回 `(checksum_map, step_label, skip_or_fail_reason)`。
pub(super) async fn fetch_checksum_table(
    assets: &[(&str, &str)],
    client: &reqwest::Client,
    skip_checksum: bool,
    host: TargetHost,
) -> (HashMap<String, String>, String, Option<String>) {
    if skip_checksum {
        return (
            HashMap::new(),
            "chk:skip(neg_cache)".to_string(),
            Some("negative_cache_24h".to_string()),
        );
    }
    extract_checksums_map(assets, client, &checksum_download_headers(), host).await
}

/// 多源 `ForgeProvider` Release 资产的 `Checksum Manifest` 填充：按资产名匹配 `sha256`，
/// 返回 `(step_label, skip_or_fail_reason)`。
pub(crate) async fn fill_release_checksums(
    assets: &mut [ReleaseAsset],
    client: &reqwest::Client,
    skip_checksum: bool,
    host: TargetHost,
) -> (String, Option<String>) {
    let projection: Vec<(String, String)> = assets
        .iter()
        .map(|a| (a.name.clone(), a.download_url.clone()))
        .collect();
    let refs: Vec<(&str, &str)> = projection
        .iter()
        .map(|(n, u)| (n.as_str(), u.as_str()))
        .collect();
    let (map, step, why) = fetch_checksum_table(&refs, client, skip_checksum, host).await;
    for asset in assets.iter_mut() {
        if let Some(hash) = map.get(&asset.name) {
            asset.sha256 = Some(hash.clone());
        }
    }
    (step, why)
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 归一名校验清单中的文件名：剥 `*` 二进制标记、外层引号、`./`/`.\\` 及任意目录前缀，保留文件名内空格。
fn normalize_checksum_filename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_star = trimmed.strip_prefix('*').unwrap_or(trimmed).trim();
    let unquoted = without_star
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(without_star)
        .trim();
    let base = unquoted
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(unquoted)
        .trim();
    (!base.is_empty()).then(|| base.to_string())
}

/// 若资产为单文件校验和（如 `app-win.msi.sha256` / `app.dmg.sha256sum`），推导目标资产名；
/// 聚合清单（如 `SHA256SUMS` / `checksums.txt` / `checksums.sha256`）返回 `None`。
pub(super) fn infer_per_asset_checksum_target(name: &str) -> Option<String> {
    const SUFFIXES: &[&str] = &[
        ".sha256.txt",
        ".sha256sum.txt",
        ".sha256sums.txt",
        ".sha256",
        ".sha256sum",
        ".sha256sums",
    ];
    let lower = name.to_ascii_lowercase();
    for suf in SUFFIXES {
        if lower.ends_with(suf) {
            let stem = name[..name.len() - suf.len()].trim();
            if stem.is_empty() {
                return None;
            }
            let stem_lower = stem.to_ascii_lowercase();
            if stem_lower.contains("checksum")
                || stem_lower.contains("sha256")
                || stem_lower.contains("shasum")
                || stem_lower.contains("digest")
                || stem_lower == "sums"
                || stem_lower == "hashes"
            {
                return None;
            }
            return Some(stem.to_string());
        }
    }
    None
}

/// 解析校验清单文本（支持 GNU `<hash>  [*][./dir/]name with spaces`、BSD `SHA256 (name) = <hash>`、
/// 以及单资产 `.sha256` 的 1-token 纯哈希行），严格校验 64 位 ASCII 十六进制字符。
pub(crate) fn parse_checksum_manifest(
    text: &str,
    inferred_target: Option<&str>,
    map: &mut HashMap<String, String>,
) {
    let cleaned = text.trim_start_matches('\u{feff}');
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // BSD tag 格式：SHA256 (filename) = <64-hex>
        if let Some(rest) = trimmed
            .get(..6)
            .filter(|p| p.eq_ignore_ascii_case("sha256"))
            .map(|_| trimmed[6..].trim_start())
        {
            if let Some(after_open) = rest.strip_prefix('(') {
                if let Some((raw_name, after_eq)) = after_open.rsplit_once(")=").or_else(|| {
                    after_open
                        .rsplit_once(')')
                        .and_then(|(n, tail)| tail.trim_start().strip_prefix('=').map(|h| (n, h)))
                }) {
                    let hash = after_eq.trim();
                    if is_valid_sha256_hex(hash) {
                        if let Some(filename) = normalize_checksum_filename(raw_name) {
                            map.insert(filename, hash.to_ascii_lowercase());
                        }
                    }
                    continue;
                }
            }
        }

        // 标准格式：首个空白前为哈希，其后整段保留空格作为文件名；无空白则按单 token 哈希处理。
        match trimmed.find(|c: char| c.is_ascii_whitespace()) {
            Some(ws_idx) => {
                let hash = &trimmed[..ws_idx];
                let rest = &trimmed[ws_idx..];
                if is_valid_sha256_hex(hash) {
                    if let Some(filename) = normalize_checksum_filename(rest) {
                        map.insert(filename, hash.to_ascii_lowercase());
                    }
                }
            }
            None => {
                if is_valid_sha256_hex(trimmed) {
                    if let Some(target) = inferred_target {
                        if let Some(filename) = normalize_checksum_filename(target) {
                            map.insert(filename, trimmed.to_ascii_lowercase());
                        }
                    }
                }
            }
        }
    }
}

/// 流式拉取单个校验清单，硬上限 `MAX_CHECKSUM_BYTES`（1 MiB）与整段超时约束。
async fn fetch_single_checksum_manifest(
    url: &str,
    client: &reqwest::Client,
    headers: &HeaderMap,
    timeout: std::time::Duration,
) -> Result<String, (String, String)> {
    use yezi_net::executor::{send, success_body, HttpError};
    let signals = crate::RuntimeSignals::scoped();
    let _network = match &signals {
        Some(sig) => Some(
            sig.tasks()
                .checksum_network()
                .acquire()
                .await
                .map_err(|e| ("err".to_owned(), e.to_string()))?,
        ),
        None => None,
    };
    let resp = send(
        client.get(url).headers(headers.clone()),
        timeout,
        MAX_CHECKSUM_BYTES,
        success_body,
    )
    .await
    .map_err(|e| match e {
        HttpError::TooLarge => ("too_large".to_string(), "exceeds_1mb".to_string()),
        e if e.is_timeout() => (
            "timeout".to_string(),
            format!("timeout_{}s", timeout.as_secs()),
        ),
        e => (
            "err".to_string(),
            crate::log_support::short_reason(&e.to_string()),
        ),
    })?;
    let status = resp.status();
    if !status.is_success() {
        return Err((
            status.as_u16().to_string(),
            format!("http_{}", status.as_u16()),
        ));
    }
    String::from_utf8(resp.body).map_err(|_| ("decode_err".to_string(), "invalid_utf8".to_string()))
}

/// Checksum Manifest〈校验清单〉拉取 adapter（入参为 `(资产名, 原始 download_url)` 投影，
/// GitHub 与多源 forge 共用）：严守直连/系统代理（绝不经下载镜像），
/// 排除二进制/归档/签名资产，按运行时宿主 OS/Arch 过滤，聚合清单与单资产 `.sha256` 协同拉取，
/// [`CHECKSUM_FETCH_TIMEOUT`] 硬超时与 1 MiB 体积上限约束，失败置空不阻塞；
/// 返回 `(map, step_label, skip_or_fail_reason)` 供宽事件汇总。
pub(crate) async fn extract_checksums_map(
    assets: &[(&str, &str)],
    client: &reqwest::Client,
    headers: &HeaderMap,
    host: TargetHost,
) -> (HashMap<String, String>, String, Option<String>) {
    let start = std::time::Instant::now();
    let mut map = HashMap::new();
    let mut first_ineligible: Option<(String, &'static str)> = None;
    let mut aggregate_candidates: Vec<&str> = Vec::new();
    let mut per_asset_candidates: Vec<(String, &str)> = Vec::new();

    // Android selection keys include published digests. Apply the request budget
    // in stable order even when a forge reshuffles the same release.
    let mut ordered;
    let assets = if host.os == yezi_assets::DetectedOs::Android {
        ordered = assets.to_vec();
        ordered.sort_unstable();
        ordered.as_slice()
    } else {
        assets
    };
    for &(name, download_url) in assets {
        let n = name.to_lowercase();
        if !crate::release_assets::is_checksum_manifest_asset(&n) {
            continue;
        }
        let (eligible, reason) =
            crate::release_assets::checksum_asset_platform_eligible_for_host(&n, host);
        if !eligible {
            if first_ineligible.is_none() {
                first_ineligible = Some((name.to_string(), reason));
            }
            continue;
        }
        match infer_per_asset_checksum_target(name) {
            Some(target) => {
                if per_asset_candidates.len() < MAX_PER_ASSET_CHECKSUM_FETCHES {
                    per_asset_candidates.push((target, download_url));
                }
            }
            None => {
                if aggregate_candidates.len() < MAX_AGGREGATE_CHECKSUM_FETCHES {
                    aggregate_candidates.push(download_url);
                }
            }
        }
    }

    if aggregate_candidates.is_empty() && per_asset_candidates.is_empty() {
        let reason = first_ineligible
            .map(|(f, r)| format!("filtered({}:{})", f, r))
            .unwrap_or_else(|| "no_asset".to_string());
        let step = format!("chk:skip({})", reason);
        return (map, step, Some(reason));
    }

    let checksum_timeout = CHECKSUM_FETCH_TIMEOUT.min(crate::github::http::api_timeout());
    let mut first_err: Option<(String, String)> = None;

    // 1. 优先并发拉取聚合校验清单（SHA256SUMS / checksums.txt 等）
    if !aggregate_candidates.is_empty() {
        let futs = aggregate_candidates
            .iter()
            .map(|url| fetch_single_checksum_manifest(url, client, headers, checksum_timeout));
        for res in futures_util::future::join_all(futs).await {
            match res {
                Ok(text) => parse_checksum_manifest(&text, None, &mut map),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
    }

    // 2. 补拉尚未命中哈希的单资产 `.sha256` 文件（按剩余超时预算并发执行）
    let pending_per_asset: Vec<(String, &str)> = per_asset_candidates
        .into_iter()
        .filter(|(target, _)| !map.contains_key(target))
        .collect();
    if !pending_per_asset.is_empty() {
        if let Some(remaining) = checksum_timeout.checked_sub(start.elapsed()) {
            let per_timeout = remaining.max(std::time::Duration::from_millis(500));
            let futs = pending_per_asset.iter().map(|(target, url)| async move {
                let res = fetch_single_checksum_manifest(url, client, headers, per_timeout).await;
                (target.as_str(), res)
            });
            for (target, res) in futures_util::future::join_all(futs).await {
                match res {
                    Ok(text) => parse_checksum_manifest(&text, Some(target), &mut map),
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                }
            }
        }
    }

    if map.is_empty() {
        if let Some((tag, reason)) = first_err {
            let step = format!("chk:{}({}ms)", tag, start.elapsed().as_millis());
            return (map, step, Some(reason));
        }
    }
    let step = format!("chk:ok({},{}ms)", map.len(), start.elapsed().as_millis());
    (map, step, None)
}

#[cfg(test)]
#[tokio::test]
async fn issue34_checksum_manifest_workers_share_the_instance_body_gate() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let signals =
        crate::RuntimeSignals::with_hub(std::sync::Arc::new(crate::events::EventHub::default()));
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let body = format!("{}  fixture.AppImage\n", "2".repeat(64));
    let worker = tokio::spawn({
        let body = body.clone();
        async move {
            signals
                .scope(async {
                    let jobs = (0..12).map(|n| {
                        let url = format!("http://{addr}/SHA256SUMS-{n}");
                        let client = &client;
                        async move {
                            fetch_single_checksum_manifest(
                                &url,
                                client,
                                &HeaderMap::new(),
                                Duration::from_secs(3),
                            )
                            .await
                        }
                    });
                    let results = futures_util::future::join_all(jobs).await;
                    assert!(results
                        .into_iter()
                        .all(|verified| verified.unwrap() == body));
                })
                .await;
        }
    });
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    for _ in 0..2 {
        let mut pending = Vec::new();
        for _ in 0..6 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(2), server.accept())
                .await
                .unwrap()
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            stream.write_all(reply.as_bytes()).await.unwrap();
            stream.write_all(&body.as_bytes()[..1]).await.unwrap();
            pending.push(stream);
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(60), server.accept())
                .await
                .is_err()
        );
        for mut stream in pending {
            stream.write_all(&body.as_bytes()[1..]).await.unwrap();
        }
    }
    worker.await.unwrap();
    println!("YEZI34_CHECKSUM real_body_peak=6 distinct_completed=12");
}

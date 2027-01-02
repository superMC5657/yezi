use super::readme_parse::{select_readme_candidates, ContentsEntry, GitTreeResponse};
use crate::github::{CatalogService, GITHUB_API_BASE};
use crate::models::ReadmeVariant;
use reqwest::header::{HeaderValue, ACCEPT};
use yezi_model::FetchErrorKind;

/// GitHub 对默认分支最新提交的引用，列目录和取正文都不必先查分支名。
const DEFAULT_BRANCH_REF: &str = "HEAD";

/// 根目录文件与其 git blob 哈希。
#[derive(Clone)]
pub(crate) struct RootFile {
    pub(crate) path: String,
    pub(crate) sha: String,
}

/// 详情请求已下载的 README 原文与其 ETag。
pub(crate) struct DownloadedReadme {
    pub(crate) etag: String,
    pub(crate) text: String,
}

impl DownloadedReadme {
    /// GitHub 的 README 原文响应以该文件的 git blob 哈希作 ETag，与目录列表的 `sha` 相同即为同一内容。
    fn is_blob(&self, sha: &str) -> bool {
        !sha.is_empty() && self.etag.trim_start_matches("W/").trim_matches('"') == sha
    }
}

/// 一次正文读取。`failure` 表示目录或某个语言的正文没有读到，`variants` 可能不完整。
/// 两者都为空才说明仓库没有 README。
#[derive(Debug, Clone, Default)]
pub struct ReadmeFetch {
    pub variants: Vec<ReadmeVariant>,
    pub failure: Option<FetchErrorKind>,
}

/// README 变体复用缓存：根目录列表按 `owner/repo` 缓存，TTL 与详情缓存挡位一致。
/// 内存一次、无新表、无 schema 变更；失败静默降级（锁失败即视为未命中）。
type RootFilesCache = std::collections::HashMap<String, (Vec<RootFile>, i64)>;
type ReadmeVariantsMemo = std::collections::HashMap<String, (Vec<ReadmeVariant>, i64)>;
pub(crate) struct ReadmeMemo {
    roots: std::sync::Mutex<RootFilesCache>,
    variants: std::sync::Mutex<ReadmeVariantsMemo>,
    // 发布冲突阻止详情入库时，向同一会话的变体请求交接原文。读取后即移除。
    pending: std::sync::Mutex<std::collections::HashMap<String, (DownloadedReadme, i64)>>,
    sequence: std::sync::atomic::AtomicU64,
    floor: std::sync::atomic::AtomicU64,
    epochs: std::sync::Mutex<std::collections::HashMap<String, u64>>,
}

impl Default for ReadmeMemo {
    fn default() -> Self {
        Self {
            roots: Default::default(),
            variants: Default::default(),
            pending: Default::default(),
            sequence: std::sync::atomic::AtomicU64::new(1),
            floor: Default::default(),
            epochs: Default::default(),
        }
    }
}

/// 内存表各自条目上限（根目录、变体备忘与世代映射），避免长时运行无限增长。
const README_MEMO_CAP: usize = 512;
/// 根目录列举响应体字节上限（2 MiB），防止异常超大响应导致内存峰值。
const MAX_ROOT_LIST_BYTES: usize = 2 * 1024 * 1024;

async fn readme_api_get(
    request: reqwest::RequestBuilder,
    headers: &reqwest::header::HeaderMap,
    timeout: std::time::Duration,
    cap: usize,
    ctx: &str,
) -> Result<yezi_net::executor::HttpResponse, yezi_net::executor::HttpError> {
    use yezi_net::executor::send;
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", headers);
    let quota_order = quota.order();
    send(request.headers(headers.clone()), timeout, cap, |resp| {
        quota.observe(quota_order, resp.status().as_u16(), resp.headers());
        auth_attempt.check_401(resp.status().as_u16(), ctx);
        readme_body(resp)
    })
    .await
}

/// 非成功响应的原因，与搜索和详情使用同一套判断。
fn status_failure(resp: &yezi_net::executor::HttpResponse) -> FetchErrorKind {
    use crate::github::http::{quota_refused, quota_refused_by_body};
    let status = resp.status().as_u16();
    if quota_refused(status, resp.headers()) || quota_refused_by_body(status, &resp.body) {
        FetchErrorKind::RateLimited
    } else {
        FetchErrorKind::Unavailable
    }
}

/// 拒绝访问时多读一小段正文，其他失败不读。
fn readme_body(resp: &reqwest::Response) -> yezi_net::executor::BodyMode {
    use yezi_net::executor::{success_body, BodyMode};
    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        BodyMode::PrefixUntil(|body| body.len() >= crate::github::http::REFUSAL_BODY_BYTES)
    } else {
        success_body(resp)
    }
}

/// 有界写入：表满且为新键时先清过期条目，仍满则驱逐写入时间最早的一条。
fn insert_bounded<V>(
    map: &mut std::collections::HashMap<String, (V, i64)>,
    cap: usize,
    ttl_secs: i64,
    key: String,
    value: V,
    now: i64,
) {
    if !map.contains_key(&key) && map.len() >= cap {
        if ttl_secs > 0 {
            map.retain(|_, (_, at)| now.saturating_sub(*at) < ttl_secs);
        }
        if map.len() >= cap {
            crate::evict_oldest_by_order(map);
        }
    }
    map.insert(key, (value, now));
}

/// 路径逐段 percent-encoding：`/` 保留作分隔，段内字符各编码一次。
fn encode_path_segments(path: &str) -> String {
    path.trim_start_matches('/')
        .split('/')
        .map(urlencoding::encode)
        .collect::<Vec<_>>()
        .join("/")
}

fn readme_list_ttl_secs() -> i64 {
    let d = crate::config::get_project_config().cache.detail_ttl_minutes;
    if d <= 0 {
        return 0;
    }
    d * 60
}

fn memo_app_key(app_id: &str) -> String {
    format!("{}{}", crate::request_scope::memo_prefix(), app_id)
}

fn repo_cache_key(owner: &str, repo: &str) -> String {
    memo_app_key(&format!(
        "{}/{}",
        owner.trim().to_lowercase(),
        repo.trim().to_lowercase()
    ))
}

// 只跨越同一次打开详情时目录请求和正文请求之间的时间差。
const PENDING_README_SECS: i64 = 60;
const PENDING_README_CAP: usize = 8;

impl ReadmeMemo {
    pub(crate) fn offer_download(&self, id: &str, epoch: u64, download: DownloadedReadme) {
        if let Ok(mut pending) = self.pending.lock() {
            if self.current_readme_epoch(id) == epoch {
                insert_bounded(
                    &mut pending,
                    PENDING_README_CAP,
                    PENDING_README_SECS,
                    memo_app_key(id),
                    download,
                    crate::now_secs(),
                );
            }
        }
    }

    pub(crate) fn take_download(&self, id: &str) -> Option<DownloadedReadme> {
        let (file, at) = self.pending.lock().ok()?.remove(&memo_app_key(id))?;
        (0..PENDING_README_SECS)
            .contains(&crate::now_secs().saturating_sub(at))
            .then_some(file)
    }

    pub(crate) fn cached_root_files(
        &self,
        owner: &str,
        repo: &str,
        ttl_secs: i64,
    ) -> Option<Vec<RootFile>> {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return None;
        }
        let guard = self.roots.lock().ok()?;
        let (files, at) = guard.get(&repo_cache_key(owner, repo))?;
        (crate::github::http::now_secs().saturating_sub(*at) < ttl_secs).then(|| files.clone())
    }

    pub(crate) fn store_root_files(
        &self,
        owner: &str,
        repo: &str,
        files: &[RootFile],
        ttl_secs: i64,
    ) {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return;
        }
        if let Ok(mut guard) = self.roots.lock() {
            insert_bounded(
                &mut guard,
                README_MEMO_CAP,
                ttl_secs,
                repo_cache_key(owner, repo),
                files.to_vec(),
                crate::github::http::now_secs(),
            );
        }
    }

    /// 读取当前应用的 README 缓存世代；在途请求完成后须校验世代未变才可回写缓存/DB。
    pub(crate) fn current_readme_epoch(&self, clean_id: &str) -> u64 {
        let floor = self.floor.load(std::sync::atomic::Ordering::Acquire);
        let key = clean_id.trim().to_lowercase();
        if key.is_empty() {
            return floor;
        }
        self.epochs
            .lock()
            .ok()
            .and_then(|g| g.get(&memo_app_key(&key)).copied())
            .unwrap_or(floor)
            .max(floor)
    }

    /// 读取内存 README 变体备忘（TTL 命中且满足可选的最低写入时间戳 `min_written_at`）。
    /// 用于衔接并发 `get_app_details` 与 `get_readme_variants` 竞态，避免详情晚于变体落盘时把变体覆写为 NULL。
    pub(crate) fn cached_readme_variants_since(
        &self,
        clean_id: &str,
        ttl_secs: i64,
        min_written_at: Option<i64>,
    ) -> Option<Vec<ReadmeVariant>> {
        if ttl_secs <= 0 {
            return None;
        }
        let key = clean_id.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        let guard = self.variants.lock().ok()?;
        let (variants, at) = guard.get(&memo_app_key(&key))?;
        if variants.is_empty() {
            return None;
        }
        if crate::github::http::now_secs().saturating_sub(*at) >= ttl_secs {
            return None;
        }
        if let Some(min_ts) = min_written_at {
            if *at < min_ts {
                return None;
            }
        }
        Some(variants.clone())
    }

    pub(crate) fn store_readme_variants_memo(
        &self,
        clean_id: &str,
        variants: &[ReadmeVariant],
        ttl_secs: i64,
    ) {
        self.store_readme_variants_memo_with_ts(
            clean_id,
            variants,
            ttl_secs,
            crate::github::http::now_secs(),
        );
    }

    #[cfg(test)]
    pub(crate) fn store_readme_variants_memo_at(
        &self,
        clean_id: &str,
        variants: &[ReadmeVariant],
        ttl_secs: i64,
        written_at: i64,
    ) {
        self.store_readme_variants_memo_with_ts(clean_id, variants, ttl_secs, written_at);
    }

    fn store_readme_variants_memo_with_ts(
        &self,
        clean_id: &str,
        variants: &[ReadmeVariant],
        ttl_secs: i64,
        written_at: i64,
    ) {
        if variants.is_empty() || ttl_secs <= 0 {
            return;
        }
        let key = clean_id.trim().to_lowercase();
        if key.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.variants.lock() {
            insert_bounded(
                &mut guard,
                README_MEMO_CAP,
                ttl_secs,
                memo_app_key(&key),
                variants.to_vec(),
                written_at,
            );
        }
    }

    /// 强制刷新详情时清理该仓库的根目录与变体内存缓存并推进世代，确保随后重拉直探远端且旧请求不回流。
    pub(crate) fn invalidate_readme_cache(&self, owner: &str, repo: &str, clean_id: &str) {
        let repo_key = (!owner.trim().is_empty() && !repo.trim().is_empty())
            .then(|| repo_cache_key(owner, repo));
        if let Some(ref repo_key) = repo_key {
            if let Ok(mut guard) = self.roots.lock() {
                guard.remove(repo_key);
            }
        }
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&memo_app_key(clean_id));
        }
        let id_key = clean_id.trim().to_lowercase();
        if let Ok(mut guard) = self.variants.lock() {
            if !id_key.is_empty() {
                guard.remove(&memo_app_key(&id_key));
            }
            if let Some(ref repo_key) = repo_key {
                guard.remove(repo_key);
            }
        }
        let next_epoch = self
            .sequence
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut guard) = self.epochs.lock() {
            if guard.len() >= README_MEMO_CAP {
                if let Some((oldest_key, oldest_epoch)) = guard
                    .iter()
                    .min_by_key(|(_, e)| *e)
                    .map(|(k, e)| (k.clone(), *e))
                {
                    guard.remove(&oldest_key);
                    self.floor
                        .fetch_max(oldest_epoch, std::sync::atomic::Ordering::AcqRel);
                }
            }
            if !id_key.is_empty() {
                guard.insert(memo_app_key(&id_key), next_epoch);
            }
            if let Some(repo_key) = repo_key {
                guard.insert(repo_key, next_epoch);
            }
        }
    }

    /// 登出 / 401 吊销 OAuth 会话时清空全部内存 README 缓存并提升全局基线世代，防止私有内容残留。
    pub(crate) fn clear_readme_memo_caches(&self) {
        let next_epoch = self
            .sequence
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.floor
            .fetch_max(next_epoch, std::sync::atomic::Ordering::AcqRel);
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
        if let Ok(mut guard) = self.roots.lock() {
            guard.clear();
        }
        if let Ok(mut guard) = self.variants.lock() {
            guard.clear();
        }
        if let Ok(mut guard) = self.epochs.lock() {
            guard.clear();
        }
    }
}

/// 列默认分支的根目录文件：`contents?ref=HEAD` 成功即返（含空目录）；失败回退
/// 非递归 `git/trees/HEAD`，两路均施加响应体积上限。两路皆失败时返回首个原因。
async fn list_root_files(
    client: &reqwest::Client,
    headers: &reqwest::header::HeaderMap,
    owner: &str,
    repo: &str,
    api_base: Option<&str>,
    api_timeout: std::time::Duration,
) -> Result<Vec<RootFile>, FetchErrorKind> {
    let canonical_contents = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/contents?ref={DEFAULT_BRANCH_REF}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
    );
    let contents_url = CatalogService::request_url(&canonical_contents, api_base);
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", headers);
    let quota_order = quota.order();
    let mut got_success = false;
    let contents = yezi_net::executor::send(
        client.get(&contents_url).headers(headers.clone()),
        api_timeout,
        MAX_ROOT_LIST_BYTES,
        |resp| {
            got_success = resp.status().is_success();
            quota.observe(quota_order, resp.status().as_u16(), resp.headers());
            auth_attempt.check_401(
                resp.status().as_u16(),
                &format!("op=readme-contents owner={owner} repo={repo}"),
            );
            readme_body(resp)
        },
    )
    .await;
    // A successful listing with an unreadable body is not a missing endpoint.
    let failure = match contents {
        Err(error) if got_success => return Err(error.failure_kind()),
        Err(error) => error.failure_kind(),
        Ok(resp) if resp.status().is_success() => {
            let Ok(entries) = resp.json::<Vec<ContentsEntry>>() else {
                return Ok(Vec::new());
            };
            return Ok(entries
                .into_iter()
                .filter(|e| e.entry_type.as_deref() != Some("dir"))
                .filter_map(|e| root_file(e.path.or(e.name), e.sha))
                .collect());
        }
        Ok(resp) => status_failure(&resp),
    };

    // 回退：非递归 git trees 直接列根目录，逐段 percent-encoding 并限制响应体积。
    let canonical_tree = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/git/trees/{DEFAULT_BRANCH_REF}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
    );
    let tree_url = CatalogService::request_url(&canonical_tree, api_base);
    let resp = readme_api_get(
        client.get(&tree_url),
        headers,
        api_timeout,
        MAX_ROOT_LIST_BYTES,
        &format!("op=readme-trees owner={owner} repo={repo}"),
    )
    .await
    .map_err(|_| failure)?;
    if !resp.status().is_success() {
        return Err(failure);
    }
    Ok(resp
        .json::<GitTreeResponse>()
        .map(|tree| tree.tree)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.node_type.as_deref() == Some("blob"))
        .filter_map(|n| root_file(n.path, n.sha))
        .collect())
}

fn root_file(path: Option<String>, sha: Option<String>) -> Option<RootFile> {
    let path = path?.trim().to_string();
    (!path.is_empty() && !path.contains('/')).then(|| RootFile {
        path,
        sha: sha.unwrap_or_default(),
    })
}

/// 取单个 README 文本：`contents/{path}?ref=HEAD` + raw Accept（与 `detail_fetch` 一致），
/// 失败再试 `raw.githubusercontent.com`。正文为空时返回 `None`。测试覆写 `api_base` 时跳过直连回退。
async fn fetch_readme_text(
    client: &reqwest::Client,
    headers: &reqwest::header::HeaderMap,
    owner: &str,
    repo: &str,
    path: &str,
    api_base: Option<&str>,
    api_timeout: std::time::Duration,
) -> Result<Option<String>, FetchErrorKind> {
    let canonical = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/contents/{}?ref={DEFAULT_BRANCH_REF}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        encode_path_segments(path),
    );
    let url = CatalogService::request_url(&canonical, api_base);
    let mut raw_headers = headers.clone();
    raw_headers.remove(ACCEPT);
    raw_headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github.v3.raw"),
    );
    use yezi_net::executor::{send, success_body, MAX_TEXT_BYTES};
    let mut failure = None;
    match readme_api_get(
        client.get(&url),
        &raw_headers,
        api_timeout,
        MAX_TEXT_BYTES,
        &format!("op=readme-raw owner={owner} repo={repo}"),
    )
    .await
    {
        Ok(resp) if resp.status().is_success() => {
            let text = resp.text();
            if !text.trim().is_empty() {
                return Ok(Some(text));
            }
        }
        Ok(resp) => failure = Some(status_failure(&resp)),
        Err(error) => failure = Some(error.failure_kind()),
    }

    // 测试模式（api_base 覆写）不打真实 raw 域，避免单测外网依赖。
    if api_base.is_some_and(|b| !b.trim().is_empty()) {
        return failure.map_or(Ok(None), Err);
    }
    let raw_url = format!(
        "https://raw.githubusercontent.com/{}/{}/{DEFAULT_BRANCH_REF}/{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        encode_path_segments(path)
    );
    let req = client.get(&raw_url).header(
        reqwest::header::USER_AGENT,
        crate::forge::http::USER_AGENT_VALUE,
    );
    let text = send(req, api_timeout, MAX_TEXT_BYTES, success_body)
        .await
        .ok()
        .filter(|resp| resp.status().is_success())
        .map(|resp| resp.text())
        .filter(|text| !text.trim().is_empty());
    match (text, failure) {
        (None, Some(failure)) => Err(failure),
        (text, _) => Ok(text),
    }
}

impl CatalogService {
    /// README 多语言变体：解析 `app_id` → 列默认分支根目录 → 取文本 → 清洗，
    /// 固定返回去重后最多 2 项（`zh-CN` 在前，`en-US` 在后），空 markdown 剔除。
    /// 与 `downloaded` 内容相同的文件直接复用其原文，不再下载。
    /// 列目录失败或某个正文没读到时，在 `failure` 中给出原因。
    pub(crate) async fn fetch_readme_variants(
        &self,
        app_id: &str,
        token: Option<&str>,
        api_base: Option<&str>,
        ttl_secs: Option<i64>,
        downloaded: impl std::future::Future<Output = Result<Option<DownloadedReadme>, String>>,
    ) -> Result<ReadmeFetch, String> {
        struct ReadmeText;
        let credential = crate::request_scope::CredentialKey::current(token);
        let id = crate::forge::canonical_app_id(app_id).unwrap_or_else(|| app_id.trim().to_owned());
        crate::request_scope::memo_scope(credential.clone(), async {
            let key = (
                id.clone(),
                credential.clone(),
                api_base.map(str::to_owned),
                ttl_secs,
                self.context.readme.current_readme_epoch(&id),
            );
            let table = self
                .context
                .flights
                .get::<ReadmeText, _, Result<ReadmeFetch, String>>();
            let result = table
                .run(key, || {
                    self.fetch_readme_variants_once(&id, token, api_base, ttl_secs, downloaded)
                })
                .await;
            if !credential.is_current() {
                return Err("登录会话已更改，忽略旧请求结果".into());
            }
            result.as_ref().clone()
        })
        .await
    }

    async fn fetch_readme_variants_once(
        &self,
        app_id: &str,
        token: Option<&str>,
        api_base: Option<&str>,
        ttl_secs: Option<i64>,
        downloaded: impl std::future::Future<Output = Result<Option<DownloadedReadme>, String>>,
    ) -> Result<ReadmeFetch, String> {
        // canonical 归一 + 目录外坐标合成（external_synth），未知标识直接拒绝。
        let coords = self.get_repo_coordinates(app_id)?;
        let (owner, repo) = (coords.owner, coords.repo);
        let clean_key = crate::forge::canonical_app_id(app_id)
            .unwrap_or_else(|| format!("{owner}/{repo}").to_lowercase());
        let start_epoch = self.context.readme.current_readme_epoch(&clean_key);

        // 测试覆写 api_base 或调用方传入 ttl <= 0 时跳过复用缓存。
        let list_ttl = if api_base.is_some_and(|b| !b.trim().is_empty()) {
            0
        } else {
            ttl_secs.unwrap_or_else(readme_list_ttl_secs).max(0)
        };

        let api_timeout = crate::github::http::api_timeout();
        let client = crate::forge::http::api_client();
        let headers = crate::github::http::token_headers(token);

        // 目录列表在 TTL 内复用；`list_ttl == 0` 时读写均不生效。
        let memo = &self.context.readme;
        let files = match memo.cached_root_files(&owner, &repo, list_ttl) {
            Some(cached) => cached,
            None => {
                let files =
                    match list_root_files(&client, &headers, &owner, &repo, api_base, api_timeout)
                        .await
                    {
                        Ok(files) => files,
                        Err(failure) => {
                            return Ok(ReadmeFetch {
                                variants: Vec::new(),
                                failure: Some(failure),
                            })
                        }
                    };
                if memo.current_readme_epoch(&clean_key) == start_epoch {
                    memo.store_root_files(&owner, &repo, &files, list_ttl);
                }
                files
            }
        };
        let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();

        // 各语言正文并发获取：超时仍走 api_timeout，不硬编码；失败只缺这一种语言。
        let downloaded = downloaded.await?;
        let texts = select_readme_candidates(&paths)
            .into_iter()
            .map(|(lang, path)| {
                let (client, headers, owner, repo) = (&client, &headers, &owner, &repo);
                let reusable = downloaded.as_ref().filter(|readme| {
                    files
                        .iter()
                        .any(|f| f.path == path && readme.is_blob(&f.sha))
                });
                async move {
                    let raw = match reusable {
                        Some(readme) => Ok(Some(readme.text.clone())),
                        None => {
                            fetch_readme_text(
                                client,
                                headers,
                                owner,
                                repo,
                                &path,
                                api_base,
                                api_timeout,
                            )
                            .await
                        }
                    };
                    (lang, path, raw)
                }
            });
        let raws = futures_util::future::join_all(texts).await;
        let mut out = ReadmeFetch::default();
        for (lang, path, raw) in raws {
            let raw = match raw {
                Ok(Some(raw)) => raw,
                Ok(None) => continue,
                Err(failure) => {
                    out.failure.get_or_insert(failure);
                    continue;
                }
            };
            // 与 detail_fetch 一致：保留 README 原文并重写图片链接。
            let markdown = Self::rewrite_readme_images(&raw, &owner, &repo);
            if markdown.trim().is_empty() {
                continue;
            }
            out.variants.push(ReadmeVariant {
                lang,
                path,
                markdown,
                read_at: Some(crate::now_secs()),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn insert_bounded_purges_expired_then_evicts_oldest() {
        let mut map = std::collections::HashMap::new();
        super::insert_bounded(&mut map, 2, 100, "a".to_string(), 1, 0);
        super::insert_bounded(&mut map, 2, 100, "b".to_string(), 2, 60);
        // 满表写新键：a 已过期（150-0 >= 100）被清理，b 保留。
        super::insert_bounded(&mut map, 2, 100, "c".to_string(), 3, 150);
        assert_eq!(map.len(), 2);
        assert!(!map.contains_key("a"));
        // 无过期条目时驱逐最早写入的一条（b@60）。
        super::insert_bounded(&mut map, 2, 100, "d".to_string(), 4, 151);
        assert_eq!(map.len(), 2);
        assert!(map.contains_key("c") && map.contains_key("d"));
        // 覆盖已有键不驱逐。
        super::insert_bounded(&mut map, 2, 100, "d".to_string(), 5, 152);
        assert_eq!(map.len(), 2);
        assert_eq!(map["d"].0, 5);
    }

    #[tokio::test]
    async fn test_fetch_readme_variants_contents_happy_path() {
        use crate::github::developer_starred::test_support::{spawn_mock, MockResp};
        use std::collections::HashMap;

        let mut routes = HashMap::new();
        routes.insert(
            "/repos/o/r/contents?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!([
                    {"name": "README.md", "path": "README.md", "type": "file"},
                    {"name": "README.zh-CN.md", "path": "README.zh-CN.md", "type": "file"},
                    {"name": "guide.md", "path": "docs/guide.md", "type": "file"}
                ])
                .to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r/contents/README.zh-CN.md?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# 你好".to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r/contents/README.md?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# Hello".to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = crate::github::CatalogService::with_items(Vec::new());
        let variants = svc
            .fetch_readme_variants("o/r", None, Some(&srv.base), None, async { Ok(None) })
            .await
            .expect("mock fetch must succeed")
            .variants;
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].lang, "zh-CN");
        assert_eq!(variants[0].path, "README.zh-CN.md");
        assert!(variants[0].markdown.contains("你好"));
        assert_eq!(variants[1].lang, "en-US");
        assert_eq!(variants[1].path, "README.md");
        assert!(variants[1].markdown.contains("Hello"));
    }

    #[tokio::test]
    async fn test_fetch_readme_variants_preserves_centered_logo_container() {
        use crate::github::developer_starred::test_support::{spawn_mock, MockResp};
        use std::collections::HashMap;

        let mut routes = HashMap::new();
        routes.insert(
            "/repos/o/jb/contents?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!([
                    {"name": "README.md", "path": "README.md", "type": "file"}
                ])
                .to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/jb/contents/README.md?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "<p align=\"center\">\n  <img src=\"assets/icon.png\" width=\"128\" height=\"128\" alt=\"jbgit logo\" />\n</p>\n# jbgit".to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = crate::github::CatalogService::with_items(Vec::new());
        let variants = svc
            .fetch_readme_variants("o/jb", None, Some(&srv.base), None, async { Ok(None) })
            .await
            .expect("mock fetch must succeed")
            .variants;
        assert_eq!(variants.len(), 1);
        assert!(variants[0].markdown.contains("<p align=\"center\">"));
        assert!(variants[0]
            .markdown
            .contains("src=\"https://raw.githubusercontent.com/o/jb/HEAD/assets/icon.png\""));
    }

    #[tokio::test]
    async fn test_fetch_readme_variants_trees_fallback_root_only() {
        use crate::github::developer_starred::test_support::{spawn_mock, MockResp};
        use std::collections::HashMap;

        let mut routes = HashMap::new();
        // contents 刻意不注册 → 404，触发非递归 trees 回退（不带 ?recursive=1）。
        routes.insert(
            "/repos/o/r2/git/trees/HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({
                    "tree": [
                        {"path": "README.md", "type": "blob"},
                        {"path": "README.zh.md", "type": "blob"},
                        {"path": "docs/README.md", "type": "blob"},
                        {"path": "src", "type": "tree"}
                    ]
                })
                .to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r2/contents/README.zh.md?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# 中文".to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r2/contents/README.md?ref=HEAD".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# EN".to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = crate::github::CatalogService::with_items(Vec::new());
        let variants = svc
            .fetch_readme_variants("o/r2", None, Some(&srv.base), None, async { Ok(None) })
            .await
            .expect("trees fallback must succeed")
            .variants;
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].lang, "zh-CN");
        assert!(!variants.iter().any(|v| v.path.contains('/')));
    }

    #[tokio::test]
    async fn unread_variant_is_reported_beside_the_one_that_arrived() {
        use crate::test_support::{serve, Reply};
        let server = serve(|raw| {
            if raw.starts_with("GET /repos/o/r/contents?") {
                return Reply::ok(
                    serde_json::json!([
                        {"name": "README.md", "path": "README.md", "type": "file"},
                        {"name": "README.zh-CN.md", "path": "README.zh-CN.md", "type": "file"}
                    ])
                    .to_string(),
                );
            }
            if raw.starts_with("GET /repos/o/r/contents/README.md") {
                return Reply::ok("# Hello");
            }
            if raw.starts_with("GET /repos/o/empty/contents?") {
                return Reply::ok("[]");
            }
            Reply::status("503 Service Unavailable")
        })
        .await;
        let svc = crate::github::CatalogService::with_items(Vec::new());
        let read = |id: &'static str| {
            let (svc, base) = (&svc, server.base.as_str());
            async move {
                svc.fetch_readme_variants(id, None, Some(base), None, async { Ok(None) })
                    .await
                    .unwrap()
            }
        };
        let partial = read("o/r").await;
        assert_eq!(partial.variants.len(), 1);
        assert_eq!(partial.failure, Some(super::FetchErrorKind::Unavailable));
        let none = read("o/empty").await;
        assert!(none.variants.is_empty() && none.failure.is_none());
        let down = read("o/down").await;
        assert_eq!(down.failure, Some(super::FetchErrorKind::Unavailable));
    }

    #[tokio::test]
    async fn oversized_root_listing_is_rejected() {
        // 超大响应体（> MAX_ROOT_LIST_BYTES）在流式读取阶段即被拒绝
        let huge = "x".repeat(super::MAX_ROOT_LIST_BYTES + 64);
        let server =
            crate::test_support::serve(move |_| crate::test_support::Reply::ok(huge.clone())).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let headers = reqwest::header::HeaderMap::new();
        let res = super::list_root_files(
            &client,
            &headers,
            "o",
            "big",
            Some(&server.base),
            std::time::Duration::from_secs(5),
        )
        .await;
        assert!(res.is_err(), "oversized root listing must be rejected");
    }

    #[test]
    fn readme_variants_memo_respects_ttl_min_written_at_and_invalidate() {
        let memo = super::ReadmeMemo::default();
        let id = "memo-owner/memo-repo";
        let root = [super::RootFile {
            path: "README.md".to_string(),
            sha: "a".repeat(40),
        }];
        memo.invalidate_readme_cache("memo-owner", "memo-repo", id);
        let initial_epoch = memo.current_readme_epoch(id);
        memo.store_readme_variants_memo(id, &[], 3600);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());

        let before = crate::github::http::now_secs();
        let variants = vec![crate::models::ReadmeVariant {
            lang: "zh-CN".to_string(),
            path: "README.zh-CN.md".to_string(),
            markdown: "# 中文".to_string(),
            read_at: None,
        }];
        // ttl_secs = 0 不入缓存也不命中（含根目录列表）
        memo.store_readme_variants_memo(id, &variants, 0);
        memo.store_root_files("memo-owner", "memo-repo", &root, 0);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());
        assert!(memo
            .cached_root_files("memo-owner", "memo-repo", 3600)
            .is_none());

        memo.store_readme_variants_memo(id, &variants, 3600);
        memo.store_root_files("memo-owner", "memo-repo", &root, 3600);

        assert!(
            memo.cached_readme_variants_since(id, 0, None).is_none(),
            "ttl=0 must bypass memo"
        );
        let hit = memo
            .cached_readme_variants_since("Memo-Owner/Memo-Repo", 3600, Some(before))
            .expect("memo written at or after min_written_at must hit");
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].lang, "zh-CN");
        assert!(
            memo.cached_readme_variants_since(id, 3600, Some(before + 60))
                .is_none(),
            "memo older than min_written_at must not be reused across version bumps"
        );

        memo.invalidate_readme_cache("memo-owner", "memo-repo", id);
        assert!(memo.current_readme_epoch(id) > initial_epoch);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());
        assert!(memo
            .cached_root_files("memo-owner", "memo-repo", 3600)
            .is_none());

        memo.store_readme_variants_memo(id, &variants, 3600);
        memo.store_root_files("memo-owner", "memo-repo", &root, 3600);
        let pre_clear_epoch = memo.current_readme_epoch(id);
        memo.clear_readme_memo_caches();
        assert!(memo.current_readme_epoch(id) > pre_clear_epoch);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());
        assert!(memo
            .cached_root_files("memo-owner", "memo-repo", 3600)
            .is_none());

        // 空 owner/repo 兜底调用不得往 README_EPOCHS 写入 "/" 键
        let fallback_epoch = memo.current_readme_epoch("acme/fallback");
        memo.invalidate_readme_cache("", "", "acme/fallback");
        assert!(memo.current_readme_epoch("acme/fallback") > fallback_epoch);
        assert!(!memo.epochs.lock().unwrap().contains_key("/"));
    }
}

#[test]
fn pending_download_is_single_use_and_scoped_to_current_refresh() {
    let memo = ReadmeMemo::default();
    let id = "acme/tool";
    let original = memo.current_readme_epoch(id);
    let file = || DownloadedReadme {
        etag: "blob".into(),
        text: "abc".into(),
    };
    memo.offer_download(id, original, file());
    assert!(memo.take_download(id).unwrap().is_blob("blob"));
    assert!(memo.take_download(id).is_none());
    memo.offer_download(id, original, file());
    memo.invalidate_readme_cache("acme", "tool", id);
    memo.offer_download(id, original, file());
    assert!(memo.take_download(id).is_none());
    memo.offer_download(id, memo.current_readme_epoch(id), file());
    memo.clear_readme_memo_caches();
    assert!(memo.take_download(id).is_none());
}

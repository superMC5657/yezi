use super::readme_parse::{select_readme_candidates, ContentsEntry, GitTreeResponse};
use crate::github::models::GitHubRepoResponse;
use crate::github::{CatalogService, GITHUB_API_BASE};
use crate::models::ReadmeVariant;
use reqwest::header::{HeaderValue, ACCEPT};

/// README 变体复用缓存：`default_branch` 按 `owner/repo` 缓存，
/// 根目录列表按 `owner/repo@branch` 缓存，TTL 与详情缓存挡位一致。
/// 内存一次、无新表、无 schema 变更；失败静默降级（锁失败即视为未命中）。
type BranchMemo = std::collections::HashMap<String, (String, i64)>;
type RootPathsCache = std::collections::HashMap<String, (Vec<String>, i64)>;
type ReadmeVariantsMemo = std::collections::HashMap<String, (Vec<ReadmeVariant>, i64)>;
pub(crate) struct ReadmeMemo {
    branches: std::sync::Mutex<BranchMemo>,
    roots: std::sync::Mutex<RootPathsCache>,
    variants: std::sync::Mutex<ReadmeVariantsMemo>,
    sequence: std::sync::atomic::AtomicU64,
    floor: std::sync::atomic::AtomicU64,
    epochs: std::sync::Mutex<std::collections::HashMap<String, u64>>,
}

impl Default for ReadmeMemo {
    fn default() -> Self {
        Self {
            branches: Default::default(),
            roots: Default::default(),
            variants: Default::default(),
            sequence: std::sync::atomic::AtomicU64::new(1),
            floor: Default::default(),
            epochs: Default::default(),
        }
    }
}

/// 内存表各自条目上限（分支、根目录、变体备忘与世代映射），避免长时运行无限增长。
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
    use yezi_net::executor::{send, success_body};
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", headers);
    let quota_order = quota.order();
    send(request.headers(headers.clone()), timeout, cap, |resp| {
        quota.observe(quota_order, resp.status().as_u16(), resp.headers());
        auth_attempt.check_401(resp.status().as_u16(), ctx);
        success_body(resp)
    })
    .await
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

fn branch_cache_key(owner: &str, repo: &str) -> String {
    memo_app_key(&format!(
        "{}/{}",
        owner.trim().to_lowercase(),
        repo.trim().to_lowercase()
    ))
}

fn root_cache_key(owner: &str, repo: &str, branch: &str) -> String {
    format!("{}@{}", branch_cache_key(owner, repo), branch.trim())
}

impl ReadmeMemo {
    pub(crate) fn cached_default_branch(
        &self,
        owner: &str,
        repo: &str,
        ttl_secs: i64,
    ) -> Option<String> {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return None;
        }
        let key = branch_cache_key(owner, repo);
        let guard = self.branches.lock().ok()?;
        let (branch, at) = guard.get(&key)?.clone();
        if branch.trim().is_empty() {
            return None;
        }
        if crate::github::http::now_secs().saturating_sub(at) >= ttl_secs {
            return None;
        }
        Some(branch)
    }

    pub(crate) fn store_default_branch(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        ttl_secs: i64,
    ) {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return;
        }
        let branch = branch.trim();
        if branch.is_empty() {
            return;
        }
        let key = branch_cache_key(owner, repo);
        if let Ok(mut guard) = self.branches.lock() {
            insert_bounded(
                &mut guard,
                README_MEMO_CAP,
                ttl_secs,
                key,
                branch.to_string(),
                crate::github::http::now_secs(),
            );
        }
    }

    pub(crate) fn cached_root_paths(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        ttl_secs: i64,
    ) -> Option<Vec<String>> {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return None;
        }
        let key = root_cache_key(owner, repo, branch);
        let guard = self.roots.lock().ok()?;
        let (paths, at) = guard.get(&key)?.clone();
        if crate::github::http::now_secs().saturating_sub(at) >= ttl_secs {
            return None;
        }
        Some(paths)
    }

    pub(crate) fn store_root_paths(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        paths: &[String],
        ttl_secs: i64,
    ) {
        if ttl_secs <= 0 || owner.trim().is_empty() || repo.trim().is_empty() {
            return;
        }
        let key = root_cache_key(owner, repo, branch);
        if let Ok(mut guard) = self.roots.lock() {
            insert_bounded(
                &mut guard,
                README_MEMO_CAP,
                ttl_secs,
                key,
                paths.to_vec(),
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

    /// 强制刷新详情时清理该仓库的分支、根目录与变体内存缓存并推进世代，确保随后重拉直探远端且旧请求不回流。
    pub(crate) fn invalidate_readme_cache(&self, owner: &str, repo: &str, clean_id: &str) {
        let repo_key = (!owner.trim().is_empty() && !repo.trim().is_empty())
            .then(|| branch_cache_key(owner, repo));
        if let Some(ref repo_key) = repo_key {
            let root_prefix = format!("{repo_key}@");
            if let Ok(mut guard) = self.branches.lock() {
                guard.remove(repo_key);
            }
            if let Ok(mut guard) = self.roots.lock() {
                guard.retain(|k, _| !k.starts_with(&root_prefix));
            }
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
        if let Ok(mut guard) = self.branches.lock() {
            guard.clear();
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

async fn fetch_repo_default_branch(
    client: &reqwest::Client,
    headers: &reqwest::header::HeaderMap,
    owner: &str,
    repo: &str,
    api_base: Option<&str>,
    api_timeout: std::time::Duration,
) -> Option<String> {
    let canonical = crate::github::github_repo_endpoint(owner, repo);
    let url = CatalogService::request_url(&canonical, api_base);
    let resp = readme_api_get(
        client.get(&url),
        headers,
        api_timeout,
        MAX_ROOT_LIST_BYTES,
        &format!("op=readme-repo owner={owner} repo={repo}"),
    )
    .await
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<GitHubRepoResponse>()
        .ok()
        .and_then(|r| r.default_branch)
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty())
}

/// 列根目录：`contents?ref=` 成功即返（含空即分支有效）；失败回退
/// 非递归 `git/trees/{branch}` 只收根文件，且两路均施加响应体积上限。两路皆失败返回 `None`（换下个分支）。
async fn list_root_paths(
    client: &reqwest::Client,
    headers: &reqwest::header::HeaderMap,
    owner: &str,
    repo: &str,
    branch: &str,
    api_base: Option<&str>,
    api_timeout: std::time::Duration,
) -> Option<Vec<String>> {
    let canonical_contents = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/contents?ref={}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch)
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
            yezi_net::executor::success_body(resp)
        },
    )
    .await;
    // A successful listing with an unreadable body is not a missing endpoint.
    if contents.is_err() && got_success {
        return None;
    }
    if let Ok(resp) = contents {
        if resp.status().is_success() {
            if let Ok(entries) = resp.json::<Vec<ContentsEntry>>() {
                let mut paths = Vec::new();
                for e in entries {
                    if e.entry_type.as_deref() == Some("dir") {
                        continue;
                    }
                    let p = e.path.or(e.name).unwrap_or_default();
                    let p = p.trim().to_string();
                    if !p.is_empty() && !p.contains('/') {
                        paths.push(p);
                    }
                }
                return Some(paths);
            }
            return Some(Vec::new());
        }
    }

    // 回退：非递归 git trees 直接列根目录，逐段 percent-encoding 并限制响应体积。
    let canonical_tree = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/git/trees/{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch)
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
    .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    match resp.json::<GitTreeResponse>() {
        Ok(tree) => {
            let paths = tree
                .tree
                .into_iter()
                .filter(|n| n.node_type.as_deref() == Some("blob"))
                .filter_map(|n| n.path)
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty() && !p.contains('/'))
                .collect::<Vec<_>>();
            Some(paths)
        }
        Err(_) => Some(Vec::new()),
    }
}

/// 取单个 README 文本：`contents/{path}?ref=` + raw Accept（与 `detail_fetch` 一致），
/// 失败再试 `raw.githubusercontent.com`。测试覆写 `api_base` 时跳过直连回退。
#[allow(clippy::too_many_arguments)]
async fn fetch_readme_text(
    client: &reqwest::Client,
    headers: &reqwest::header::HeaderMap,
    owner: &str,
    repo: &str,
    branch: &str,
    path: &str,
    api_base: Option<&str>,
    api_timeout: std::time::Duration,
) -> Option<String> {
    let canonical = format!(
        "{GITHUB_API_BASE}/repos/{}/{}/contents/{}?ref={}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        encode_path_segments(path),
        urlencoding::encode(branch)
    );
    let url = CatalogService::request_url(&canonical, api_base);
    let mut raw_headers = headers.clone();
    raw_headers.remove(ACCEPT);
    raw_headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github.v3.raw"),
    );
    use yezi_net::executor::{send, success_body, MAX_TEXT_BYTES};
    if let Ok(resp) = readme_api_get(
        client.get(&url),
        &raw_headers,
        api_timeout,
        MAX_TEXT_BYTES,
        &format!("op=readme-raw owner={owner} repo={repo}"),
    )
    .await
    {
        if resp.status().is_success() {
            let text = resp.text();
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
    }

    // 测试模式（api_base 覆写）不打真实 raw 域，避免单测外网依赖。
    if api_base.is_some_and(|b| !b.trim().is_empty()) {
        return None;
    }
    let raw_url = format!(
        "https://raw.githubusercontent.com/{}/{}/{}/{}",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch),
        encode_path_segments(path)
    );
    let req = client.get(&raw_url).header(
        reqwest::header::USER_AGENT,
        crate::forge::http::USER_AGENT_VALUE,
    );
    let resp = send(req, api_timeout, MAX_TEXT_BYTES, success_body)
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text();
    (!text.trim().is_empty()).then_some(text)
}

impl CatalogService {
    /// README 多语言变体：解析 `app_id` → 定分支 → 列根目录 → 取文本 → 清洗，
    /// 固定返回去重后最多 2 项（`zh-CN` 在前，`en-US` 在后），空 markdown 剔除。
    /// 全分支列目录失败 / 无命中时返回空数组（不断言错误，前端按空态展示）。
    pub async fn fetch_readme_variants(
        &self,
        app_id: &str,
        token: Option<&str>,
        api_base: Option<&str>,
        ttl_secs: Option<i64>,
    ) -> Result<Vec<ReadmeVariant>, String> {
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
                .get::<ReadmeText, _, Result<Vec<ReadmeVariant>, String>>();
            let result = table
                .run(key, || {
                    self.fetch_readme_variants_once(&id, token, api_base, ttl_secs)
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
    ) -> Result<Vec<ReadmeVariant>, String> {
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
        let use_cache = list_ttl > 0;

        let api_timeout = crate::github::http::api_timeout();
        let client = crate::forge::http::api_client();
        let headers = crate::github::http::token_headers(token);

        // default_branch 在 TTL 内复用，key 按 repo（大小写收敛）。
        let default_branch = if use_cache {
            if let Some(cached) = self
                .context
                .readme
                .cached_default_branch(&owner, &repo, list_ttl)
            {
                Some(cached)
            } else {
                let fetched = fetch_repo_default_branch(
                    &client,
                    &headers,
                    &owner,
                    &repo,
                    api_base,
                    api_timeout,
                )
                .await;
                if let Some(ref b) = fetched {
                    if self.context.readme.current_readme_epoch(&clean_key) == start_epoch {
                        self.context
                            .readme
                            .store_default_branch(&owner, &repo, b, list_ttl);
                    }
                }
                fetched
            }
        } else {
            fetch_repo_default_branch(&client, &headers, &owner, &repo, api_base, api_timeout).await
        };

        // 探测分支：默认分支 + HEAD 符号引用（与 detail_fetch probe_branch 同口径）。
        // 全失败调用方跳过，不 panic。
        let mut branches: Vec<String> = Vec::with_capacity(2);
        if let Some(b) = default_branch {
            branches.push(b);
        }
        if !branches.iter().any(|b| b == "HEAD") {
            branches.push("HEAD".to_string());
        }

        let mut effective_branch: Option<String> = None;
        let mut selected: Vec<(String, String)> = Vec::new();
        for branch in &branches {
            // contents 列表结果在 TTL 内复用，key 按 repo+branch。
            let paths_opt = if use_cache {
                if let Some(cached) = self
                    .context
                    .readme
                    .cached_root_paths(&owner, &repo, branch, list_ttl)
                {
                    Some(cached)
                } else {
                    let fetched = list_root_paths(
                        &client,
                        &headers,
                        &owner,
                        &repo,
                        branch,
                        api_base,
                        api_timeout,
                    )
                    .await;
                    if let Some(ref paths) = fetched {
                        if self.context.readme.current_readme_epoch(&clean_key) == start_epoch {
                            self.context
                                .readme
                                .store_root_paths(&owner, &repo, branch, paths, list_ttl);
                        }
                    }
                    fetched
                }
            } else {
                list_root_paths(
                    &client,
                    &headers,
                    &owner,
                    &repo,
                    branch,
                    api_base,
                    api_timeout,
                )
                .await
            };
            if let Some(paths) = paths_opt {
                effective_branch = Some(branch.clone());
                selected = select_readme_candidates(&paths);
                break;
            }
        }
        let Some(branch) = effective_branch else {
            return Ok(Vec::new());
        };
        if selected.is_empty() {
            return Ok(Vec::new());
        }

        // 2 路正文 join 并发：超时仍走 api_timeout，不硬编码；失败静默跳过。
        let items: Vec<(String, String)> = selected.into_iter().take(2).collect();
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let raws: Vec<((String, String), Option<String>)> = if items.len() == 1 {
            let single = items.into_iter().next().expect("len==1");
            let path = single.1.clone();
            let raw = fetch_readme_text(
                &client,
                &headers,
                &owner,
                &repo,
                &branch,
                &path,
                api_base,
                api_timeout,
            )
            .await;
            vec![(single, raw)]
        } else {
            let first = items[0].clone();
            let second = items[1].clone();
            let first_path = first.1.clone();
            let second_path = second.1.clone();
            let (raw_first, raw_second) = tokio::join!(
                fetch_readme_text(
                    &client,
                    &headers,
                    &owner,
                    &repo,
                    &branch,
                    &first_path,
                    api_base,
                    api_timeout,
                ),
                fetch_readme_text(
                    &client,
                    &headers,
                    &owner,
                    &repo,
                    &branch,
                    &second_path,
                    api_base,
                    api_timeout,
                )
            );
            vec![(first, raw_first), (second, raw_second)]
        };
        let mut out = Vec::with_capacity(raws.len());
        for ((lang, path), raw_opt) in raws {
            let Some(raw) = raw_opt else {
                continue;
            };
            // 与 detail_fetch 一致：保留 README 原文并重写图片链接。
            let markdown = Self::rewrite_readme_images(&raw, &owner, &repo);
            if markdown.trim().is_empty() {
                continue;
            }
            out.push(ReadmeVariant {
                lang,
                path,
                markdown,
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
            "/repos/o/r".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({"default_branch": "main"}).to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r/contents?ref=main".to_string(),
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
            "/repos/o/r/contents/README.zh-CN.md?ref=main".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# 你好".to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r/contents/README.md?ref=main".to_string(),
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
            .fetch_readme_variants("o/r", None, Some(&srv.base), None)
            .await
            .expect("mock fetch must succeed");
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
            "/repos/o/jb".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({"default_branch": "main"}).to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/jb/contents?ref=main".to_string(),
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
            "/repos/o/jb/contents/README.md?ref=main".to_string(),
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
            .fetch_readme_variants("o/jb", None, Some(&srv.base), None)
            .await
            .expect("mock fetch must succeed");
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
        routes.insert(
            "/repos/o/r2".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({"default_branch": "main"}).to_string(),
                honor_inm: None,
            },
        );
        // contents 刻意不注册 → 404，触发非递归 trees 回退（不带 ?recursive=1）。
        routes.insert(
            "/repos/o/r2/git/trees/main".to_string(),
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
            "/repos/o/r2/contents/README.zh.md?ref=main".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# 中文".to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r2/contents/README.md?ref=main".to_string(),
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
            .fetch_readme_variants("o/r2", None, Some(&srv.base), None)
            .await
            .expect("trees fallback must succeed");
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].lang, "zh-CN");
        assert!(!variants.iter().any(|v| v.path.contains('/')));
    }

    #[tokio::test]
    async fn test_fetch_readme_variants_trees_encodes_slash_branch_and_caps_oversized() {
        use crate::github::developer_starred::test_support::{spawn_mock, MockResp};
        use std::collections::HashMap;

        // 1. 含斜杠分支 release/1.0 必须 percent-encoding 且不带 ?recursive=1
        let mut routes = HashMap::new();
        routes.insert(
            "/repos/o/r3".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({"default_branch": "release/1.0"}).to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r3/git/trees/release%2F1.0".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: serde_json::json!({
                    "tree": [
                        {"path": "README.md", "type": "blob"},
                        {"path": "README.zh-CN.md", "type": "blob"}
                    ]
                })
                .to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r3/contents/README.zh-CN.md?ref=release%2F1.0".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# 发布版".to_string(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/repos/o/r3/contents/README.md?ref=release%2F1.0".to_string(),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: "# Release".to_string(),
                honor_inm: None,
            },
        );
        let srv = spawn_mock(routes).await;
        let svc = crate::github::CatalogService::with_items(Vec::new());
        let variants = svc
            .fetch_readme_variants("o/r3", None, Some(&srv.base), None)
            .await
            .expect("slash-named branch fallback must succeed");
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].lang, "zh-CN");

        // 2. 超大响应体（> MAX_ROOT_LIST_BYTES）在流式读取阶段即被拒绝
        let huge = "x".repeat(super::MAX_ROOT_LIST_BYTES + 64);
        let server =
            crate::test_support::serve(move |_| crate::test_support::Reply::ok(huge.clone())).await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let headers = reqwest::header::HeaderMap::new();
        let res = super::list_root_paths(
            &client,
            &headers,
            "o",
            "big",
            "main",
            Some(&server.base),
            std::time::Duration::from_secs(5),
        )
        .await;
        assert!(res.is_none(), "oversized root listing must be rejected");
    }

    #[test]
    fn readme_variants_memo_respects_ttl_min_written_at_and_invalidate() {
        let memo = super::ReadmeMemo::default();
        let id = "memo-owner/memo-repo";
        memo.invalidate_readme_cache("memo-owner", "memo-repo", id);
        let initial_epoch = memo.current_readme_epoch(id);
        memo.store_readme_variants_memo(id, &[], 3600);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());

        let before = crate::github::http::now_secs();
        let variants = vec![crate::models::ReadmeVariant {
            lang: "zh-CN".to_string(),
            path: "README.zh-CN.md".to_string(),
            markdown: "# 中文".to_string(),
        }];
        // ttl_secs = 0 不入缓存也不命中（含 branch 与 root_paths）
        memo.store_readme_variants_memo(id, &variants, 0);
        memo.store_default_branch("memo-owner", "memo-repo", "main", 0);
        memo.store_root_paths("memo-owner", "memo-repo", "main", &["README.md".into()], 0);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());
        assert!(memo
            .cached_default_branch("memo-owner", "memo-repo", 3600)
            .is_none());
        assert!(memo
            .cached_root_paths("memo-owner", "memo-repo", "main", 3600)
            .is_none());

        memo.store_readme_variants_memo(id, &variants, 3600);
        memo.store_default_branch("memo-owner", "memo-repo", "main", 3600);
        memo.store_root_paths(
            "memo-owner",
            "memo-repo",
            "main",
            &["README.md".into()],
            3600,
        );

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
            .cached_default_branch("memo-owner", "memo-repo", 3600)
            .is_none());
        assert!(memo
            .cached_root_paths("memo-owner", "memo-repo", "main", 3600)
            .is_none());

        memo.store_readme_variants_memo(id, &variants, 3600);
        memo.store_default_branch("memo-owner", "memo-repo", "main", 3600);
        memo.store_root_paths(
            "memo-owner",
            "memo-repo",
            "main",
            &["README.md".into()],
            3600,
        );
        let pre_clear_epoch = memo.current_readme_epoch(id);
        memo.clear_readme_memo_caches();
        assert!(memo.current_readme_epoch(id) > pre_clear_epoch);
        assert!(memo.cached_readme_variants_since(id, 3600, None).is_none());
        assert!(memo
            .cached_default_branch("memo-owner", "memo-repo", 3600)
            .is_none());
        assert!(memo
            .cached_root_paths("memo-owner", "memo-repo", "main", 3600)
            .is_none());

        // 空 owner/repo 兜底调用不得往 README_EPOCHS 写入 "/" 键
        let fallback_epoch = memo.current_readme_epoch("acme/fallback");
        memo.invalidate_readme_cache("", "", "acme/fallback");
        assert!(memo.current_readme_epoch("acme/fallback") > fallback_epoch);
        assert!(!memo.epochs.lock().unwrap().contains_key("/"));
    }
}

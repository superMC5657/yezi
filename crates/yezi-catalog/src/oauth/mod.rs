//! GitHub OAuth Device Flow、Star 操作及用户资料同步（仅申请 `public_repo user read:org` scope，不触碰私有仓库）。

pub mod follow;
pub mod star;

#[cfg(test)]
mod revoke_tests;
#[cfg(test)]
mod tests;

pub use follow::FollowTarget;
pub use star::{check_starred, fetch_oauth_user, star_repo, starred_api_url, unstar_repo};

use serde::{Deserialize, Serialize};

/// 未配置 Client ID 时的占位；命中它意味着 Device Flow 无法发起。
pub const OAUTH_CLIENT_ID_PLACEHOLDER: &str = "YOUR_CLIENT_ID_HERE";

/// 设置项键：覆盖内置 Client ID。
pub const SETTING_OAUTH_CLIENT_ID: &str = "github_oauth_client_id";
/// 设置项键：持久化 OAuth 访问令牌。
pub const SETTING_OAUTH_TOKEN: &str = "github_oauth_token";
/// 设置项键：持久化 OAuth 登录用户（[`OAuthUser`] JSON）。
pub const SETTING_OAUTH_USER: &str = "github_oauth_user";
/// Device Flow 申请的 scope（public_repo + user + read:org，支持 Star、GitHub Star List 管理与组织关注）。
pub const OAUTH_SCOPE: &str = "public_repo user read:org";

pub const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
pub const ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
pub const GITHUB_API_BASE: &str = "https://api.github.com";
/// L1：Device Flow 授权轮询 grant_type（RFC 8628 `device_code` 固定值）。
pub const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// A small, credential-free raster for clients that disallow remote images.
/// Account avatars never enter the application icon cache.
pub async fn account_avatar(url: &str) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use yezi_net::client_registry::{configured, PoolKind};
    let mut url = reqwest::Url::parse(url).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("avatars.githubusercontent.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    url.set_query(Some("s=96"));
    let client = configured(PoolKind::IconCdnNoRedirect, &[]).ok()?;
    let response = yezi_net::executor::send(
        client.get(url),
        std::time::Duration::from_secs(4),
        256 * 1024,
        yezi_net::executor::success_body,
    )
    .await
    .ok()?;
    let mime = yezi_model::image_sniff::sniff_image_mime(&response.body)?;
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
    .then(|| format!("data:{mime};base64,{}", STANDARD.encode(response.body)))
}

/// 读取运行期配置的 `[oauth].default_client_id`（基线来自 `config/yezi.toml`）。
pub fn default_oauth_client_id() -> String {
    crate::config::get_project_config()
        .oauth
        .default_client_id
        .clone()
}

/// 解析 OAuth Client ID：设置项覆盖优先；空值回退运行期配置中的 `default_client_id`。
pub fn resolve_oauth_client_id(settings_override: Option<&str>) -> String {
    match settings_override.map(|s| s.trim()) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => default_oauth_client_id(),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStartResult {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl From<DeviceCodeResponse> for DeviceStartResult {
    fn from(r: DeviceCodeResponse) -> Self {
        Self {
            device_code: r.device_code,
            user_code: r.user_code,
            verification_uri: r.verification_uri_complete.unwrap_or(r.verification_uri),
            expires_in: r.expires_in,
            interval: r.interval,
        }
    }
}

/// Device 轮询的归一化结果（纯状态机，可单元测试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePollOutcome {
    /// 仍在等待用户授权（`authorization_pending` / `slow_down`）。
    Pending {
        message: String,
        retry_after_increment_secs: Option<u64>,
    },
    /// 用户已授权，携带访问令牌。
    Authorized { access_token: String },
    /// 设备码过期（GitHub 侧约 15 分钟有效；需重新发起登录）。
    Expired { message: String },
    /// 用户拒绝授权。
    Denied { message: String },
    /// 失败（网络与协议错误等）。
    Error { message: String },
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct DevicePollBody {
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_description: Option<String>,
}

/// 解析 `/login/oauth/access_token` 轮询响应体为状态机结果（纯函数）。
pub fn classify_device_poll(body: &str) -> DevicePollOutcome {
    let parsed: Result<DevicePollBody, _> = serde_json::from_str(body);
    let parsed = match parsed {
        Ok(p) => p,
        Err(_) => {
            return DevicePollOutcome::Error {
                message: "授权轮询响应无法解析，请稍后重试".to_string(),
            };
        }
    };
    if let Some(token) = parsed.access_token {
        if !token.trim().is_empty() {
            return DevicePollOutcome::Authorized {
                access_token: token,
            };
        }
    }
    match parsed.error.as_deref().unwrap_or("") {
        "authorization_pending" => DevicePollOutcome::Pending {
            retry_after_increment_secs: None,
            message: "等待用户在浏览器中完成授权".to_string(),
        },
        "slow_down" => DevicePollOutcome::Pending {
            retry_after_increment_secs: Some(5),
            message: "轮询过于频繁，已自动放慢等待用户授权".to_string(),
        },
        "expired_token" => DevicePollOutcome::Expired {
            message: "设备验证码已过期，请重新开始授权".to_string(),
        },
        "access_denied" => DevicePollOutcome::Denied {
            message: "用户拒绝了授权请求".to_string(),
        },
        "" => DevicePollOutcome::Error {
            message: parsed
                .error_description
                .unwrap_or_else(|| "授权轮询失败，请稍后重试".to_string()),
        },
        other => DevicePollOutcome::Error {
            message: parsed
                .error_description
                .unwrap_or_else(|| format!("授权失败（{}），请重新开始授权", other)),
        },
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuthUser {
    pub login: String,
    pub avatar_url: String,
    pub has_list_scope: bool,
    #[serde(default)]
    pub has_org_scope: bool,
    pub is_expired: bool,
}

/// 添加到 Star 清单的结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddToListOutcome {
    Success,
    InsufficientScopes,
    OrgRestricted(String),
    Failed(String),
}

/// 标星与清单归类结果
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StarRepoOutcome {
    pub starred: bool,
    pub in_list: bool,
    pub warning: Option<String>,
}

/// 带认证通用请求：Star 与 Follow 共用（send + rate_limit 上报收敛于此）。
pub(crate) async fn authed_req(
    method: reqwest::Method,
    url: &str,
    token: &str,
    send_err: &str,
) -> Result<yezi_net::executor::HttpResponse, String> {
    let headers = star::auth_headers(token)?;
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", &headers);
    let quota_order = quota.order();
    let mut req = crate::shared_http_client()
        .request(method.clone(), url)
        .headers(headers);
    if method == reqwest::Method::PUT {
        req = req.header("Content-Length", "0");
    }
    let resp = send_api(req)
        .await
        .map_err(|e| format!("{send_err}: {e}"))?;
    quota.observe(quota_order, resp.status().as_u16(), resp.headers());
    auth_attempt.check_401(resp.status().as_u16(), "op=authenticated-github-request");
    Ok(resp)
}

/// 401/403 统一映射：文案由调用方传入，不可硬合并（各 op 的 403 语义不同）。
/// 命中返回 Err(文案)，未命中返回 Ok(()) 由调用方继续处理其他状态码。
pub(crate) fn map_auth_status(
    code: u16,
    op_ctx: &str,
    unauthorized_msg: &str,
    forbidden_msg: &str,
) -> Result<(), String> {
    if code == 401 {
        return Err(unauthorized_msg.to_string());
    }
    if code == 403 {
        let mut ev = crate::z_log::WideEvent::new("oauth", "forbidden");
        ev.field("status", 403).dev("ctx", op_ctx);
        ev.warn();
        return Err(forbidden_msg.to_string());
    }
    Ok(())
}

async fn send_api(
    req: reqwest::RequestBuilder,
) -> Result<yezi_net::executor::HttpResponse, yezi_net::executor::HttpError> {
    use yezi_net::executor::{send, success_body, MAX_API_BYTES};
    send(
        req,
        crate::github::http::api_timeout(),
        MAX_API_BYTES,
        success_body,
    )
    .await
}

/// Device Flow 共用 POST：JsonApi 预设 + json body 收敛于此，调用方自行映射 transport 错误以保留文案差异。
async fn post_oauth_json(
    url: &str,
    body: &serde_json::Value,
) -> Result<yezi_net::executor::HttpResponse, yezi_net::executor::HttpError> {
    // A redirected POST could forward the device secret to another origin.
    let req = yezi_net::client_registry::configured(
        yezi_net::client_registry::PoolKind::ForgeApiNoRedirect,
        &[],
    )
    .map_err(yezi_net::executor::HttpError::Client)?
    .post(url)
    .headers(crate::forge::http::preset_headers(
        crate::forge::http::ApiPreset::JsonApi,
        None,
        crate::forge::http::AuthScheme::Bearer,
    ))
    .json(body);
    use yezi_net::executor::{send, BodyMode};
    send(req, crate::github::http::api_timeout(), 1024 * 1024, |_| {
        BodyMode::RejectOverflow
    })
    .await
}

/// 发起 Device Flow：向 GitHub 申请 `device_code` 与用户验证码。
pub async fn request_device_code(client_id: &str) -> Result<DeviceStartResult, String> {
    let resp = post_oauth_json(
        DEVICE_CODE_URL,
        &serde_json::json!({
            "client_id": client_id,
            "scope": OAUTH_SCOPE,
        }),
    )
    .await
    .map_err(|e| {
        format!(
            "连接 GitHub 授权服务失败: {}。如遇国内网络阻断，请检查网络设置。",
            e
        )
    })?;
    if !resp.status().is_success() {
        return Err(format!(
            "申请设备验证码失败，HTTP 状态码: {}",
            resp.status()
        ));
    }
    let body: DeviceCodeResponse = resp
        .json()
        .map_err(|e| format!("解析设备验证码响应失败: {}", e))?;
    Ok(body.into())
}

/// 单次轮询授权结果；调用方按返回的 `interval` 节流。
pub async fn poll_device_once(
    client_id: &str,
    device_code: &str,
) -> Result<DevicePollOutcome, String> {
    let resp = post_oauth_json(
        ACCESS_TOKEN_URL,
        &serde_json::json!({
            "client_id": client_id,
            "device_code": device_code,
            "grant_type": DEVICE_GRANT_TYPE,
        }),
    )
    .await
    .map_err(|e| format!("连接 GitHub 授权服务失败: {}", e))?;
    if resp.status().is_server_error() {
        return Err("GitHub 授权服务暂时不可用".into());
    }
    let text = resp.text();
    Ok(classify_device_poll(&text))
}

/// 快照缺失或未标记权限范围时需实时补拉（纯谓词，可单元测试）。
/// `is_expired` 快照原样返回（前端处理重登），`has_list_scope && has_org_scope` 快照直接返回；
/// 其余情况（无快照/损坏快照/未标记完整 scope）有令牌则补拉一次。
pub fn should_refetch_oauth_user(stored: Option<&OAuthUser>) -> bool {
    match stored {
        None => true,
        Some(u) if u.is_expired => false,
        Some(u) if u.has_list_scope && u.has_org_scope => false,
        _ => true,
    }
}

/// Preserve lookup and malformed data errors instead of representing them as logout.
pub fn read_oauth_user_snapshot(
    db: &crate::db::Database,
) -> crate::AppResult<(Option<OAuthUser>, bool)> {
    let stored = db
        .get_setting(SETTING_OAUTH_USER)?
        .filter(|s| !s.trim().is_empty())
        .map(|s| serde_json::from_str(&s))
        .transpose()?;
    let has_token = db
        .get_setting(SETTING_OAUTH_TOKEN)?
        .is_some_and(|s| !s.trim().is_empty());
    Ok((stored, has_token))
}

/// 从本地 DB 读取 OAuth 用户快照及是否持有 OAuth 令牌。
pub fn load_oauth_user_snapshot(db: &crate::db::Database) -> (Option<OAuthUser>, bool) {
    let stored = db
        .get_setting(SETTING_OAUTH_USER)
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .and_then(|json| serde_json::from_str::<OAuthUser>(&json).ok());
    let has_oauth_token = db
        .get_setting(SETTING_OAUTH_TOKEN)
        .ok()
        .flatten()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    (stored, has_oauth_token)
}

/// 持久化 OAuth 登录令牌与用户快照。
pub fn save_oauth_session(
    db: &crate::db::Database,
    token: &str,
    user: Option<&OAuthUser>,
) -> crate::AppResult<()> {
    db.with_immediate_app_transaction(|| {
        db.clear_launchpad_viewer_upvotes()?;
        write_oauth_session(db, token, user)
    })
}

/// 换号时，只有新账号写入成功才能丢弃旧账号的凭据和私有缓存。
pub fn replace_oauth_session(
    context: &crate::CatalogContext,
    db: &crate::db::Database,
    token: &str,
    user: Option<&OAuthUser>,
) -> crate::AppResult<()> {
    db.with_immediate_app_transaction(|| {
        clear_oauth_session_rows(db, RevokeReason::ManualLogout)?;
        write_oauth_session(db, token, user)
    })?;
    clear_oauth_memos(context);
    Ok(())
}

fn write_oauth_session(
    db: &crate::db::Database,
    token: &str,
    user: Option<&OAuthUser>,
) -> crate::AppResult<()> {
    db.set_setting(SETTING_OAUTH_TOKEN, token)?;
    if let Some(user) = user {
        db.set_setting(SETTING_OAUTH_USER, &serde_json::to_string(user)?)?;
    } else {
        db.remove_setting(SETTING_OAUTH_USER)?;
    }
    db.advance_oauth_quota_owner()?;
    Ok(())
}

/// 持久化 OAuth 用户快照。
pub fn save_oauth_user_snapshot(db: &crate::db::Database, user: &OAuthUser) {
    if let Ok(json) = serde_json::to_string(user) {
        let _ = db.set_setting(SETTING_OAUTH_USER, &json);
    }
}

/// 读取主机令牌（裁剪空白，空串视为未配置）。
fn stored_host_token(db: &crate::db::Database, host: &str) -> rusqlite::Result<Option<String>> {
    Ok(db.get_host_token(host)?.map(|s| s.trim().to_string()))
}

fn read_token_cache(token_cache: &std::sync::Mutex<Option<String>>) -> Option<String> {
    token_cache
        .lock()
        .ok()
        .and_then(|t| t.as_deref().map(str::trim).map(str::to_string))
        .filter(|t| !t.is_empty())
}

/// 当前生效的 GitHub 令牌：内存缓存 → 持久化 OAuth 令牌（命中回填缓存）→ `github.com` 主机令牌。
pub fn resolve_github_token(
    db: &crate::db::Database,
    token_cache: &std::sync::Mutex<Option<String>>,
) -> Option<String> {
    if let Some(tok) = read_token_cache(token_cache) {
        return Some(tok);
    }
    let oauth = db
        .get_setting(SETTING_OAUTH_TOKEN)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(tok) = oauth {
        if let Ok(mut mem) = token_cache.lock() {
            *mem = Some(tok.clone());
        }
        return Some(tok);
    }
    stored_host_token(db, "github.com").ok().flatten()
}

/// 按托管源解析访问令牌：GitHub 走 [`resolve_github_token`]；其他 Forge 读 `host_tokens`。
pub fn resolve_host_token(
    db: &crate::db::Database,
    forge: crate::forge::ForgeType,
    host: &str,
    token_cache: &std::sync::Mutex<Option<String>>,
) -> Option<String> {
    if forge == crate::forge::ForgeType::GitHub {
        return resolve_github_token(db, token_cache);
    }
    stored_host_token(db, host).ok().flatten()
}

/// 会话吊销原因：决定 OAuth 用户快照的去留。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevokeReason {
    /// 用户主动登出：移除用户快照并清除 GitHub 账号画像信号。
    ManualLogout,
    /// 凭据 401 失效：用户快照标记 `is_expired`（前端提示重登），画像信号保留待重登续用。
    AuthExpired401,
}

/// 从发布记录、卡片、详情和 ETag 缓存收集已知私有仓库的规范 id。
fn collect_private_repo_ids(db: &crate::db::Database) -> rusqlite::Result<Vec<String>> {
    let mut ids = std::collections::BTreeSet::new();
    ids.extend(db.private_release_ids()?);
    for id in db.list_private_repo_card_ids()? {
        ids.insert(id.to_lowercase());
    }
    for id in db.list_private_app_detail_ids()? {
        ids.insert(id.to_lowercase());
    }
    for id in db.list_private_repo_etag_ids()? {
        ids.insert(id.to_lowercase());
    }
    Ok(ids.into_iter().collect())
}

/// 吊销 OAuth 会话（手动登出与 401 失效唯一入口），返回并回填到 `token_cache` 的回退主机令牌。
///
/// 共享清理：移除 OAuth 令牌、`/user/` 与 `/search/repositories` 前缀 ETag、广场本人顶帖态、
/// 以及所有私有仓库对应的 `app_details` 与 `/repos/{owner}/{repo}*` ETag 缓存。
/// 手动登出时清除账号画像信号和 Star 状态；401 时保留它们以便重登。
/// 手动登出或无主机令牌兜底的 401 还会清除 `@me:` Star 列表、私有富卡和私有搜索列表。
pub fn revoke_oauth_session(
    context: &crate::CatalogContext,
    db: &crate::db::Database,
    token_cache: &std::sync::Mutex<Option<String>>,
    reason: RevokeReason,
) -> Result<Option<String>, String> {
    let fallback = db
        .with_immediate_app_transaction(|| clear_oauth_session_rows(db, reason))
        .map_err(|e| e.to_string())?;
    clear_oauth_memos(context);
    *token_cache.lock().unwrap_or_else(|e| e.into_inner()) = fallback.clone();
    Ok(fallback)
}

fn clear_oauth_session_rows(
    db: &crate::db::Database,
    reason: RevokeReason,
) -> crate::AppResult<Option<String>> {
    // 先收集所有私有仓库 id，避免清除私有标记后丢失待清理的详情与 ETag。
    let private_ids = collect_private_repo_ids(db)?;
    let fallback = stored_host_token(db, "github.com")?;
    db.remove_setting(SETTING_OAUTH_TOKEN)?;
    match reason {
        RevokeReason::ManualLogout => {
            db.remove_setting(SETTING_OAUTH_USER)?;
            db.clear_github_account_signals()?;
        }
        RevokeReason::AuthExpired401 => mark_oauth_user_expired(db)?,
    }
    db.delete_etags_by_prefix("https://api.github.com/user/")?;
    db.delete_etags_by_prefix("https://api.github.com/search/repositories")?;
    db.clear_launchpad_viewer_upvotes()?;
    db.delete_private_app_details_and_ids(&private_ids)?;
    db.delete_repo_etags_for_ids(&private_ids)?;
    db.delete_release_evidence(&private_ids)?;
    if reason == RevokeReason::ManualLogout || fallback.is_none() {
        db.delete_starred_feed_cache_by_scope_prefix("@me:")?;
        db.delete_private_repo_cards()?;
        db.delete_private_search_list_cache()?;
    }
    Ok(fallback)
}

fn clear_oauth_memos(context: &crate::CatalogContext) {
    context.readme.clear_readme_memo_caches();
    context.list_cursors.clear();
    context.platform_failures.clear();
}

/// 401 失效：用户快照置 `is_expired = true`；无法解析的损坏快照直接清除。
fn mark_oauth_user_expired(db: &crate::db::Database) -> crate::AppResult<()> {
    let Some(user_json) = db.get_setting(SETTING_OAUTH_USER)? else {
        return Ok(());
    };
    match serde_json::from_str::<OAuthUser>(&user_json) {
        Ok(mut user) => {
            user.is_expired = true;
            db.set_setting(SETTING_OAUTH_USER, &serde_json::to_string(&user)?)?;
        }
        Err(e) => {
            let mut ev = crate::z_log::WideEvent::new("oauth", "user snapshot invalid");
            ev.field("reason", crate::log_support::short_reason(&e.to_string()))
                .field("action", "clear-and-relogin");
            ev.warn();
            db.remove_setting(SETTING_OAUTH_USER)?;
        }
    }
    Ok(())
}

/// 解析 GitHub Star 使用的 `owner/repo` 坐标（拒绝非 GitHub 或畸形标识）。
pub fn split_github_repo_id(app_id: &str) -> Result<(String, String), String> {
    let id = crate::forge::canonical_app_id(app_id)
        .ok_or_else(|| format!("GitHub Star 仅支持 owner/repo 仓库坐标: {}", app_id))?;
    let (owner, repo) = id
        .split_once('/')
        .ok_or_else(|| format!("GitHub Star 仅支持 owner/repo 仓库坐标: {}", app_id))?;
    if owner.is_empty() || repo.is_empty() || owner.contains(':') || repo.contains('/') {
        return Err(format!(
            "GitHub Star 仅支持 owner/repo 仓库坐标: {}",
            app_id
        ));
    }
    Ok((owner.to_string(), repo.to_string()))
}

/// Star 本地写透：更新 `user_stars` 缓存并在取消时移除画像 Star 信号；状态实际翻转时返回 `true`，
/// `adjust_launchpad_delta` 为真时按翻转方向同步广场快照 Star 计数（±1）。
pub fn apply_star_mutation(
    db: &crate::db::Database,
    owner: &str,
    repo: &str,
    starred: bool,
    adjust_launchpad_delta: bool,
) -> bool {
    let prev = db.is_starred(owner, repo).unwrap_or(false);
    let _ = db.set_starred(owner, repo, starred);
    if !starred {
        let full_name = crate::forge::canonical_app_id_from_parts(owner, repo);
        let _ = db.remove_user_repo_signal(&full_name, crate::db::RepoRelation::Starred.as_str());
    }
    if prev != starred {
        if adjust_launchpad_delta {
            let delta = if starred { 1 } else { -1 };
            let _ = db.adjust_launchpad_repo_stars(owner, repo, delta);
        }
        true
    } else {
        false
    }
}

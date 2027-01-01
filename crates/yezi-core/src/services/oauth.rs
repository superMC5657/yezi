use super::{resolve_active_github_token, resolve_oauth_client_id_from_db};
use crate::models::DevicePollResult;
use crate::AppState;

mod account;
pub use account::{AccountRequest, AccountSnapshot};

/// 登录/登出 INFO 去重窗口（毫秒）。重复点击与重入调用只产生一行 INFO，
/// 窗口内重复调用跳过日志记录，行为本身（落盘 token / 清理）不受影响。
const LOGIN_DEDUP_WINDOW_MS: u64 = 5000;
const LOGOUT_DEDUP_WINDOW_MS: u64 = 2000;

/// 同一运行时只允许最近一次设备授权继续轮询。登录或撤销都会改变凭据代际。
#[derive(Default)]
pub(crate) struct DeviceLogin {
    revision: u64,
    generation: u64,
    code: String,
    account: account::Account,
}

impl DeviceLogin {
    fn begin(state: &AppState) -> u64 {
        let mut flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
        flow.revision += 1;
        flow.generation = state.signals.auth_generation();
        flow.code.clear();
        flow.revision
    }

    fn bind(state: &AppState, revision: u64, code: &str) -> crate::AppResult<()> {
        let mut flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
        if flow.revision != revision || !state.signals.is_auth_generation(flow.generation) {
            return Err("设备授权已失效，请重新登录".into());
        }
        flow.code = code.trim().to_owned();
        Ok(())
    }

    fn active(&self, state: &AppState, code: &str) -> bool {
        !code.is_empty() && self.code == code && state.signals.is_auth_generation(self.generation)
    }
}

/// 开始 Device Flow：返回用户验证码与浏览器授权地址（UI 展示二维码/链接并轮询）。
pub async fn oauth_device_start(
    state: &AppState,
) -> crate::AppResult<crate::oauth::DeviceStartResult> {
    let client_id = resolve_oauth_client_id_from_db(state);
    if client_id.trim().is_empty() || client_id == crate::oauth::OAUTH_CLIENT_ID_PLACEHOLDER {
        return Err("尚未配置 GitHub OAuth Client ID，请在「设置」中填写后重试".into());
    }
    let revision = DeviceLogin::begin(state);
    let result = crate::oauth::request_device_code(&client_id)
        .await
        .inspect_err(|e| {
            let mut ev = crate::z_log::WideEvent::new("oauth", "device start failed");
            ev.field("reason", crate::log_support::short_reason(e));
            ev.warn();
        })?;
    DeviceLogin::bind(state, revision, &result.device_code)?;
    Ok(result)
}

/// 轮询 Device Flow 授权结果（UI 按返回 `interval` 节流调用）。
/// `pending` 继续轮询；`authorized` 已持久化令牌+用户；`error` 停止并提示。
pub async fn oauth_device_poll(
    state: &AppState,
    device_code: String,
) -> crate::AppResult<DevicePollResult> {
    state
        .scope(oauth_device_poll_inner(state, device_code))
        .await
}

async fn oauth_device_poll_inner(
    state: &AppState,
    device_code: String,
) -> crate::AppResult<DevicePollResult> {
    let code = device_code.trim().to_string();
    if code.is_empty() {
        return Err("设备验证码不能为空".into());
    }
    let client_id = resolve_oauth_client_id_from_db(state);
    poll_device_with(
        state,
        &code,
        None,
        crate::oauth::poll_device_once(&client_id, &code),
        async |token: &str| crate::oauth::fetch_oauth_user(token).await.ok(),
        async |token: String, generation| {
            crate::probe_and_announce_rate_limit_with(Some(&state.signals), Some(&token)).await;
            if state.signals.is_auth_generation(generation) {
                crate::recommend::spawn_github_affinity_sync(
                    std::sync::Arc::clone(&state.db),
                    std::sync::Arc::clone(&state.events),
                    state.signals.clone(),
                    token,
                );
            }
        },
    )
    .await
}

fn expired_login() -> DevicePollResult {
    DevicePollResult {
        retry_after_increment_secs: None,
        status: "expired".into(),
        message: None,
    }
}

async fn poll_device_with(
    state: &AppState,
    code: &str,
    expected: Option<u64>,
    poll: impl std::future::Future<Output = Result<crate::oauth::DevicePollOutcome, String>>,
    profile: impl AsyncFnOnce(&str) -> Option<crate::oauth::OAuthUser>,
    after_login: impl AsyncFnOnce(String, u64),
) -> crate::AppResult<DevicePollResult> {
    let revision = {
        let flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
        if !flow.active(state, code) || expected.is_some_and(|id| id != flow.revision) {
            return Ok(expired_login());
        }
        flow.revision
    };
    let attempt = state.social_request(false);
    let outcome = poll.await.inspect_err(|_| {
        crate::z_log::WideEvent::new("oauth", "poll failed").warn();
    })?;
    {
        let flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
        if flow.revision != revision || !flow.active(state, code) {
            return Ok(expired_login());
        }
    }
    match outcome {
        crate::oauth::DevicePollOutcome::Authorized { access_token } => {
            let clean_token = access_token.trim().to_string();
            let user = profile(&clean_token).await;
            let generation = {
                // 开始新授权、退出与提交都不能插入最终校验和清理之间。
                let db = state.db()?;
                let mut flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
                if flow.revision != revision
                    || !flow.active(state, code)
                    || attempt.check(&db).is_err()
                    || (expected.is_some() && !flow.account.can_commit())
                {
                    return Ok(expired_login());
                }
                // A switch cannot be confirmed with an unknown identity.
                if expected.is_some() && user.is_none() {
                    return Ok(DevicePollResult {
                        retry_after_increment_secs: None,
                        status: "error".into(),
                        message: None,
                    });
                }
                flow.code.clear();
                commit_login(state, &db, &clean_token, user.as_ref())?;
                if expected.is_some() {
                    flow.authorized(state, &db);
                }
                state.signals.auth_generation()
            };
            // 登录成功：只记 GitHub login 用户名，不记 token/device_code/user_code。
            if state
                .signals
                .net()
                .allow_oauth_info(true, crate::now_ms(), LOGIN_DEDUP_WINDOW_MS)
            {
                let mut ev = crate::z_log::WideEvent::new("oauth", "login ok");
                if let Some(ref u) = user {
                    ev.field("user", &u.login);
                }
                ev.info();
            }
            after_login(clean_token, generation).await;
            if !state.signals.is_auth_generation(generation) {
                return Ok(expired_login());
            }
            Ok(DevicePollResult {
                retry_after_increment_secs: None,
                status: "authorized".to_string(),
                message: None,
            })
        }
        crate::oauth::DevicePollOutcome::Pending {
            message,
            retry_after_increment_secs,
        } => Ok(DevicePollResult {
            retry_after_increment_secs,
            status: "pending".to_string(),
            message: Some(message),
        }),
        crate::oauth::DevicePollOutcome::Expired { message } => Ok(DevicePollResult {
            retry_after_increment_secs: None,
            status: "expired".to_string(),
            message: Some(message),
        }),
        crate::oauth::DevicePollOutcome::Denied { message } => Ok(DevicePollResult {
            retry_after_increment_secs: None,
            status: "denied".to_string(),
            message: Some(message),
        }),
        crate::oauth::DevicePollOutcome::Error { message } => {
            crate::z_log::WideEvent::new("oauth", "poll failed").warn();
            Ok(DevicePollResult {
                retry_after_increment_secs: None,
                status: "error".to_string(),
                message: Some(message),
            })
        }
    }
}

#[cfg(test)]
pub(crate) fn store_oauth_login(
    state: &AppState,
    clean_token: &str,
    user: Option<&crate::oauth::OAuthUser>,
) -> crate::AppResult<()> {
    let db = state.db()?;
    commit_login(state, &db, clean_token, user)
}

fn commit_login(
    state: &AppState,
    db: &crate::db::Database,
    clean_token: &str,
    user: Option<&crate::oauth::OAuthUser>,
) -> crate::AppResult<()> {
    state
        .social_clock
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .reset();
    let _ = db.clear_launchpad_viewer_upvotes();
    let previous = crate::oauth::load_oauth_user_snapshot(db).0;
    let previous_token = crate::oauth::resolve_github_token(db, &state.github_token);
    let switching = match previous.as_ref().zip(user) {
        Some((old, new)) => !old.login.eq_ignore_ascii_case(&new.login),
        None => {
            (previous.is_some() || previous_token.is_some())
                && previous_token.as_deref() != Some(clean_token)
        }
    };
    let fallback = if switching {
        // A replacement login must not expose the outgoing account's private state.
        Some(crate::oauth::revoke_oauth_session(
            &state.catalog.context,
            db,
            &state.github_token,
            crate::oauth::RevokeReason::ManualLogout,
        )?)
    } else {
        None
    };
    if let Err(error) = crate::oauth::save_oauth_session(db, clean_token, user) {
        if let Some(fallback) = fallback {
            state
                .signals
                .replace_oauth_session_with_fallback(None, fallback.as_deref());
            #[cfg(yezi_desktop)]
            state.plugin_session_changed();
        }
        return Err(error);
    }
    state.signals.replace_oauth_session(Some(clean_token));
    #[cfg(yezi_desktop)]
    state.plugin_session_changed();
    if let Ok(mut token) = state.github_token.lock() {
        *token = Some(clean_token.to_owned());
    }
    state.login_notice.notify_one();
    Ok(())
}

/// 当前 OAuth 登录用户；未登录或快照无效返回 null（过期快照原样返回，`is_expired` 供 UI 处理重登）。
pub async fn get_oauth_user(state: &AppState) -> crate::AppResult<Option<crate::oauth::OAuthUser>> {
    get_oauth_user_with(state, |token| async move {
        crate::oauth::fetch_oauth_user(&token).await
    })
    .await
}

pub(crate) async fn get_oauth_user_with<F, Fut>(
    state: &AppState,
    fetch_user: F,
) -> crate::AppResult<Option<crate::oauth::OAuthUser>>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<crate::oauth::OAuthUser, String>>,
{
    let (stored, is_oauth) = {
        let db = state.db()?;
        match crate::oauth::read_oauth_user_snapshot(&db) {
            Err(crate::AppError::Json(_))
                if db
                    .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)?
                    .is_some_and(|token| !token.trim().is_empty()) =>
            {
                (None, true)
            }
            other => other?,
        }
    };
    if !crate::oauth::should_refetch_oauth_user(stored.as_ref()) {
        return Ok(stored);
    }
    state
        .scope(async move {
            // 有令牌但缺用户快照或快照未标记权限范围时实时补拉一次
            if is_oauth {
                let session = state.social_request(false);
                if let Some(token) = session.token.clone() {
                    let result = fetch_user(token).await;
                    let db = state.db()?;
                    let has_oauth = db
                        .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)?
                        .is_some_and(|token| !token.trim().is_empty());
                    if !has_oauth || session.check(&db).is_err() {
                        let (current, _) = crate::oauth::read_oauth_user_snapshot(&db)?;
                        return if has_oauth && current.is_none() {
                            Err(crate::AppError::new("OAuth user snapshot unavailable"))
                        } else {
                            Ok(current)
                        };
                    }
                    match result {
                        Ok(user) => {
                            crate::oauth::save_oauth_user_snapshot(&db, &user);
                            if stored
                                .as_ref()
                                .is_none_or(|old| !old.login.eq_ignore_ascii_case(&user.login))
                            {
                                #[cfg(yezi_desktop)]
                                state.plugin_session_changed();
                            }
                            return Ok(Some(user));
                        }
                        Err(e) => {
                            let mut ev = crate::z_log::WideEvent::new("oauth", "refresh failed");
                            ev.field("reason", crate::log_support::short_reason(&e));
                            ev.warn();
                            let (current, _) = crate::oauth::read_oauth_user_snapshot(&db)?;
                            return current.map(Some).ok_or_else(|| {
                                crate::AppError::new("OAuth user snapshot unavailable")
                            });
                        }
                    }
                }
            }
            if is_oauth && stored.is_none() {
                return Err(crate::AppError::new("OAuth user snapshot unavailable"));
            }
            Ok(stored)
        })
        .await
}

pub(crate) fn revoke_manual_oauth_session(state: &AppState) -> crate::AppResult<Option<String>> {
    let db = state.db()?;
    revoke_locked(state, &db)
}

fn revoke_locked(state: &AppState, db: &crate::db::Database) -> crate::AppResult<Option<String>> {
    state
        .social_clock
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .reset();
    let fallback = crate::oauth::revoke_oauth_session(
        &state.catalog.context,
        db,
        &state.github_token,
        crate::oauth::RevokeReason::ManualLogout,
    )?;
    state
        .signals
        .replace_oauth_session_with_fallback(None, fallback.as_deref());
    #[cfg(yezi_desktop)]
    state.plugin_session_changed();
    Ok(fallback)
}

pub async fn oauth_logout(state: &AppState) -> crate::AppResult<bool> {
    let fallback_pat = revoke_manual_oauth_session(state)?;
    if state
        .signals
        .net()
        .allow_oauth_info(false, crate::now_ms(), LOGOUT_DEDUP_WINDOW_MS)
    {
        crate::z_log::WideEvent::new("oauth", "logout ok").info();
    }
    state.notify_affinity_updated();
    crate::probe_and_announce_rate_limit_with(Some(&state.signals), fallback_pat.as_deref()).await;
    Ok(true)
}

/// A confirmed viewer flag is independent of the optional repository count.
/// A successful idempotent PUT/DELETE never implies a numeric delta.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RepositoryStar {
    pub starred: bool,
    pub stars: Option<u64>,
    pub warning: Option<String>,
    pub in_list: bool,
}

pub async fn repository_star(
    state: &AppState,
    app_id: String,
    desired: Option<bool>,
) -> crate::AppResult<RepositoryStar> {
    use crate::github::discussions::{fetch_pulse_batch_authed, DiscussionClient, PulseTarget};
    let (owner, repo) = crate::oauth::split_github_repo_id(&app_id)?;
    let request = state.social_request(false);
    let token = request
        .token
        .as_deref()
        .ok_or_else(|| "请先完成 GitHub 登录".to_string())?;
    let mut warning = None;
    let mut in_list = false;
    let key = crate::forge::canonical_app_id_from_parts(&owner, &repo);
    if desired.is_none() {
        request.reserve_read(key.clone());
    }
    let outcome = match desired {
        Some(true) => {
            let result = state
                .scope(crate::oauth::star_repo(token, &owner, &repo))
                .await?;
            warning = result.warning;
            in_list = result.in_list;
            Some(result.starred)
        }
        Some(false) => {
            state
                .scope(crate::oauth::unstar_repo(token, &owner, &repo))
                .await?;
            Some(false)
        }
        None => None,
    };
    let client = crate::shared_http_client();
    let fresh = state
        .scope(fetch_pulse_batch_authed(
            DiscussionClient {
                client: &client,
                api_base: crate::github::GITHUB_API_BASE,
                token,
            },
            &[PulseTarget {
                id: key.clone(),
                owner: owner.clone(),
                repo: repo.clone(),
                is_github: true,
                discussion_repo: String::new(),
                discussion_number: 0,
            }],
        ))
        .await
        .ok()
        .and_then(|mut rows| rows.pop());
    let starred = match fresh
        .as_ref()
        .and_then(|row| row.viewer_has_starred)
        .or(outcome)
    {
        Some(value) => value,
        None => {
            state
                .scope(crate::oauth::check_starred(token, &owner, &repo))
                .await?
        }
    };
    let stars = fresh.and_then(|row| row.stars);
    let changed = {
        let db = state.db()?;
        request.check(&db)?;
        if desired.is_none() && !request.current(&key) {
            return Err("Repository star changed".into());
        }
        request.publish(key);
        if let Some(count) = stars {
            let _ = db.set_launchpad_repo_stars(&owner, &repo, count);
        }
        crate::oauth::apply_star_mutation(&db, &owner, &repo, starred, false)
    };
    if changed {
        state.notify_affinity_updated();
    }
    Ok(RepositoryStar {
        starred,
        stars,
        warning,
        in_list,
    })
}

pub async fn star_app(
    state: &AppState,
    app_id: String,
) -> crate::AppResult<crate::oauth::StarRepoOutcome> {
    let r = repository_star(state, app_id, Some(true)).await?;
    Ok(crate::oauth::StarRepoOutcome {
        starred: r.starred,
        in_list: r.in_list,
        warning: r.warning,
    })
}

pub async fn unstar_app(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    Ok(!repository_star(state, app_id, Some(false)).await?.starred)
}

pub async fn fetch_starred_status(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    Ok(repository_star(state, app_id, None).await?.starred)
}

async fn mutate_github_follow(
    state: &AppState,
    username: &str,
    is_org: bool,
    follow: bool,
) -> crate::AppResult<bool> {
    let dev = crate::github::validate_github_username(username)?;
    let token =
        resolve_active_github_token(state).ok_or_else(|| "请先完成 GitHub 登录".to_string())?;
    state
        .scope(crate::oauth::FollowTarget::from_is_org(is_org).set_following(&token, dev, follow))
        .await?;
    Ok(true)
}

pub async fn check_github_following(
    state: &AppState,
    username: String,
    is_org: bool,
) -> crate::AppResult<bool> {
    let dev = crate::github::validate_github_username(&username)?;
    let Some(token) = resolve_active_github_token(state) else {
        return Ok(false);
    };
    Ok(state
        .scope(crate::oauth::FollowTarget::from_is_org(is_org).check(&token, dev))
        .await?)
}

pub async fn follow_github_user(
    state: &AppState,
    username: String,
    is_org: bool,
) -> crate::AppResult<bool> {
    mutate_github_follow(state, &username, is_org, true).await
}

pub async fn unfollow_github_user(
    state: &AppState,
    username: String,
    is_org: bool,
) -> crate::AppResult<bool> {
    mutate_github_follow(state, &username, is_org, false).await
}

#[cfg(test)]
mod device_tests {
    use super::*;
    use crate::oauth::{DevicePollOutcome, OAuthUser};

    fn user(login: &str) -> OAuthUser {
        OAuthUser {
            login: login.into(),
            avatar_url: String::new(),
            has_list_scope: true,
            has_org_scope: true,
            is_expired: false,
        }
    }

    fn start(state: &AppState, code: &str) {
        DeviceLogin::bind(state, DeviceLogin::begin(state), code).unwrap();
    }

    async fn authorize(state: &AppState, code: &str, during_profile: impl FnOnce()) -> String {
        poll_device_with(
            state,
            code,
            None,
            async {
                Ok(DevicePollOutcome::Authorized {
                    access_token: "fixture-a".into(),
                })
            },
            async |_| {
                during_profile();
                Some(user("alice"))
            },
            async |_, _| {},
        )
        .await
        .unwrap()
        .status
    }

    #[tokio::test]
    async fn device_code_cannot_cross_logout_or_a_new_authorization() {
        let state = AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        let pending_start = DeviceLogin::begin(&state);
        revoke_manual_oauth_session(&state).unwrap();
        assert!(DeviceLogin::bind(&state, pending_start, "late").is_err());
        start(&state, "first");
        let pending = poll_device_with(
            &state,
            "first",
            None,
            async {
                Ok(DevicePollOutcome::Pending {
                    message: "pending".into(),
                    retry_after_increment_secs: None,
                })
            },
            async |_| panic!("unexpected profile"),
            async |_, _| panic!("unexpected login"),
        )
        .await
        .unwrap();
        assert_eq!(pending.status, "pending");
        revoke_manual_oauth_session(&state).unwrap();
        assert_eq!(
            authorize(&state, "first", || panic!("old code")).await,
            "expired"
        );
        start(&state, "second");
        assert_eq!(
            authorize(&state, "second", || start(&state, "third")).await,
            "expired"
        );
        assert_eq!(
            authorize(&state, "third", || {
                revoke_manual_oauth_session(&state).unwrap();
            })
            .await,
            "expired"
        );
        assert!(state.social_request(false).token.is_none());
        assert!(crate::oauth::load_oauth_user_snapshot(&state.db().unwrap())
            .0
            .is_none());
    }

    #[tokio::test]
    async fn logout_during_poll_or_quota_probe_cannot_report_login_success() {
        let state = AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        for logout_during_poll in [true, false] {
            start(&state, "old");
            let receipt = poll_device_with(
                &state,
                "old",
                None,
                async {
                    if logout_during_poll {
                        revoke_manual_oauth_session(&state).unwrap();
                    }
                    Ok(DevicePollOutcome::Authorized {
                        access_token: "alice".into(),
                    })
                },
                async |_| {
                    assert!(!logout_during_poll);
                    Some(user("alice"))
                },
                async |_, _| {
                    revoke_manual_oauth_session(&state).unwrap();
                },
            )
            .await
            .unwrap();
            assert_eq!(receipt.status, "expired");
            assert!(state.social_request(false).token.is_none());
        }
    }

    async fn assert_vote_identity(state: &AppState, expected: &str) {
        use crate::test_support::{serve_concurrent, Reply};
        let server = serve_concurrent(|req| async move {
            if req.contains("addUpvote") {
                Reply::ok(r#"{"data":{"addUpvote":{"subject":{"id":"D_8","upvoteCount":5,"viewerHasUpvoted":true}}}}"#)
            } else {
                Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_8","locked":false,"viewerCanUpvote":true}}}}"#)
            }
        }).await;
        let mut service = crate::services::launchpad::discussions(state);
        service.api_base = &server.base;
        service.client = reqwest::Client::builder().no_proxy().build().unwrap();
        service
            .toggle_upvote("o/r", 8, Some("D_8"), false)
            .await
            .unwrap();
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[1].contains("addUpvote"));
        for request in requests {
            assert!(request
                .to_ascii_lowercase()
                .contains(&format!("authorization: bearer {expected}")));
        }
    }

    #[tokio::test]
    async fn late_device_login_preserves_viewer_data_and_reauthorization_uses_current_identity() {
        let state = AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        start(&state, "alice");
        let status = authorize(&state, "alice", || {
            store_oauth_login(&state, "fixture-b", Some(&user("bob"))).unwrap();
            state
                .db()
                .unwrap()
                .record_launchpad_upvote("o/r", 7, "D_7", 4, true, crate::now_secs())
                .unwrap();
        })
        .await;
        assert_eq!(status, "expired");
        assert_eq!(
            authorize(&state, "alice", || panic!("old code")).await,
            "expired"
        );
        let viewer = state.social_request(false);
        {
            let db = state.db().unwrap();
            viewer.check(&db).unwrap();
            assert_eq!(viewer.token.as_deref(), Some("fixture-b"));
            assert_eq!(
                crate::oauth::load_oauth_user_snapshot(&db).0.unwrap().login,
                "bob"
            );
            assert_eq!(
                db.get_launchpad_discussion_state("o/r", 7)
                    .unwrap()
                    .unwrap()
                    .viewer_has_upvoted,
                Some(true)
            );
        }
        assert_vote_identity(&state, "fixture-b").await;
        for _ in 0..2 {
            start(&state, "reauthorize");
            assert_eq!(authorize(&state, "reauthorize", || {}).await, "authorized");
            assert_eq!(
                state.social_request(false).token.as_deref(),
                Some("fixture-a")
            );
            assert!(viewer.check(&state.db().unwrap()).is_err());
            assert_vote_identity(&state, "fixture-a").await;
        }
    }
}

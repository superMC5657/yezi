use super::{resolve_active_github_token, resolve_oauth_client_id_from_db};
use crate::models::DevicePollResult;
use crate::AppState;

/// 登录/登出 INFO 去重窗口（毫秒）。重复点击与重入调用只产生一行 INFO，
/// 窗口内重复调用跳过日志记录，行为本身（落盘 token / 清理）不受影响。
const LOGIN_DEDUP_WINDOW_MS: u64 = 5000;
const LOGOUT_DEDUP_WINDOW_MS: u64 = 2000;

/// 开始 Device Flow：返回用户验证码与浏览器授权地址（UI 展示二维码/链接并轮询）。
pub async fn oauth_device_start(
    state: &AppState,
) -> crate::AppResult<crate::oauth::DeviceStartResult> {
    let client_id = resolve_oauth_client_id_from_db(state);
    if client_id.trim().is_empty() || client_id == crate::oauth::OAUTH_CLIENT_ID_PLACEHOLDER {
        return Err("尚未配置 GitHub OAuth Client ID，请在「设置」中填写后重试".into());
    }
    Ok(crate::oauth::request_device_code(&client_id)
        .await
        .inspect_err(|e| {
            let mut ev = crate::z_log::WideEvent::new("oauth", "device start failed");
            ev.field("reason", crate::log_support::short_reason(e));
            ev.warn();
        })?)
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
    let outcome = crate::oauth::poll_device_once(&client_id, &code)
        .await
        .inspect_err(|e| {
            let mut ev = crate::z_log::WideEvent::new("oauth", "poll failed");
            ev.field("reason", crate::log_support::short_reason(e));
            ev.warn();
        })?;
    match outcome {
        crate::oauth::DevicePollOutcome::Authorized { access_token } => {
            let clean_token = access_token.trim().to_string();
            let user = crate::oauth::fetch_oauth_user(&clean_token).await.ok();
            store_oauth_login(state, &clean_token, user.as_ref())?;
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
            crate::probe_and_announce_rate_limit_with(Some(&state.signals), Some(&clean_token))
                .await;
            crate::recommend::spawn_github_affinity_sync(
                std::sync::Arc::clone(&state.db),
                std::sync::Arc::clone(&state.events),
                state.signals.clone(),
                clean_token,
            );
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
            let mut ev = crate::z_log::WideEvent::new("oauth", "poll failed");
            ev.field("reason", crate::log_support::short_reason(&message));
            ev.warn();
            Ok(DevicePollResult {
                retry_after_increment_secs: None,
                status: "error".to_string(),
                message: Some(message),
            })
        }
    }
}

/// Commit the login and its request generation under the same lock used for
/// revocation. Publish the generation before exposing the new in-memory token.
pub(crate) fn store_oauth_login(
    state: &AppState,
    clean_token: &str,
    user: Option<&crate::oauth::OAuthUser>,
) -> crate::AppResult<()> {
    let db = state.db()?;
    state
        .social_clock
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .reset();
    let _ = db.clear_launchpad_viewer_upvotes();
    let previous = crate::oauth::load_oauth_user_snapshot(&db).0;
    let previous_token = crate::oauth::resolve_github_token(&db, &state.github_token);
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
            &db,
            &state.github_token,
            crate::oauth::RevokeReason::ManualLogout,
        )?)
    } else {
        None
    };
    if let Err(error) = crate::oauth::save_oauth_session(&db, clean_token, user) {
        if let Some(fallback) = fallback {
            state
                .signals
                .replace_oauth_session_with_fallback(None, fallback.as_deref());
        }
        return Err(error);
    }
    state.signals.replace_oauth_session(Some(clean_token));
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
    state
        .social_clock
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .reset();
    let fallback = crate::oauth::revoke_oauth_session(
        &state.catalog.context,
        &db,
        &state.github_token,
        crate::oauth::RevokeReason::ManualLogout,
    )?;
    state
        .signals
        .replace_oauth_session_with_fallback(None, fallback.as_deref());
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

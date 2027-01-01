//! A resumable projection of the shared device flow. The caller may wake the
//! runtime at any time, but only the runtime can issue and settle a poll.
use super::{poll_device_with, revoke_locked, DeviceLogin, PollContract};
use crate::db::Database;
use crate::oauth::{self, DevicePollOutcome, DeviceStartResult, OAuthUser};
use crate::{AppResult, AppState};
use std::time::Duration;
use tokio::time::Instant;

#[cfg(test)]
mod tests;

const MAX_FAILURES: u8 = 10;
const VERIFY: &str = "https://github.com/login/device";
// Only an interrupted-attempt flag survives process death. No codes, pending
// writes, deadlines or origin routes are ever restored from disk.
const PENDING: &str = "oauth_device_pending";

// A Client ID is public. Never treat a pasted GitHub credential as one.
fn public_id(id: &str) -> bool {
    !id.is_empty()
        && id != oauth::OAUTH_CLIENT_ID_PLACEHOLDER
        && id.len() <= 128
        && !id.starts_with("github_pat_")
        && !(id.starts_with("gh") && id.as_bytes().get(3) == Some(&b'_'))
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

#[derive(serde::Deserialize)]
#[serde(
    tag = "action",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AccountRequest {
    Read,
    Refresh {
        generation: u64,
    },
    Start {
        client_id: String,
        generation: u64,
        attempt: u64,
    },
    Poll {
        attempt: u64,
    },
    Abort {
        generation: u64,
        attempt: u64,
    },
    Cancel {
        attempt: u64,
    },
    Logout {
        generation: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Anonymous,
    SignedIn,
    Offline,
    Expired,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountFlow {
    Idle,
    Starting,
    Waiting,
    Authorized,
    Denied,
    Expired,
    Failed,
    Network,
    Storage,
    InvalidClient,
    Interrupted,
}

#[derive(serde::Serialize)]
pub struct AccountSnapshot {
    pub generation: u64,
    pub attempt: u64,
    pub status: AccountStatus,
    pub user: Option<OAuthUser>,
    pub client_id: String,
    pub flow: AccountFlow,
    pub user_code: Option<String>,
    pub verification_uri: Option<&'static str>,
    pub retry_ms: Option<u64>,
    pub failures: u8,
}

#[derive(Default)]
pub(super) struct Account {
    phase: Phase,
    read: u64,
    offline: bool,
    avatar: String,
}

#[derive(Default)]
enum Phase {
    #[default]
    Cold,
    Starting,
    Waiting(Challenge),
    // A tripped breaker keeps only what the user can still see.
    Stopped {
        user_code: String,
        deadline: Instant,
    },
    End(AccountFlow),
}

struct Challenge {
    client: String,
    user_code: String,
    deadline: Instant,
    next: Instant,
    interval: Duration,
    polling: bool,
    failures: u8,
}

impl Challenge {
    fn new(client: String, code: &DeviceStartResult) -> Option<Self> {
        let (left, right) = code.user_code.split_once('-')?;
        if ![left, right].iter().all(|s| {
            s.len() == 4
                && s.bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        }) || code.device_code.trim().is_empty()
            || code.device_code.trim() == code.user_code
            || code.verification_uri.split('?').next() != Some(VERIFY)
            || code.expires_in == 0
        {
            return None;
        }
        let now = Instant::now();
        let interval = Duration::from_secs(code.interval.max(1));
        Some(Self {
            client,
            user_code: code.user_code.clone(),
            deadline: now.checked_add(Duration::from_secs(code.expires_in))?,
            next: now.checked_add(interval)?,
            interval,
            polling: false,
            failures: 0,
        })
    }

    fn retry_ms(&self) -> u64 {
        let next = if self.polling {
            Instant::now() + Duration::from_secs(1)
        } else {
            self.next
        };
        next.min(self.deadline)
            .saturating_duration_since(Instant::now())
            .as_millis()
            .clamp(1, 60_000) as u64
    }
}

impl Account {
    pub(super) fn can_commit(&self) -> bool {
        matches!(&self.phase, Phase::Waiting(c) if c.polling && Instant::now() < c.deadline)
    }
}

impl DeviceLogin {
    fn end(&mut self, db: &Database, reason: AccountFlow) {
        self.code.clear();
        self.account.phase = if db.remove_setting(PENDING).is_err() {
            Phase::End(AccountFlow::Storage)
        } else if let (AccountFlow::Network, Phase::Waiting(c)) = (reason, &mut self.account.phase)
        {
            Phase::Stopped {
                user_code: std::mem::take(&mut c.user_code),
                deadline: c.deadline,
            }
        } else {
            Phase::End(reason)
        };
    }

    pub(super) fn authorized(&mut self, state: &AppState, db: &Database) {
        self.generation = state.signals.auth_generation();
        self.account = Account::default();
        self.end(db, AccountFlow::Authorized);
    }

    fn sync(&mut self, state: &AppState, db: &Database) -> AppResult<()> {
        let generation = state.signals.auth_generation();
        if matches!(self.account.phase, Phase::Cold) {
            self.generation = generation;
            self.account.phase = Phase::End(if db.get_setting(PENDING)?.is_some() {
                AccountFlow::Interrupted
            } else {
                AccountFlow::Idle
            });
        } else if self.generation != generation {
            self.generation = generation;
            self.account = Account::default();
            self.end(db, AccountFlow::Idle);
        }
        if matches!(&self.account.phase,
            Phase::Waiting(Challenge { deadline, .. }) | Phase::Stopped { deadline, .. }
                if Instant::now() >= *deadline
        ) {
            self.end(db, AccountFlow::Expired);
        }
        Ok(())
    }

    fn snapshot(&self, state: &AppState, db: &Database) -> AppResult<AccountSnapshot> {
        let (mut user, status) = match oauth::read_oauth_user_snapshot(db) {
            Ok((None, false)) => (None, AccountStatus::Anonymous),
            Ok((Some(user), false)) if user.is_expired => (Some(user), AccountStatus::Expired),
            Ok((Some(user), true)) if !user.is_expired => {
                let token = db.get_setting(oauth::SETTING_OAUTH_TOKEN)?;
                if state.signals.active_auth_generation(token.as_deref()) != Some(self.generation) {
                    (None, AccountStatus::Unavailable)
                } else {
                    (
                        Some(user),
                        if self.account.offline {
                            AccountStatus::Offline
                        } else {
                            AccountStatus::SignedIn
                        },
                    )
                }
            }
            _ => (None, AccountStatus::Unavailable),
        };
        if let Some(u) = &mut user {
            u.avatar_url.clone_from(&self.account.avatar);
        }
        let mut result = AccountSnapshot {
            generation: self.generation,
            attempt: self.revision,
            status,
            user,
            client_id: db
                .get_setting(oauth::SETTING_OAUTH_CLIENT_ID)?
                .filter(|id| public_id(id))
                .unwrap_or_default(),
            flow: AccountFlow::Idle,
            user_code: None,
            verification_uri: None,
            retry_ms: None,
            failures: 0,
        };
        match &self.account.phase {
            Phase::Cold => unreachable!(),
            Phase::Starting => {
                result.flow = AccountFlow::Starting;
                result.retry_ms = Some(1000);
            }
            Phase::Waiting(c) => {
                result.flow = AccountFlow::Waiting;
                result.user_code = Some(c.user_code.clone());
                result.verification_uri = Some(VERIFY);
                result.retry_ms = Some(c.retry_ms());
                result.failures = c.failures;
            }
            Phase::Stopped {
                user_code,
                deadline,
            } => {
                result.flow = AccountFlow::Network;
                result.user_code = Some(user_code.clone());
                result.verification_uri = Some(VERIFY);
                result.failures = MAX_FAILURES;
                // The only remaining wake-up is a local read at expiry.
                let remaining = deadline.saturating_duration_since(Instant::now());
                result.retry_ms = Some(remaining.as_millis().clamp(1, i32::MAX as u128) as u64);
            }
            Phase::End(reason) => result.flow = *reason,
        }
        Ok(result)
    }
}

// Keep the same lock order as the desktop login commit. Never hold either
// lock over transport, avatar decoding, or an OS interaction.
fn locked<T>(
    state: &AppState,
    f: impl FnOnce(&mut DeviceLogin, &Database) -> AppResult<T>,
) -> AppResult<T> {
    let db = state.db()?;
    let mut flow = state.device_login.lock().unwrap_or_else(|e| e.into_inner());
    flow.sync(state, &db)?;
    f(&mut flow, &db)
}

impl crate::services::OAuthFacade {
    pub async fn mobile_account(&self, request: AccountRequest) -> AppResult<AccountSnapshot> {
        let tasks = self.state.signals.tasks();
        let _admission = tasks
            .admit_durable()
            .ok_or_else(|| crate::AppError::new("session stopped"))?;
        let stop = tasks.cancellation();
        tokio::select! {
            biased;
            _ = stop.cancelled() => Err(crate::AppError::new("session stopped")),
            result = self.state.scope(dispatch(&self.state, request)) => result,
        }
    }

    pub fn verification(&self, attempt: u64) -> Option<(String, String)> {
        locked(&self.state, |flow, _| {
            Ok(match &flow.account.phase {
                Phase::Waiting(c) if attempt == flow.revision => {
                    Some((c.user_code.clone(), VERIFY.to_owned()))
                }
                _ => None,
            })
        })
        .ok()
        .flatten()
    }
}

async fn dispatch(state: &AppState, request: AccountRequest) -> AppResult<AccountSnapshot> {
    match request {
        AccountRequest::Read => {}
        AccountRequest::Start {
            client_id,
            generation,
            attempt,
        } => {
            start(state, generation, attempt, client_id.trim(), async |id| {
                oauth::request_device_code(id).await
            })
            .await?
        }
        AccountRequest::Poll { attempt } => {
            tick(
                state,
                attempt,
                async |id, code| oauth::poll_device_once(id, code).await,
                async |token| oauth::fetch_oauth_user(token).await.ok(),
            )
            .await?
        }
        // Abort identifies the Start input, even if the two IPC calls arrive out of order.
        AccountRequest::Abort {
            generation,
            attempt,
        } => locked(state, |flow, db| {
            if flow.generation != generation {
                return Ok(());
            }
            if flow.revision == attempt
                && !matches!(flow.account.phase, Phase::Starting | Phase::Waiting(_))
            {
                flow.revision += 1;
            }
            if attempt.checked_add(1) == Some(flow.revision) {
                flow.end(db, AccountFlow::Idle);
            }
            Ok(())
        })?,
        AccountRequest::Cancel { attempt } => locked(state, |flow, db| {
            if flow.revision == attempt {
                flow.end(db, AccountFlow::Idle);
            }
            Ok(())
        })?,
        AccountRequest::Logout { generation } => {
            let changed = locked(state, |flow, db| {
                if generation != flow.generation {
                    return Ok(false);
                }
                flow.end(db, AccountFlow::Idle);
                revoke_locked(state, db)?;
                Ok(true)
            })?;
            if changed {
                state.notify_affinity_updated();
            }
        }
        AccountRequest::Refresh { generation } => {
            refresh(state, generation, async |token| {
                let user = oauth::fetch_oauth_user(token).await.ok()?;
                let (avatar, _) = tokio::join!(
                    oauth::account_avatar(&user.avatar_url),
                    crate::probe_and_announce_rate_limit_with(Some(&state.signals), Some(token))
                );
                Some((user, avatar))
            })
            .await?
        }
    }
    locked(state, |flow, db| flow.snapshot(state, db))
}

async fn refresh(
    state: &AppState,
    generation: u64,
    fetch: impl AsyncFnOnce(&str) -> Option<(OAuthUser, Option<String>)>,
) -> AppResult<()> {
    let Some((token, read)) = locked(state, |flow, db| {
        let token = db
            .get_setting(oauth::SETTING_OAUTH_TOKEN)?
            .filter(|s| !s.trim().is_empty());
        if generation != flow.generation
            || token.is_none()
            || state.signals.active_auth_generation(token.as_deref()) != Some(generation)
        {
            return Ok(None);
        }
        flow.account.read += 1;
        Ok(token.map(|t| (t, flow.account.read)))
    })?
    else {
        return Ok(());
    };
    let result = state.signals.scope_request(generation, fetch(&token)).await;
    locked(state, |flow, db| {
        if flow.generation != generation
            || flow.account.read != read
            || state.signals.active_auth_generation(Some(&token)) != Some(generation)
            || db.get_setting(oauth::SETTING_OAUTH_TOKEN)?.as_ref() != Some(&token)
        {
            return Ok(());
        }
        flow.account.offline = result.is_none();
        if let Some((user, avatar)) = result {
            db.set_setting(oauth::SETTING_OAUTH_USER, &serde_json::to_string(&user)?)?;
            if let Some(image) = avatar {
                flow.account.avatar = image;
            }
        }
        Ok(())
    })
}

async fn start(
    state: &AppState,
    generation: u64,
    attempt: u64,
    custom: &str,
    fetch: impl AsyncFnOnce(&str) -> Result<DeviceStartResult, String>,
) -> AppResult<()> {
    let Some((revision, client)) = locked(state, |flow, db| {
        if flow.revision != attempt
            || flow.generation != generation
            || matches!(flow.account.phase, Phase::Starting | Phase::Waiting(_))
        {
            return Ok(None);
        }
        flow.revision += 1;
        let id = oauth::resolve_oauth_client_id(Some(custom));
        if !public_id(&id) {
            flow.end(db, AccountFlow::InvalidClient);
            return Ok(None);
        }
        if db
            .with_immediate_app_transaction(|| {
                db.set_setting(oauth::SETTING_OAUTH_CLIENT_ID, custom)?;
                db.set_setting(PENDING, "1")?;
                Ok(())
            })
            .is_err()
        {
            flow.end(db, AccountFlow::Storage);
            return Ok(None);
        }
        flow.account.phase = Phase::Starting;
        Ok(Some((flow.revision, id)))
    })?
    else {
        return Ok(());
    };
    let result = fetch(&client).await;
    locked(state, |flow, db| {
        if flow.revision == revision && matches!(flow.account.phase, Phase::Starting) {
            match result {
                Ok(code) => match Challenge::new(client, &code) {
                    Some(challenge) => {
                        flow.code = code.device_code.trim().to_owned();
                        flow.account.phase = Phase::Waiting(challenge);
                    }
                    None => flow.end(db, AccountFlow::Failed),
                },
                Err(_) => flow.end(db, AccountFlow::Network),
            }
        }
        Ok(())
    })
}

async fn tick(
    state: &AppState,
    revision: u64,
    poll: impl AsyncFnOnce(&str, &str) -> Result<DevicePollOutcome, String>,
    profile: impl AsyncFnOnce(&str) -> Option<OAuthUser>,
) -> AppResult<()> {
    let Some((client, code, generation)) = locked(state, |flow, _| {
        if let Phase::Waiting(c) = &mut flow.account.phase {
            if flow.revision == revision && !c.polling && Instant::now() >= c.next {
                c.polling = true;
                return Ok(Some((c.client.clone(), flow.code.clone(), flow.generation)));
            }
        }
        Ok(None)
    })?
    else {
        return Ok(());
    };
    let mut network = false;
    let result = state
        .signals
        .scope_request(
            generation,
            poll_device_with(
                state,
                &code,
                PollContract::Session { revision },
                async { poll(&client, &code).await.inspect_err(|_| network = true) },
                profile,
                async |_, _| {},
            ),
        )
        .await;
    locked(state, |flow, db| {
        if flow.revision != revision {
            return Ok(());
        }
        let Phase::Waiting(c) = &mut flow.account.phase else {
            return Ok(());
        };
        c.polling = false;
        match result {
            Err(_) if network => {
                c.failures += 1;
                if c.failures >= MAX_FAILURES {
                    flow.end(db, AccountFlow::Network);
                    return Ok(());
                }
            }
            Err(_) => {
                flow.end(db, AccountFlow::Storage);
                return Ok(());
            }
            Ok(response) if response.status == "pending" => {
                c.failures = 0;
                c.interval +=
                    Duration::from_secs(response.retry_after_increment_secs.unwrap_or_default());
            }
            Ok(response) => {
                flow.end(
                    db,
                    match response.status.as_str() {
                        "denied" => AccountFlow::Denied,
                        "expired" => AccountFlow::Expired,
                        _ => AccountFlow::Failed,
                    },
                );
                return Ok(());
            }
        }
        c.next = Instant::now().checked_add(c.interval).unwrap_or(c.deadline);
        Ok(())
    })
}

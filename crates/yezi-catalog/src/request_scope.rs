//! Bind a reusable HTTP read and its eventual database writes to one authority.
use crate::{db::Database, forge::ForgeType, CatalogHost, RuntimeSignals};

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) struct CredentialKey {
    scope: Option<(u64, u64)>,
    fingerprint: Option<String>,
}
impl CredentialKey {
    pub(crate) fn explicit(signals: Option<&RuntimeSignals>, token: Option<&str>) -> Self {
        Self {
            scope: signals.map(|s| (s.instance_id(), s.auth_generation())),
            fingerprint: digest(token),
        }
    }

    pub(crate) fn current(token: Option<&str>) -> Self {
        Self {
            scope: RuntimeSignals::scoped().map(|s| (s.instance_id(), s.request_generation())),
            fingerprint: digest(token),
        }
    }

    pub(crate) fn is_current(&self) -> bool {
        let scope = RuntimeSignals::scoped().map(|s| (s.instance_id(), s.auth_generation()));
        self.scope == scope
    }
}

fn digest(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| yezi_model::sha256_digest_hex(s.as_bytes()))
}

/// In-memory credential for one authoritative set of network reads. Do
/// not use its key as a persisted cache key or put the credential in diagnostics.
#[derive(Clone)]
pub struct RequestCredential {
    key: CredentialKey,
    token: Option<String>,
    forge: ForgeType,
    host: String,
}

impl RequestCredential {
    pub fn github(state: &dyn CatalogHost) -> crate::AppResult<Self> {
        Self::capture(state, ForgeType::GitHub, "github.com")
    }

    /// Resolve the coordinate's host and session together before a direct lookup.
    pub fn for_repository(
        state: &dyn CatalogHost,
        coord: &crate::forge::UniversalRepoCoord,
    ) -> crate::AppResult<Self> {
        Self::capture(state, coord.forge, &coord.host)
    }

    pub(crate) fn capture(
        state: &dyn CatalogHost,
        forge: ForgeType,
        host: &str,
    ) -> crate::AppResult<Self> {
        // Core changes a session, its generation and cached token under this lock.
        let db = state.db()?;
        let token = crate::oauth::resolve_host_token(&db, forge, host, state.github_token_slot());
        let key = CredentialKey::explicit(Some(state.signals()), token.as_deref());
        Ok(Self {
            key,
            token,
            forge,
            host: host.to_owned(),
        })
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// Generation captured with the token under the host's database lock.
    pub fn auth_generation(&self) -> u64 {
        self.key.scope.expect("captured from a host").1
    }

    pub(crate) fn key(&self) -> CredentialKey {
        self.key.clone()
    }

    pub async fn scope<F: std::future::Future>(
        &self,
        signals: &RuntimeSignals,
        future: F,
    ) -> F::Output {
        let (instance, generation) = self.key.scope.expect("captured from a host");
        assert_eq!(
            signals.instance_id(),
            instance,
            "credential used with another runtime"
        );
        signals.scope_request(generation, future).await
    }

    pub fn check(&self, state: &dyn CatalogHost, db: &Database) -> Result<(), String> {
        let token =
            crate::oauth::resolve_host_token(db, self.forge, &self.host, state.github_token_slot());
        if CredentialKey::explicit(Some(state.signals()), token.as_deref()) == self.key {
            Ok(())
        } else {
            Err("登录会话已更改，忽略旧请求结果".to_owned())
        }
    }

    pub fn check_current(&self, state: &dyn CatalogHost) -> Result<(), String> {
        let db = state.db()?;
        self.check(state, &db)
    }
}

tokio::task_local! { static MEMO_SCOPE: CredentialKey; }

pub(crate) async fn memo_scope<F: std::future::Future>(key: CredentialKey, future: F) -> F::Output {
    MEMO_SCOPE.scope(key, future).await
}

pub(crate) fn memo_prefix() -> String {
    let key = MEMO_SCOPE
        .try_with(Clone::clone)
        .unwrap_or_else(|_| CredentialKey::current(None));
    let Some((instance, epoch)) = key.scope else {
        return String::new();
    };
    format!(
        "{instance}:{epoch}:{}|",
        key.fingerprint.as_deref().unwrap_or("")
    )
}

pub(crate) fn payload_id(payload: Option<&str>) -> Option<String> {
    payload.map(|payload| yezi_model::sha256_digest_hex(payload.as_bytes()))
}

//! The two shells can identify cached content, but cannot supply plugin text.
use crate::{
    db::Database,
    events::{CoreEvent, EventHub},
    runtime::CoreRuntime,
    AppState,
};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};
pub use yezi_plugins::{
    Access, Action, ApiKey, CatalogEntry, CatalogPage, CatalogResult, Change, Command, Diagnostic,
    DownloadProgress, Error, Field, Grant, Input, Installed, Kind, Manifest, MarketInfo,
    MarketNotice, MarketRestriction, MarketState, Offer, OfferAction, OfferIcon, Package,
    Permissions, Preview, Prompt, PublicApp, Publication, Reference, Reply, Result, ResultType,
    RuntimeInfo, RuntimeState, SelectionRow, Setting, SettingKind, Settings, Setup, Shelves,
    Snapshot, Source,
};
use yezi_plugins::{Events, Evidence, Plugins, Policy, Provider};

#[cfg(feature = "test-isolated-config")]
pub mod fixtures;
#[cfg(test)]
mod tests;

mod selection;

struct Content(Weak<AppState>);
struct Revisions(Weak<EventHub>);

impl Events for Revisions {
    fn changed(&self, revision: u64) {
        if let Some(events) = self.0.upgrade() {
            events.emit(CoreEvent::PluginsChanged(revision))
        }
    }
}

impl Provider for Content {
    fn project(&self, ids: &[String]) -> Result<yezi_plugins::SelectionEvidence> {
        selection::project(self.0.upgrade().ok_or(Error::Cancelled)?.as_ref(), ids)
    }

    fn search(
        &self,
        current: &str,
        query: &str,
        start: usize,
        limit: usize,
    ) -> Result<CatalogPage> {
        selection::search(
            self.0.upgrade().ok_or(Error::Cancelled)?.as_ref(),
            current,
            query,
            start,
            limit,
        )
    }

    fn resolve(&self, reference: &Reference) -> Result<Evidence> {
        resolve(
            self.0.upgrade().ok_or(Error::Cancelled)?.as_ref(),
            reference,
        )
    }
}

#[derive(Clone)]
pub struct PluginFacade {
    state: Weak<AppState>,
    service: Arc<Plugins>,
    runtime: tokio::runtime::Handle,
}

fn default_plugin_resources() -> PathBuf {
    if cfg!(debug_assertions) {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins");
    }
    let Ok(exe) = std::env::current_exe() else {
        return PathBuf::new();
    };
    #[cfg(target_os = "macos")]
    if let Some(contents) = exe.parent().and_then(|p| p.parent()) {
        return contents.join("Resources/plugins");
    }
    #[cfg(target_os = "linux")]
    if let (Some(prefix), Some(name)) = (exe.parent().and_then(|p| p.parent()), exe.file_name()) {
        return prefix.join("lib").join(name).join("plugins");
    }
    exe.with_file_name("plugins")
}

impl PluginFacade {
    pub(crate) fn new(
        state: &Arc<AppState>,
        runtime: tokio::runtime::Handle,
        resources: Option<PathBuf>,
        policy: Policy,
    ) -> Self {
        let bundled = resources.unwrap_or_else(default_plugin_resources);
        let service = Arc::new(Plugins::new(
            state.data_dir.clone(),
            state.channel.as_str(),
            bundled,
            policy,
            Arc::new(Content(Arc::downgrade(state))),
            Arc::new(Revisions(Arc::downgrade(&state.events))),
        ));
        let _ = state.plugin_session.set(Arc::downgrade(&service));
        Self {
            service,
            state: Arc::downgrade(state),
            runtime,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.service.snapshot()
    }
    pub fn revision(&self) -> u64 {
        self.service.revision()
    }

    /// Enter this client's network context and keep accepted package writes tracked through shutdown.
    pub async fn dispatch(&self, action: Action) -> Result<Reply> {
        let state = self.state.upgrade().ok_or(Error::Cancelled)?;
        let service = self.service.clone();
        let admission = state
            .signals
            .tasks()
            .admit_durable()
            .ok_or(Error::Cancelled)?;
        admission
            .spawn(&self.runtime, async move {
                state.scope(service.dispatch(action)).await
            })
            .await
            .map_err(|_| Error::Host)?
    }

    pub(crate) async fn shutdown(&self) {
        self.service.shutdown().await;
    }
}

impl CoreRuntime {
    /// Preflight only. The provider repeats every check at dispatch and result delivery.
    pub fn plugin_reference(&self, reference: Reference) -> Result<Reference> {
        resolve(&self.state, &reference)?;
        Ok(reference)
    }
}

impl AppState {
    pub(crate) fn plugin_session_changed(&self) {
        if let Some(service) = self.plugin_session.get().and_then(Weak::upgrade) {
            service.session_changed()
        }
    }
}

fn account(state: &AppState, db: &Database) -> Result<(String, u64)> {
    let (user, has_token) =
        crate::oauth::read_oauth_user_snapshot(db).map_err(|_| Error::Identity)?;
    let saved = db
        .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)
        .map_err(|_| Error::Identity)?;
    let active = state.github_token.lock().map_err(|_| Error::Identity)?;
    let generation = state
        .signals
        .active_auth_generation(active.as_deref())
        .ok_or(Error::Identity)?;
    match user {
        Some(user)
            if has_token
                && !user.is_expired
                && saved.as_deref() == active.as_deref()
                && yezi_model::github_meta::is_valid_github_username(&user.login) =>
        {
            Ok((
                format!("github:{}", user.login.to_ascii_lowercase()),
                generation,
            ))
        }
        None if !has_token && active.is_none() => Ok(("anonymous".into(), generation)),
        _ => Err(Error::Identity),
    }
}

fn resolve(state: &AppState, reference: &Reference) -> Result<Evidence> {
    if state.signals.tasks().cancellation().is_cancelled() {
        return Err(Error::Cancelled);
    }
    let db = state.db().map_err(|_| Error::Io)?;
    let (account, generation) = account(state, &db)?;
    let session = format!("{}:{generation}", state.signals.instance_id());
    let app = &reference.app_id;
    if crate::forge::canonical_app_id(app).as_ref() != Some(app) || app.contains(':') {
        return Err(Error::MissingEvidence);
    }
    let source = state
        .catalog
        .get_repo_coordinates(app)
        .map_err(|_| Error::MissingEvidence)?;
    if !app.eq_ignore_ascii_case(&format!("{}/{}", source.owner, source.repo)) {
        return Err(Error::Stale);
    }
    let freshness = Freshness {
        now: crate::now_secs(),
        ttl: db.get_detail_cache_ttl_minutes() * 60,
    };
    let (repo, text) = match reference.kind {
        Kind::Readme => (app.clone(), readme(&db, reference, &freshness)?),
        Kind::Changelog => changelog(state, &db, reference, &freshness)?,
    };
    if text.trim().is_empty() || crate::sha256_digest_hex(text.as_bytes()) != reference.digest {
        return Err(Error::Stale);
    }
    verify_public(&db, &repo, &freshness)?;
    if state.signals.active_auth_generation(
        state
            .github_token
            .lock()
            .map_err(|_| Error::Identity)?
            .as_deref(),
    ) != Some(generation)
    {
        return Err(Error::Identity);
    }
    Ok(Evidence {
        text,
        repo,
        account,
        session,
    })
}

struct Freshness {
    now: i64,
    ttl: i64,
}
impl Freshness {
    fn contains(&self, at: i64) -> bool {
        at > 0 && at <= self.now && self.now - at < self.ttl
    }
}

fn readme(db: &Database, reference: &Reference, freshness: &Freshness) -> Result<String> {
    let app = &reference.app_id;
    if reference.release_id.is_some() || reference.tag.is_some() {
        return Err(Error::MissingEvidence);
    }
    let detail = db
        .get_app_detail(app, None)
        .map_err(|_| Error::Io)?
        .ok_or(Error::MissingEvidence)?;
    if !detail.cached_at.is_some_and(|at| freshness.contains(at))
        || detail.is_stale == Some(true)
        || detail.is_private
        || detail.core.forge.as_deref() != Some("github")
        || detail.core.forge_host.as_deref() != Some("github.com")
        || !format!("{}/{}", detail.core.owner, detail.core.repo).eq_ignore_ascii_case(app)
    {
        return Err(Error::Stale);
    }
    let text = if reference.language.is_empty() {
        detail.readme_markdown
    } else {
        let mut variants = detail
            .readme_variants
            .into_iter()
            .flatten()
            .filter(|v| v.lang == reference.language);
        let variant = variants.next().ok_or(Error::MissingEvidence)?;
        if variants.next().is_some() {
            return Err(Error::Stale);
        }
        variant.markdown
    };

    Ok(text)
}

fn changelog(
    state: &AppState,
    db: &Database,
    reference: &Reference,
    freshness: &Freshness,
) -> Result<(String, String)> {
    let app = &reference.app_id;
    let (item, checked) = db
        .cached_update_with_time(app)
        .map_err(|_| Error::Io)?
        .ok_or(Error::MissingEvidence)?;
    if !freshness.contains(checked) || !reference.language.is_empty() {
        return Err(Error::Stale);
    }
    let installed = db
        .get_installed_app(app)
        .map_err(|_| Error::Io)?
        .ok_or(Error::MissingEvidence)?;
    let rule = db.get_rule(app).map_err(|_| Error::Io)?;
    let mut visible =
        super::updates_check::filter_cached_updates(vec![installed], rule.as_slice(), vec![item]);
    let item = visible.pop().ok_or(Error::Stale)?;
    let target = item.release_target.as_ref().ok_or(Error::MissingEvidence)?;
    let repo = db.release_source(app).map_err(|_| Error::Io)?;
    let coords = state
        .catalog
        .get_release_coordinates(app)
        .map_err(|_| Error::MissingEvidence)?;
    if !repo.eq_ignore_ascii_case(&format!("{}/{}", coords.owner, coords.repo))
        || !target.repo.eq_ignore_ascii_case(&repo)
        || target.app_id != *app
        || target.id.trim().is_empty()
        || target.tag.trim().is_empty()
        || target.tag != item.latest_version
        || reference.release_id.as_ref() != Some(&target.id)
        || reference.tag.as_ref() != Some(&target.tag)
        || db
            .has_private_repository_evidence(app)
            .map_err(|_| Error::Io)?
    {
        return Err(Error::Stale);
    }
    if let Some(current) = db.release_evidence(app).map_err(|_| Error::Io)? {
        if current.tag != reference.tag
            || current
                .release_id
                .as_ref()
                .is_some_and(|id| id != &target.id)
        {
            return Err(Error::Stale);
        }
    }
    // The release body can change without a new tag or release id.
    for (raw, at) in db.latest_release_payloads(&repo).map_err(|_| Error::Io)? {
        if at < checked {
            continue;
        }
        let release: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| Error::MissingEvidence)?;
        let id = release["node_id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| release["id"].as_u64().map(|n| n.to_string()));
        if release["draft"] == true
            || release["prerelease"] == true
            || id.as_ref() != Some(&target.id)
            || release["tag_name"].as_str() != Some(target.tag.as_str())
            || release["body"].as_str() != Some(item.changelog.as_str())
        {
            return Err(Error::Stale);
        }
    }
    if let Some(detail) = db
        .get_app_detail(app, Some(freshness.ttl))
        .map_err(|_| Error::Io)?
    {
        if detail.cached_at.is_some_and(|at| at >= checked)
            && detail.release.as_ref().is_some_and(|release| {
                !release.repo.eq_ignore_ascii_case(&repo)
                    || release.id != reference.release_id
                    || detail.core.latest_version != target.tag
                    || detail.changelog != item.changelog
            })
        {
            return Err(Error::Stale);
        }
    }

    Ok((repo, item.changelog.clone()))
}

fn verify_public(db: &Database, repo: &str, freshness: &Freshness) -> Result<()> {
    if !visibility(db, repo, freshness)? {
        return Err(Error::MissingEvidence);
    }
    Ok(())
}

/// Missing fresh metadata is distinct from evidence contradicting a public source.
fn visibility(db: &Database, repo: &str, freshness: &Freshness) -> Result<bool> {
    if db
        .has_private_repository_evidence(repo)
        .map_err(|_| Error::Io)?
    {
        return Err(Error::Denied);
    }
    let mut verified = false;
    for (raw, checked) in db.repository_metadata(repo).map_err(|_| Error::Io)? {
        let meta: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| Error::MissingEvidence)?;
        if !meta["full_name"]
            .as_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(repo))
            || meta
                .get("private")
                .is_some_and(|value| value.as_bool() != Some(false))
            || meta
                .get("visibility")
                .is_some_and(|value| value.as_str() != Some("public"))
        {
            return Err(Error::Denied);
        }
        if freshness.contains(checked)
            && (meta["private"] == false || meta["visibility"] == "public")
        {
            verified = true
        }
    }
    Ok(verified)
}

use super::*;
use crate::{package as pkg, runtime::Runtime};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{Mutex as Gate, RwLock};
use yezi_model::now_secs;

type Registry = Map<String, Installed>;
// Generation changes invalidate old grants even when removing the grant file fails.
type SavedGrants = Map<String, Vec<Grant>>;
struct Pending {
    preview: Preview,
    path: PathBuf,
    expires: Instant,
    created: Option<std::time::SystemTime>,
}
struct Permit {
    id: String,
    request: String,
    reference: Reference,
    locale: String,
    session: String,
    repo: String,
    generation: String,
    expires: Instant,
    grant: Grant,
    epoch: u64,
    granted: bool,
}
#[derive(Default)]
struct State {
    registry: Registry,
    verified_dev: Map<String, (Package, Settings)>,
    previews: HashMap<String, Pending>,
    permits: HashMap<String, Permit>,
    jobs: HashMap<String, (String, CancellationToken, u64)>,
    gates: HashMap<String, Arc<Gate<()>>>,
    changing: Option<String>,
    epoch: u64,
    closed: bool,
    registry_unreadable: bool,
    revocation_pending: bool,
    diagnostics: Vec<Diagnostic>,
}
impl State {
    fn record(&mut self, policy: &Policy, diagnostic: Diagnostic) {
        self.diagnostics.insert(0, diagnostic);
        self.diagnostics.truncate(policy.diagnostics);
    }
    fn fallback(&self, id: &str, old: &Installed) -> Option<(Package, Settings)> {
        let (package, settings) = self.verified_dev.get(id)?;
        let effective = if package.digest == old.package.digest {
            &old.settings
        } else {
            settings
        };
        Some((package.clone(), effective.clone()))
    }

    fn gate(&mut self, id: &str) -> Arc<Gate<()>> {
        self.gates.entry(id.into()).or_default().clone()
    }
    fn active(&self, id: &str) -> Result<&Installed> {
        if self.closed || self.changing.as_deref() == Some(id) {
            return Err(Error::Stale);
        }
        let plugin = self.registry.get(id).ok_or(Error::Disabled)?;
        if plugin.paused.is_some() {
            return Err(Error::Paused);
        }
        if !plugin.enabled {
            return Err(Error::Disabled);
        }
        Ok(plugin)
    }
    fn cancel(&mut self, id: Option<&str>) {
        self.permits.retain(|_, p| id.is_some_and(|i| i != p.id));
        for (key, c, _) in self.jobs.values() {
            if id.is_none_or(|id| id == key) {
                c.cancel()
            }
        }
    }
    fn register(
        &mut self,
        id: &str,
        request: &str,
        p: &Policy,
        epoch: u64,
    ) -> Result<CancellationToken> {
        validate_request(request)?;
        if self.closed || self.jobs.len() >= p.queue || self.jobs.contains_key(request) {
            return Err(Error::Busy);
        }
        let cancel = CancellationToken::new();
        self.jobs
            .insert(request.into(), (id.into(), cancel.clone(), epoch));
        Ok(cancel)
    }
}
fn validate_request(s: &str) -> Result<()> {
    if (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(())
    } else {
        Err(Error::Protocol)
    }
}
pub(crate) struct Inner {
    root: PathBuf,
    bundled: PathBuf,
    p: Arc<Policy>,
    provider: Arc<dyn Provider>,
    notify: Arc<dyn Fn() + Send + Sync>,
    revision: Arc<AtomicU64>,
    state: Mutex<State>,
    changes: Gate<()>,
    maintenance: RwLock<()>,
    pub(crate) runtime: Arc<Runtime>,
}
#[derive(Clone)]
pub struct Plugins(pub(crate) Arc<Inner>);
impl Plugins {
    pub fn new(
        data_dir: PathBuf,
        channel: &str,
        bundled_dir: PathBuf,
        policy: Policy,
        provider: Arc<dyn Provider>,
        events: Arc<dyn Events>,
    ) -> Self {
        let root = data_dir
            .join("plugins")
            .join(if matches!(channel, "stable" | "preview") {
                channel.to_owned()
            } else {
                digest(channel.as_bytes())
            });
        let revision = Arc::new(AtomicU64::new(0));
        let count = revision.clone();
        let notify = Arc::new(move || events.changed(count.fetch_add(1, Ordering::AcqRel) + 1));
        let p = Arc::new(policy);
        let runtime = Arc::new(Runtime::new(
            root.join("runtime"),
            p.clone(),
            notify.clone(),
        ));
        let read_registry = match fs::read(root.join("registry.json")) {
            Ok(bytes) => serde_json::from_slice::<Registry>(&bytes).map_err(|_| Error::Integrity),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::new()),
            Err(_) => Err(Error::Io),
        };
        let registry_unreadable = read_registry.is_err();
        let mut registry = read_registry.unwrap_or_default();
        let pending = root.join("revocation.pending");
        let revocation_pending = pending.try_exists().unwrap_or(true);
        let mut saved: SavedGrants = (!revocation_pending)
            .then(|| fs::read(root.join("grants.json")).ok())
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for item in registry.values_mut() {
            if revocation_pending {
                item.generation = nonce();
            }
            item.grants = saved.remove(&item.generation).unwrap_or_default();
            item.grants.retain(|g| g.duration == Access::Always);
        }
        registry.retain(|id, item| {
            item.package.source != Source::Development && id == &pkg::identity(&item.package)
        });
        let state = State {
            registry_unreadable,
            revocation_pending,
            registry,
            ..Default::default()
        };
        let service = Self(Arc::new(Inner {
            root,
            bundled: bundled_dir,
            p,
            provider,
            notify,
            revision,
            state: Mutex::new(state),
            changes: Gate::new(()),
            maintenance: RwLock::new(()),
            runtime,
        }));
        if revocation_pending {
            service.revoke_saved(&mut service.lock());
        }
        service
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }
    fn notify(&self) {
        (self.0.notify)()
    }
    fn persist(&self, records: &Registry) -> Result<()> {
        let mut durable = records.clone();
        durable.retain(|_, p| p.package.source != Source::Development);
        for plugin in durable.values_mut() {
            plugin.grants.clear()
        }
        atomic(&self.0.root.join("registry.json"), &encode(&durable))
    }
    fn save_grants(&self, records: &Registry) -> Result<()> {
        let grants: SavedGrants = records
            .values()
            .filter_map(|item| {
                let saved: Vec<_> = item
                    .grants
                    .iter()
                    .filter(|g| g.duration == Access::Always)
                    .cloned()
                    .collect();
                (!saved.is_empty()).then(|| (item.generation.clone(), saved))
            })
            .collect();
        let path = self.0.root.join("grants.json");
        if grants.is_empty() {
            return match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::Io),
                _ => Ok(()),
            };
        }
        atomic(&path, &encode(&grants))
    }
    pub fn revision(&self) -> u64 {
        self.0.revision.load(Ordering::Acquire)
    }
    pub fn session_changed(&self) {
        let mut s = self.lock();
        s.epoch += 1;
        s.cancel(None);
        if let Some(host) = self.0.runtime.current() {
            host.invalidate();
        }
        if !s.registry_unreadable && s.registry.is_empty() && !s.revocation_pending {
            return;
        }
        for item in s.registry.values_mut() {
            item.grants.clear();
            item.generation = nonce();
        }
        self.revoke_saved(&mut s);
        drop(s);
        self.notify()
    }
    fn revoke_saved(&self, s: &mut State) {
        // The registry and the grant store must both match to restore consent.
        let pending = self.0.root.join("revocation.pending");
        let cleared = self.save_grants(&s.registry).is_ok();
        let rotated = !s.registry_unreadable && self.persist(&s.registry).is_ok();
        s.revocation_pending = !cleared && !rotated;
        if s.revocation_pending {
            let _ = atomic(&pending, b"revoked");
        } else {
            let _ = fs::remove_file(pending);
        }
    }
    pub async fn shutdown(&self) {
        {
            let mut s = self.lock();
            if s.revocation_pending {
                self.revoke_saved(&mut s);
            }
            s.closed = true;
            s.cancel(None);
            s.previews.clear();
            for i in s.registry.values_mut() {
                i.grants.retain(|g| g.duration == Access::Always)
            }
        }
        let _maintenance = self.0.maintenance.write().await;
        let _ = self.0.runtime.close(false).await;
    }
    fn bundled(&self) -> Vec<String> {
        let path = &self.0.bundled;
        if !path.is_absolute() || !pkg::regular(path).is_ok_and(|m| m.is_dir()) {
            return vec![];
        }
        let mut names: Vec<_> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let name = path.file_stem()?.to_str()?;
                (path.extension()? == "zip"
                    && name.split('.').all(key)
                    && pkg::regular(&path).is_ok_and(|m| m.is_file()))
                .then(|| name.to_owned())
            })
            .collect();
        names.sort();
        names
    }
    pub fn snapshot(&self) -> Snapshot {
        let revision = self.revision();
        let bundled = self.bundled();
        let runtime = self.0.runtime.snapshot();
        let mut s = self.lock();
        s.diagnostics
            .retain(|d| now_secs() - d.at <= self.0.p.retention_seconds as i64);
        Snapshot {
            storage_error: s.revocation_pending || s.registry_unreadable,
            revision,
            bundled,
            runtime,
            plugins: s.registry.clone(),
            diagnostics: s.diagnostics.clone(),
            development: cfg!(debug_assertions),
        }
    }
    fn effective_settings(&self, package: &Package, old: Option<&Installed>) -> Result<Settings> {
        let saved = if let Some(item) = old {
            item.settings.clone()
        } else {
            match fs::read(pkg::path(&self.0.root, package).join("settings.json")) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::Storage)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::new(),
                Err(_) => return Err(Error::Io),
            }
        };
        Ok(package.manifest.migrate(&saved))
    }
    fn preview(&self, path: PathBuf, source: Source) -> Result<Reply> {
        let p = &self.0.p;
        let created = pkg::regular(&path)?.created().ok();
        let package = pkg::inspect(&pkg::bytes(&path, &source, p)?, source, p)?;
        let id = pkg::identity(&package);
        let mut s = self.lock();
        let current = s.registry.get(&id).cloned();
        if let Some(old) = &current {
            if old.purge_pending {
                return Err(Error::Storage);
            }
            if !pkg::same(&old.package, &package) {
                return Err(Error::Identity);
            }
            if package.source != Source::Development {
                let old = semver::Version::parse(&old.package.manifest.version)
                    .map_err(|_| Error::Integrity)?;
                let new = semver::Version::parse(&package.manifest.version)
                    .map_err(|_| Error::InvalidPackage)?;
                if new <= old {
                    return Err(Error::Identity);
                }
            }
        }
        s.previews.retain(|_, v| v.expires > Instant::now());
        if s.previews.len() >= p.queue {
            return Err(Error::Busy);
        }
        let preview = Preview {
            settings: self.effective_settings(&package, current.as_ref())?,
            id,
            token: nonce(),
            package,
            current,
        };
        s.previews.insert(
            preview.token.clone(),
            Pending {
                preview: preview.clone(),
                path,
                created,
                expires: Instant::now() + Duration::from_secs(p.preview_seconds),
            },
        );
        Ok(Reply::Preview(Box::new(preview)))
    }
    async fn change(&self, action: Action) -> Result<Reply> {
        let _serial = self.0.changes.lock().await;
        if self.lock().registry_unreadable {
            return Err(Error::Io);
        }
        let root = &self.0.root;
        let p = &self.0.p;
        let mut purge = false;
        let (id, next) = match action {
            Action::Install { token, enable } => {
                let pending = self.lock().previews.remove(&token).ok_or(Error::Expired)?;
                if pending.expires <= Instant::now() {
                    return Err(Error::Expired);
                }
                let Preview {
                    id,
                    package,
                    current,
                    settings,
                    ..
                } = pending.preview;
                let old = self.lock().registry.get(&id).cloned();
                if old.as_ref().map(|o| &o.generation) != current.as_ref().map(|o| &o.generation) {
                    return Err(Error::Stale);
                }
                if pkg::regular(&pending.path)?.created().ok() != pending.created {
                    return Err(Error::Identity);
                }
                let bytes = pkg::bytes(&pending.path, &package.source, p)?;
                pkg::script(&bytes, &package, p)?;
                if self.effective_settings(&package, old.as_ref())? != settings {
                    return Err(Error::Stale);
                }
                let previous = if package.source == Source::Development {
                    let s = self.lock();
                    old.as_ref()
                        .and_then(|o| s.fallback(&id, o))
                        .map(|(pkg, _)| pkg)
                } else {
                    old.as_ref().map(|o| o.package.clone())
                };
                let enabled = old.as_ref().map_or(enable, |o| o.enabled);
                atomic(&pkg::version(root, &package), &bytes)?;
                (
                    id,
                    Some(Installed {
                        generation: nonce(),
                        package,
                        previous,
                        purge_pending: false,
                        enabled,
                        settings,
                        grants: vec![],
                        paused: None,
                    }),
                )
            }
            other => {
                let id = match &other {
                    Action::Enable { id, .. }
                    | Action::Rollback { id }
                    | Action::Remove { id, .. }
                    | Action::Configure { id, .. }
                    | Action::Revoke { id } => id.clone(),
                    _ => return Err(Error::Protocol),
                };
                let mut item = self
                    .lock()
                    .registry
                    .get(&id)
                    .cloned()
                    .ok_or(Error::Disabled)?;
                if item.purge_pending && !matches!(other, Action::Remove { purge: true, .. }) {
                    return Err(Error::Storage);
                }
                let remove = matches!(other, Action::Remove { .. });
                match other {
                    Action::Enable { enabled, .. } => {
                        item.enabled = enabled;
                        item.paused = None;
                    }
                    Action::Rollback { .. } => {
                        let previous = item.previous.take().ok_or(Error::InvalidPackage)?;
                        if !pkg::same(&item.package, &previous) {
                            return Err(Error::Identity);
                        }
                        pkg::load(root, &previous, p)?;
                        item.settings = previous.manifest.migrate(&item.settings);
                        item.previous = Some(std::mem::replace(&mut item.package, previous));
                    }
                    Action::Configure { settings, .. } => {
                        let effective = item.package.manifest.migrate(&settings);
                        if settings.iter().any(|(k, v)| effective.get(k) != Some(v)) {
                            return Err(Error::InvalidSetting);
                        }
                        item.settings = effective;
                    }
                    Action::Remove { purge: clear, .. } => {
                        purge = clear;
                        if !clear {
                            atomic(
                                &pkg::path(root, &item.package).join("settings.json"),
                                &encode(&item.settings),
                            )?;
                        }
                    }
                    Action::Revoke { .. } => (),
                    _ => return Err(Error::Protocol),
                }
                item.grants.clear();
                item.generation = nonce();
                (id, (!remove).then_some(item))
            }
        };
        let (gate, old) = {
            let mut s = self.lock();
            s.changing = Some(id.clone());
            s.cancel(Some(&id));
            (s.gate(&id), s.registry.get(&id).cloned())
        };
        let _guard = gate.lock().await;
        if let (Some(old), Some(host)) = (&old, self.0.runtime.current()) {
            host.release(&old.generation, false).await;
        }
        {
            let mut s = self.lock();
            s.changing = None;
            if s.closed {
                return Err(Error::Cancelled);
            }
            if purge {
                // Keep a disabled retry record until all files are gone, including across restarts.
                let mut records = s.registry.clone();
                let item = records.get_mut(&id).ok_or(Error::Disabled)?;
                item.purge_pending = true;
                item.enabled = false;
                item.generation = nonce();
                item.paused = None;
                item.grants.clear();
                item.settings.clear();
                let dir = pkg::path(root, &item.package);
                self.persist(&records)?;
                s.registry = records;
                s.verified_dev.remove(&id);
                drop(s);
                self.notify();
                if dir.try_exists()? {
                    fs::remove_dir_all(dir)?;
                }
                s = self.lock();
            }
            let mut records = s.registry.clone();
            if let Some(next) = &next {
                records.insert(id.clone(), next.clone());
            } else {
                records.remove(&id);
            }
            self.persist(&records)?;
            let _ = self.save_grants(&records);
            if next.is_none() {
                s.verified_dev.remove(&id);
            } else if let Some(fallback) = old.as_ref().and_then(|item| s.fallback(&id, item)) {
                s.verified_dev.insert(id.clone(), fallback);
            }
            s.registry = records;
        }
        self.notify();
        if let Some(old) = old.filter(|_| !purge) {
            for v in [Some(old.package), old.previous].into_iter().flatten() {
                if !next.as_ref().is_some_and(|i| {
                    i.package.digest == v.digest
                        || i.previous.as_ref().is_some_and(|o| o.digest == v.digest)
                }) {
                    let _ = fs::remove_file(pkg::version(root, &v));
                }
            }
        }
        Ok(Reply::Done)
    }
    fn evidence(&self, reference: &Reference) -> Result<Evidence> {
        let e = self.0.provider.resolve(reference)?;
        if e.text.is_empty() || e.text.len() > self.0.p.input_bytes {
            return Err(Error::Limit);
        }
        if e.session.is_empty()
            || e.account.is_empty()
            || e.repo.is_empty()
            || digest(e.text.as_bytes()) != reference.digest
        {
            return Err(Error::MissingEvidence);
        }
        Ok(e)
    }
    fn authorize(
        &self,
        id: String,
        command: String,
        reference: Reference,
        request: String,
        locale: String,
    ) -> Result<Reply> {
        validate_request(&request)?;
        validate_request(&locale)?;
        let epoch = self.lock().epoch;
        let e = self.evidence(&reference)?;
        let mut s = self.lock();
        if epoch != s.epoch {
            return Err(Error::Stale);
        }
        let plugin = s.active(&id)?.clone();
        let manifest = &plugin.package.manifest;
        let cmd = manifest
            .commands
            .iter()
            .find(|c| c.id == command && c.location == reference.kind.location())
            .ok_or(Error::Denied)?;
        let scope = digest(&encode(&(
            &plugin.package,
            cmd,
            reference.kind,
            &e.account,
            &plugin.settings,
        )));
        let grant = Grant {
            account: e.account.clone(),
            command: command.clone(),
            kind: reference.kind,
            scope,
            duration: Access::Once,
        };
        let granted = plugin.grants.iter().any(|g| g.scope == grant.scope);
        s.permits.retain(|_, v| v.expires > Instant::now());
        if s.permits.len() >= self.0.p.queue
            || s.permits.values().any(|p| p.request == request)
            || s.jobs.contains_key(&request)
        {
            return Err(Error::Busy);
        }
        let permit = nonce();
        s.permits.insert(
            permit.clone(),
            Permit {
                id,
                reference,
                locale,
                request,
                session: e.session,
                repo: e.repo.clone(),
                grant,
                generation: plugin.generation.clone(),
                epoch,
                granted,
                expires: Instant::now() + Duration::from_secs(self.0.p.permit_seconds),
            },
        );
        Ok(Reply::Prompt(Box::new(Prompt {
            permit,
            granted,
            repo: e.repo,
            account: e.account,
            plugin,
            command,
        })))
    }
    fn validate(&self, permit: &Permit) -> Result<Evidence> {
        let e = self.evidence(&permit.reference)?;
        if permit.session != e.session || permit.repo != e.repo || permit.grant.account != e.account
        {
            return Err(Error::Stale);
        }
        let s = self.lock();
        if permit.epoch != s.epoch || s.active(&permit.id)?.generation != permit.generation {
            return Err(Error::Stale);
        }
        Ok(e)
    }
    async fn run(&self, token: String, access: Access) -> Result<Reply> {
        // Transfer ownership to the active request before the provider can block.
        // Cancel must always see either the permit or the running job.
        let permit = {
            let mut state = self.lock();
            let permit = state.permits.remove(&token).ok_or(Error::Expired)?;
            if permit.expires <= Instant::now() {
                return Err(Error::Expired);
            }
            state.register(
                &permit.id,
                &permit.request,
                &self.0.p,
                self.0.runtime.epoch(),
            )?;
            permit
        };
        let request = permit.request.clone();
        let result = self.run_registered(permit, access).await;
        self.lock().jobs.remove(&request);
        result
    }
    async fn run_registered(&self, mut permit: Permit, access: Access) -> Result<Reply> {
        self.validate(&permit)?;
        if access != Access::Once && !permit.granted {
            let mut s = self.lock();
            let item = s.active(&permit.id)?;
            if s.jobs
                .get(&permit.request)
                .is_none_or(|(_, token, _)| token.is_cancelled())
            {
                return Err(Error::Cancelled);
            }
            if item.generation != permit.generation || item.package.source == Source::Development {
                return Err(Error::Denied);
            }
            permit.grant.duration = access;
            let mut records = s.registry.clone();
            let item = records.get_mut(&permit.id).ok_or(Error::Stale)?;
            if !item.grants.iter().any(|g| g.scope == permit.grant.scope) {
                item.grants.push(permit.grant.clone());
            }
            if access == Access::Always {
                if s.revocation_pending {
                    return Err(Error::Io);
                }
                self.persist(&records)?;
                self.save_grants(&records)?;
            }
            s.registry = records;
            drop(s);
            self.notify();
        }
        self.invoke(
            &permit.id,
            &permit.request,
            &permit.locale,
            &permit.grant.command,
            Some(&permit),
        )
        .await
    }

    async fn invoke(
        &self,
        id: &str,
        request: &str,
        locale: &str,
        name: &str,
        permit: Option<&Permit>,
    ) -> Result<Reply> {
        validate_request(locale)?;
        let started = Instant::now();
        let (gate, item, cancel, epoch) = {
            let mut s = self.lock();
            let item = s.active(id)?.clone();
            if let Some(p) = permit {
                if p.generation != item.generation {
                    return Err(Error::Stale);
                }
            } else if !item
                .package
                .manifest
                .settings
                .iter()
                .any(|v| v.kind == SettingKind::Dynamic && v.id == name)
            {
                return Err(Error::InvalidSetting);
            }
            if permit.is_none() {
                s.register(id, request, &self.0.p, self.0.runtime.epoch())?;
            }
            let (_, cancel, epoch) = s.jobs.get(request).cloned().ok_or(Error::Cancelled)?;
            (s.gate(id), item, cancel, epoch)
        };
        let (_read, _gate) = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                if permit.is_none() {self.lock().jobs.remove(request);}
                return Err(Error::Cancelled);
            }
            guards = async { (self.0.maintenance.read().await, gate.lock().await) } => guards,
        };
        let p = &self.0.p;
        let phase = if permit.is_some() {
            "command"
        } else {
            "options"
        };
        let result = self
            .execute(&item, locale, name, permit, &cancel, epoch)
            .await;

        let mut s = self.lock();
        if permit.is_none() {
            s.jobs.remove(request);
        }
        let result = if cancel.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            result
        };
        if let Err(
            e @ (Error::Load
            | Error::Timeout
            | Error::Execution
            | Error::Integrity
            | Error::InvalidPackage),
        ) = &result
        {
            let fallback = s.fallback(id, &item);
            if let Some(active) = s
                .registry
                .get_mut(id)
                .filter(|v| v.generation == item.generation)
            {
                let restore = active.package.source == Source::Development
                    && matches!(e, Error::Load | Error::Integrity | Error::InvalidPackage)
                    && active.previous.is_some();
                if let Some((previous, settings)) = fallback.filter(|_| restore) {
                    active.generation = nonce();
                    active.settings = settings;
                    active.package = previous;
                    active.previous = None;
                } else {
                    active.paused = Some(format!("{e:?}"));
                }
                active.grants.clear();
                s.cancel(Some(id));
                let _ = self.persist(&s.registry);
                let _ = self.save_grants(&s.registry);
            }
        }
        if cfg!(debug_assertions) {
            s.record(
                p,
                Diagnostic {
                    id: id.into(),
                    version: item.package.manifest.version,
                    phase: phase.into(),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    at: now_secs(),
                    error: result.as_ref().err().copied(),
                },
            );
        }
        drop(s);
        self.notify();
        result
    }
    async fn execute(
        &self,
        item: &Installed,
        locale: &str,
        name: &str,
        permit: Option<&Permit>,
        cancel: &CancellationToken,
        epoch: u64,
    ) -> Result<Reply> {
        let phase = if permit.is_some() {
            "command"
        } else {
            "options"
        };
        let p = &self.0.p;
        let id = &pkg::identity(&item.package);

        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if let Some(permit) = permit {
            self.validate(permit)?;
        }
        if epoch != self.0.runtime.epoch() {
            return Err(Error::Host);
        }
        let script = pkg::load(&self.0.root, &item.package, p)?;
        let data = pkg::storage(&self.0.root, &item.package, p)?;
        let m = &item.package.manifest;
        let host = self.0.runtime.acquire_at(false, cancel, epoch).await?;
        if let Some(permit) = permit {
            self.validate(permit)?;
        }
        let commands = m.commands.iter().map(|c| &c.id).collect::<Vec<_>>();
        let options = m
            .settings
            .iter()
            .filter(|s| s.kind == SettingKind::Dynamic)
            .map(|s| &s.id)
            .collect::<Vec<_>>();
        let load = json!({
            "generation": item.generation, "script": script,
            "commands": commands, "options": options,
        });
        host.call("load", load, cancel).await?;
        if item.package.source == Source::Development {
            let mut state = self.lock();
            if cancel.is_cancelled() || state.active(id)?.generation != item.generation {
                return Err(Error::Cancelled);
            }
            state
                .verified_dev
                .insert(id.clone(), (item.package.clone(), item.settings.clone()));
        }
        let mut context = json!({"settings":item.settings,"locale":locale});
        if let Some(permit) = permit {
            if permit.expires <= Instant::now() {
                return Err(Error::Expired);
            }
            let e = self.validate(permit)?;
            context["text"] = Value::String(e.text);
            context["source"] = json!({"repo":e.repo,"kind":permit.reference.kind,"language":permit.reference.language});
        }
        let params = json!({
            "generation": item.generation, "name": name, "context": context, "data": data,
            "value_bytes": p.value_bytes, "storage_bytes": p.storage_bytes, "output_bytes": p.output_bytes,
        });
        let mut reply = host.call(phase, params, cancel).await?;
        if let Some(permit) = permit {
            self.validate(permit)?;
        }
        let value = reply["value"].take();
        if encode(&value).len() > p.output_bytes {
            return Err(Error::Limit);
        }
        if permit.is_none() {
            if !value.as_array().is_some_and(|vs| {
                vs.iter().all(|s| {
                    s.as_str().is_some_and(|v| {
                        !v.is_empty() && v.len() <= 1024 && !v.chars().any(char::is_control)
                    })
                })
            }) {
                return Err(Error::Protocol);
            }
        } else if !matches!(value["type"].as_str(), Some("text" | "markdown"))
            || !value["content"].is_string()
            || value.as_object().is_none_or(|v| v.len() != 2)
        {
            return Err(Error::Protocol);
        }
        let updated: pkg::Data =
            serde_json::from_value(reply["data"].take()).map_err(|_| Error::Storage)?;
        let mut state = self.lock();
        if cancel.is_cancelled() || state.active(id)?.generation != item.generation {
            return Err(Error::Cancelled);
        }
        if updated != data {
            let forbidden = [
                context["text"].as_str().unwrap_or_default(),
                value["content"].as_str().unwrap_or_default(),
            ];
            if updated
                .iter()
                .any(|(k, v)| data.get(k) != Some(v) && pkg::private_value(v, &forbidden))
            {
                return Err(Error::Storage);
            }
            pkg::save(&self.0.root, &item.package, p, &updated)?;
        }
        if let Some(stage) = reply["noted"]
            .as_u64()
            .filter(|_| cfg!(debug_assertions))
            .and_then(|i| match i {
                1 => Some("started"),
                2 => Some("completed"),
                3 => Some("cancelled"),
                4 => Some("invalid_input"),
                5 => Some("unavailable"),
                _ => None,
            })
        {
            state.record(
                p,
                Diagnostic {
                    id: id.clone(),
                    version: m.version.clone(),
                    phase: stage.into(),
                    elapsed_ms: 0,
                    at: now_secs(),
                    error: None,
                },
            );
        }
        Ok(Reply::Output(value))
    }
    pub async fn dispatch(&self, action: Action) -> Result<Reply> {
        if self.lock().closed {
            return Err(Error::Cancelled);
        }
        match action {
            Action::Snapshot => Ok(Reply::Snapshot(Box::new(self.snapshot()))),
            Action::Preview { path } => self.preview(path, Source::Local),
            Action::Bundled { name } => {
                if !self.bundled().contains(&name) {
                    return Err(Error::Identity);
                }
                self.preview(self.0.bundled.join(format!("{name}.zip")), Source::Bundled)
            }
            #[cfg(debug_assertions)]
            Action::Develop { path } => self.preview(path, Source::Development),
            Action::Authorize {
                id,
                command,
                reference,
                request,
                locale,
            } => self.authorize(id, command, reference, request, locale),
            Action::Run { permit, access } => self.run(permit, access).await,
            Action::Options {
                id,
                key,
                request,
                locale,
            } => self.invoke(&id, &request, &locale, &key, None).await,
            Action::Cancel { request } => {
                let mut s = self.lock();
                s.permits.retain(|_, p| p.request != request);
                if let Some((_, cancel, _)) = s.jobs.get(&request) {
                    cancel.cancel()
                }
                Ok(Reply::Done)
            }
            Action::Repair { request } => {
                let _guard = self.0.maintenance.try_write().map_err(|_| Error::Busy)?;
                let cancel =
                    self.lock()
                        .register("", &request, &self.0.p, self.0.runtime.epoch())?;
                let result = self.0.runtime.acquire(true, &cancel).await;
                self.lock().jobs.remove(&request);
                result.map(|_| Reply::Done)
            }
            Action::Clean => {
                let _guard = self.0.maintenance.try_write().map_err(|_| Error::Busy)?;
                self.0.runtime.close(true).await?;
                Ok(Reply::Done)
            }
            other => self.change(other).await,
        }
    }
}

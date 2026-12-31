use super::*;
use crate::{package as pkg, runtime::Runtime};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{Mutex as Gate, RwLock};
use yezi_model::now_secs;

type Registry = Map<String, Installed>;
#[derive(Clone)]
struct VerifiedDevelopment {
    package: Package,
    settings: Settings,
    needs_configuration: Vec<String>,
}
impl From<&Installed> for VerifiedDevelopment {
    fn from(item: &Installed) -> Self {
        Self {
            package: item.package.clone(),
            settings: item.settings.clone(),
            needs_configuration: item.needs_configuration.clone(),
        }
    }
}

// Generation changes invalidate old grants even when removing the grant file fails.
type SavedGrants = Map<String, Vec<Grant>>;
struct Pending {
    preview: Preview,
    download: Option<distribution::Staged>,
    path: PathBuf,
    expires: Instant,
    created: Option<std::time::SystemTime>,
}
mod chat;
mod distribution;
mod endpoint;
mod output;
mod permission;
use permission::{Permit, Target};

enum Invocation<'a> {
    Options {
        id: &'a str,
        request: &'a str,
        locale: &'a str,
        key: &'a str,
    },
    Command(&'a Permit),
}

#[derive(Default)]
struct State {
    market: market::Store,
    market_expiration: Option<tokio_util::sync::DropGuard>,
    downloads: Map<String, DownloadProgress>,
    registry: Registry,
    verified_dev: Map<String, VerifiedDevelopment>,
    previews: HashMap<String, Pending>,
    choices: Map<String, Map<String, std::collections::HashSet<String>>>,
    permits: HashMap<String, Permit>,
    results: HashMap<String, permission::Mapping>,
    routes: HashMap<String, String>,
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
    fn fallback(&self, id: &str, old: &Installed) -> Option<VerifiedDevelopment> {
        let verified = self.verified_dev.get(id)?;
        Some(if verified.package.digest == old.package.digest {
            old.into()
        } else {
            verified.clone()
        })
    }

    fn check_choices(&self, id: &str, current: &Installed, settings: &Settings) -> Result<()> {
        if current.package.manifest.uses_chat() {
            if let Some(selected) = settings.get("ai.provider").filter(|id| !id.is_empty()) {
                if !self
                    .active(selected)
                    .is_ok_and(|i| i.package.manifest.provides_chat())
                {
                    return Err(Error::ProviderRequired);
                }
            }
        }
        if current.package.manifest.api != 2 {
            return Ok(());
        }
        for field in current
            .package
            .manifest
            .settings
            .iter()
            .filter(|f| f.kind == SettingKind::Dynamic)
        {
            let key = &field.id;
            let Some(value) = settings.get(key).filter(|v| !v.trim().is_empty()) else {
                continue;
            };
            let known = self.choices.get(id).and_then(|options| options.get(key));
            if let Some(values) = known {
                if !values.contains(value) {
                    return Err(Error::ConfigurationRequired);
                }
            } else if current.needs_configuration.contains(key)
                && current.settings.get(key) == Some(value)
            {
                return Err(Error::ConfigurationRequired);
            }
        }
        Ok(())
    }

    fn gate(&mut self, id: &str) -> Arc<Gate<()>> {
        self.gates.entry(id.into()).or_default().clone()
    }
    fn active(&self, id: &str) -> Result<&Installed> {
        self.active_in(&self.registry, id)
    }
    fn active_in<'a>(&self, registry: &'a Registry, id: &str) -> Result<&'a Installed> {
        if self.closed || self.changing.as_deref() == Some(id) {
            return Err(Error::Stale);
        }
        let plugin = registry.get(id).ok_or(Error::Disabled)?;
        self.market.executable(&plugin.package)?;
        if plugin.paused.is_some() {
            return Err(Error::Paused);
        }
        if !plugin.enabled {
            return Err(Error::Disabled);
        }
        Ok(plugin)
    }
    fn revoke_dependents(&mut self, id: &str) {
        for item in self.registry.values_mut() {
            item.grants.retain(|g| g.provider.as_deref() != Some(id));
        }
    }
    fn cancel(&mut self, id: Option<&str>) {
        self.cancel_except(id, None)
    }
    fn cancel_except(&mut self, id: Option<&str>, except: Option<&str>) {
        if let Some(id) = id {
            self.revoke_dependents(id);
        }
        self.choices
            .retain(|plugin, _| id.is_some_and(|id| id != plugin));
        self.permits
            .retain(|_, p| id.is_some_and(|i| !p.binding.involves(i)));
        self.results
            .retain(|_, r| id.is_some_and(|i| i != r.binding.id));
        for (request, (key, c, _)) in &self.jobs {
            if Some(request.as_str()) != except
                && id
                    .is_none_or(|id| id == key || self.routes.get(request).is_some_and(|p| p == id))
            {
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
        if self.closed
            || self.jobs.len() >= p.queue
            || self.jobs.contains_key(request)
            || self
                .previews
                .values()
                .any(|q| q.download.as_ref().is_some_and(|d| d.request == request))
        {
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
    bundled: crate::bundle::Bundles,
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
        let bundled = crate::bundle::Bundles::open(bundled_dir, &p);
        let market = market::Store::open(&root, channel, &p, &bundled);
        for item in registry.values_mut() {
            if market.executable(&item.package).is_err() {
                continue;
            }
            if let Err(error) = market.installed(&item.package, &bundled, &p) {
                item.paused = Some(
                    if error == Error::Bundle {
                        "Bundle"
                    } else {
                        "Integrity"
                    }
                    .into(),
                );
                item.grants.clear();
            }
        }
        let state = State {
            market,
            registry_unreadable,
            revocation_pending,
            registry,
            ..Default::default()
        };
        let service = Self(Arc::new(Inner {
            root,
            bundled,
            p,
            provider,
            notify,
            revision,
            state: Mutex::new(state),
            changes: Gate::new(()),
            maintenance: RwLock::new(()),
            runtime,
        }));
        {
            let mut s = service.lock();
            service.schedule_expiration(&mut s);
            let revoked = s.apply_market_policy(false);
            if revocation_pending || !revoked.is_empty() {
                service.revoke_saved(&mut s);
            }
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
        // Only the on-disk registry includes DPAPI ciphertext. Public Installed DTOs omit it.
        let mut disk = json!(durable);
        for (id, item) in &durable {
            if let Some(ciphertext) = &item.protected_key {
                disk[id]["protected_key"] = json!(ciphertext);
            }
        }
        atomic(&self.0.root.join("registry.json"), &encode(&disk))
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
            s.market_expiration = None;
            s.cancel(None);
            s.previews.clear();
            for i in s.registry.values_mut() {
                i.grants.retain(|g| g.duration == Access::Always)
            }
        }
        let _maintenance = self.0.maintenance.write().await;
        let _ = self.0.runtime.close(false).await;
    }
    pub fn snapshot(&self) -> Snapshot {
        let revision = self.revision();
        let runtime = self.0.runtime.snapshot();
        let mut s = self.lock();
        s.diagnostics
            .retain(|d| now_secs() - d.at <= self.0.p.retention_seconds as i64);
        let (discovery, mut market) = s.market.discovery(&self.0.bundled, &s.registry);
        market.downloads.clone_from(&s.downloads);
        market.reviews = s
            .previews
            .values()
            .filter_map(|p| p.download.as_ref().map(|d| d.request.clone()))
            .collect();
        let mut plugins = s.with_provider_choices();
        for (id, item) in &mut plugins {
            item.tone = Some(self.0.bundled.tone(id));
        }
        let mut snapshot = Snapshot {
            shelves: self
                .0
                .bundled
                .shelves(&discovery, &market.notices, &s.registry),
            updates: discovery
                .iter()
                .filter(|o| o.action == OfferAction::Update)
                .map(|o| o.package.manifest.id.clone())
                .collect(),
            market,
            storage_error: s.revocation_pending || s.registry_unreadable,
            revision,
            bundle_error: self.0.bundled.error(),
            discovery,
            runtime,
            plugins,
            diagnostics: s.diagnostics.clone(),
            development: cfg!(debug_assertions),
            official: vec![],
            connect: None,
        };
        snapshot.official = snapshot.official();
        snapshot.connect = snapshot.connect();
        snapshot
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
        let mut effective = package.manifest.migrate(&saved);
        if old.is_none() {
            effective.remove("ai.default");
        }
        Ok(effective)
    }
    async fn change(&self, action: Action) -> Result<Reply> {
        let _serial = self.0.changes.lock().await;
        if self.lock().registry_unreadable {
            return Err(Error::Io);
        }
        let root = &self.0.root;
        let p = &self.0.p;
        // Turning on a bundled plugin for the first time installs its pinned bytes.
        let first = matches!(&action, Action::Enable { id, enabled: true }
            if self.0.bundled.claims(id) && !self.lock().registry.contains_key(id));
        let installing = first || matches!(&action, Action::Install { .. });
        let mut sequence = None;
        let mut deadline = None;
        let mut purge = false;
        let changes = match &action {
            Action::Configure { settings, .. } | Action::ConfigureEndpoint { settings, .. } => {
                Some(settings.clone())
            }
            _ => None,
        };
        let configuring = changes.is_some();
        let activating = matches!(
            &action,
            Action::Install { .. } | Action::Enable { enabled: true, .. }
        );
        let (id, next) = match action {
            Action::Install { token, enable } => {
                let pending = self.lock().previews.remove(&token).ok_or(Error::Expired)?;
                if pending.download.is_some() {
                    self.notify();
                }
                if pending.expires <= Instant::now() {
                    return Err(Error::Expired);
                }
                sequence = pending.download.as_ref().map(|d| d.sequence);
                deadline = Some(pending.expires);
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
                self.lock()
                    .market
                    .verify_new(&package, sequence, &self.0.bundled, p)?;
                if pkg::regular(&pending.path)?.created().ok() != pending.created {
                    return Err(Error::Identity);
                }
                let bytes = pkg::bytes(&pending.path, &package.source, p)?;
                self.lock()
                    .market
                    .verify_bytes(&package, sequence, &bytes, p)?;
                if self.effective_settings(&package, old.as_ref())? != settings {
                    return Err(Error::Stale);
                }
                let previous = if package.source == Source::Development {
                    let s = self.lock();
                    old.as_ref()
                        .and_then(|o| s.fallback(&id, o))
                        .map(|verified| verified.package)
                } else {
                    old.as_ref().map(|o| o.package.clone())
                };
                let enabled = old.as_ref().map_or(enable, |o| o.enabled);
                atomic(&pkg::version(root, &package), &bytes)?;
                (
                    id,
                    Some(Installed::new(package, previous, settings, enabled)),
                )
            }
            Action::Enable { id, .. } if first => {
                let path = self.0.bundled.checked_path(&id, p)?;
                let bytes = pkg::bytes(&path, &Source::Bundled, p)?;
                let package = pkg::inspect(&bytes, Source::Bundled, p)?;
                self.lock()
                    .market
                    .verify_new(&package, None, &self.0.bundled, p)?;
                self.lock().market.verify_bytes(&package, None, &bytes, p)?;
                let settings = self.effective_settings(&package, None)?;
                atomic(&pkg::version(root, &package), &bytes)?;
                (id, Some(Installed::new(package, None, settings, true)))
            }
            other => {
                let id = match &other {
                    Action::Enable { id, .. }
                    | Action::Rollback { id }
                    | Action::Remove { id, .. }
                    | Action::ConfigureEndpoint { id, .. }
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
                let saved = item.clone();
                match other {
                    Action::Enable { enabled, .. } => {
                        if enabled {
                            self.lock()
                                .market
                                .installed(&item.package, &self.0.bundled, p)?;
                        }
                        item.enabled = enabled;
                        item.paused = None;
                    }
                    Action::Rollback { .. } => {
                        let previous = item.previous.take().ok_or(Error::InvalidPackage)?;
                        if !market::compatible_identity(&item.package, &previous) {
                            return Err(Error::Identity);
                        }
                        self.lock()
                            .market
                            .installed(&previous, &self.0.bundled, p)?;
                        item.paused = None;
                        pkg::load(root, &previous, p)?;
                        item.protected_key = None;
                        item.settings = previous.manifest.migrate(&item.settings);
                        item.needs_configuration.clear();
                        item.previous = Some(std::mem::replace(&mut item.package, previous));
                    }
                    Action::ConfigureEndpoint {
                        generation,
                        settings,
                        api_key,
                        ..
                    } => {
                        if generation != item.generation {
                            return Err(Error::Stale);
                        }
                        endpoint::configure(&mut item, settings, api_key)?;
                    }
                    Action::Configure { settings, .. } => {
                        // An address is only saved together with a decision about its key.
                        if item.package.manifest.permissions.endpoint.is_some()
                            && settings.contains_key("endpoint")
                        {
                            return Err(Error::InvalidSetting);
                        }
                        item.apply_settings(settings)?;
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
                if configuring
                    && item.settings == saved.settings
                    && item.protected_key == saved.protected_key
                    && item.needs_configuration == saved.needs_configuration
                {
                    return Ok(Reply::Done);
                }
                item.grants.clear();
                item.generation = nonce();
                (id, (!remove).then_some(item))
            }
        };
        let mut next = next;
        if let Some(next) = &mut next {
            if next.needs_configuration.is_empty() {
                next.check_settings();
            }
        }
        let (gate, old) = {
            let mut s = self.lock();
            if let Some(changes) = &changes {
                s.check_choices(&id, s.registry.get(&id).ok_or(Error::Disabled)?, changes)?;
            }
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
            if next.is_some()
                && s.registry.get(&id).map(|item| &item.generation)
                    != old.as_ref().map(|item| &item.generation)
            {
                return Err(Error::Stale);
            }
            if let Some(candidate) = next.as_ref() {
                if installing {
                    if deadline.is_some_and(|at| Instant::now() >= at) {
                        return Err(Error::Expired);
                    }
                    s.market
                        .verify_new(&candidate.package, sequence, &self.0.bundled, p)?;
                    let bytes = pkg::read(&pkg::version(root, &candidate.package), p.zip_bytes)?;
                    s.market
                        .verify_bytes(&candidate.package, sequence, &bytes, p)?;
                } else if candidate.enabled
                    || configuring
                    || old
                        .as_ref()
                        .is_some_and(|i| i.package.digest != candidate.package.digest)
                {
                    s.market.installed(&candidate.package, &self.0.bundled, p)?;
                }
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
                item.protected_key = None;
                let dirs = pkg::purge_paths(root, &item.package);
                self.persist(&records)?;
                s.registry = records;
                s.verified_dev.remove(&id);
                drop(s);
                self.notify();
                for dir in dirs {
                    if dir.try_exists()? {
                        fs::remove_dir_all(dir)?;
                    }
                }
                s = self.lock();
            }
            let mut records = s.registry.clone();
            if let Some(next) = &next {
                if next.package.manifest.provides_chat()
                    && next.settings.get("ai.default").is_some_and(|v| v == "true")
                {
                    for record in records
                        .values_mut()
                        .filter(|i| i.package.manifest.provides_chat())
                    {
                        record.settings.remove("ai.default");
                    }
                }
                records.insert(id.clone(), next.clone());
            } else {
                records.remove(&id);
            }
            self.persist(&records)?;
            s.reconcile_automatic_routes(&mut records);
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
        if let Some(item) =
            next.filter(|item| activating && item.enabled && !item.needs_configuration.is_empty())
        {
            return Ok(Reply::Setup(Setup {
                id,
                generation: item.generation,
                revision: self.revision(),
            }));
        }
        Ok(Reply::Done)
    }
    async fn invoke(&self, call: Invocation<'_>) -> Result<Reply> {
        let (id, request, locale, name, permit) = match call {
            Invocation::Options {
                id,
                request,
                locale,
                key,
            } => (id, request, locale, key, None),
            Invocation::Command(p) => (
                p.binding.id.as_str(),
                p.binding.request.as_str(),
                p.locale.as_str(),
                p.binding.command.as_str(),
                Some(p),
            ),
        };
        validate_request(locale)?;
        let started = Instant::now();
        let (gate, item, cancel, epoch) = {
            let mut s = self.lock();
            let item = s.active(id)?.clone();
            if let Some(p) = permit {
                if p.binding.generation != item.generation {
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
        } else if item.package.manifest.api == 1 && matches!(&result, Err(Error::InvalidInput)) {
            Err(Error::InvalidSetting)
        } else {
            result
        };
        let result =
            self.record_configuration(&mut s, &item, request, name, permit.is_none(), result);
        if let Err(
            e @ (Error::Load
            | Error::Timeout
            | Error::Execution
            | Error::Integrity
            | Error::Bundle
            | Error::InvalidPackage),
        ) = &result
        {
            self.record_fault(&mut s, &item, request, *e);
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
    fn record_loaded(&self, item: &Installed, cancel: &CancellationToken) -> Result<()> {
        if item.package.source == Source::Development {
            let id = pkg::identity(&item.package);
            let mut state = self.lock();
            if cancel.is_cancelled() || state.active(&id)?.generation != item.generation {
                return Err(Error::Cancelled);
            }
            state.verified_dev.insert(id, item.into());
        }
        Ok(())
    }
    fn record_fault(&self, s: &mut State, item: &Installed, request: &str, e: Error) {
        let id = pkg::identity(&item.package);
        let fallback = s.fallback(&id, item);
        if let Some(active) = s
            .registry
            .get_mut(&id)
            .filter(|v| v.generation == item.generation)
        {
            let restore = active.package.source == Source::Development
                && matches!(e, Error::Load | Error::Integrity | Error::InvalidPackage)
                && active.previous.is_some();
            if let Some(previous) = fallback.filter(|_| restore) {
                active.generation = nonce();
                active.settings = previous.settings;
                active.package = previous.package;
                active.needs_configuration = previous.needs_configuration;
                if active.needs_configuration.is_empty() {
                    active.check_settings();
                }
                active.previous = None;
            } else {
                active.paused = Some(format!("{e:?}"));
            }
            active.grants.clear();
            s.cancel_except(Some(&id), Some(request));
            self.revoke_saved(s);
        }
    }
    fn record_configuration(
        &self,
        s: &mut State,
        item: &Installed,
        request: &str,
        name: &str,
        options: bool,
        result: Result<Reply>,
    ) -> Result<Reply> {
        if item.package.manifest.api != 2 {
            return result;
        }
        let id = pkg::identity(&item.package);
        let id = id.as_str();
        let invalid: Vec<String> = match &result {
            Ok(Reply::Output(list)) if options => {
                let values = s
                    .choices
                    .entry(id.to_owned())
                    .or_default()
                    .entry(name.to_owned())
                    .or_default();
                *values = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["value"].as_str().map(str::to_owned))
                    .collect();
                if item
                    .settings
                    .get(name)
                    .is_none_or(|saved| values.contains(saved))
                {
                    // The provider offers the saved value again, so it no longer needs a new choice.
                    let accepted = item.settings.contains_key(name)
                        && s.registry
                            .get_mut(id)
                            .filter(|a| a.generation == item.generation)
                            .is_some_and(|a| {
                                let before = a.needs_configuration.len();
                                a.needs_configuration.retain(|key| key != name);
                                a.needs_configuration.len() != before
                            });
                    if accepted {
                        self.revoke_saved(s);
                    }
                    return result;
                }
                vec![name.into()]
            }
            Err(Error::ConfigurationRequired) => item
                .package
                .manifest
                .settings
                .iter()
                .filter(|f| f.required && f.kind == SettingKind::Dynamic)
                .map(|f| f.id.clone())
                .collect(),
            _ => return result,
        };
        let Some(active) = s
            .registry
            .get_mut(id)
            .filter(|a| a.generation == item.generation)
        else {
            return Err(Error::Stale);
        };
        for key in invalid {
            if matches!(&result, Err(Error::ConfigurationRequired)) {
                // A failed preflight invalidates the selected value, not every other known route.
                if let Some(options) = s.choices.get_mut(id) {
                    options.remove(&key);
                }
            }
            if !active.needs_configuration.contains(&key) {
                active.needs_configuration.push(key);
            }
        }
        active.grants.clear();
        s.revoke_dependents(id);
        s.permits.retain(|_, p| !p.binding.involves(id));
        s.results.retain(|_, r| r.binding.id != id);
        for (req, (plugin, stop, _)) in &s.jobs {
            if (plugin == id || s.routes.get(req).is_some_and(|p| p == id)) && req != request {
                stop.cancel()
            }
        }
        self.revoke_saved(s);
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
        self.lock()
            .market
            .installed(&item.package, &self.0.bundled, p)?;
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
            "provides": m.provides, "commands": commands, "options": options, "api":m.api, "preflight":m.requires_preflight(),
        });
        host.call("load", load, cancel).await?;
        self.record_loaded(item, cancel)?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(p.timeout_ms);
        let mut params = json!({
            "generation": item.generation, "name": name, "context": item.context(locale), "data": data,
            "value_bytes": p.value_bytes, "storage_bytes": p.storage_bytes, "output_bytes": p.output_bytes,
        });
        if let Some(permit) = permit {
            if m.requires_preflight() {
                self.validate(permit)?;
                let mut check = params.clone();
                check["context"]["command"] = json!(name);
                let mut response = host
                    .call_until("preflight", check, cancel, deadline)
                    .await?;
                match response["value"].as_str() {
                    Some("ready") => params["data"] = response["data"].take(),
                    Some("configuration_required") => return Err(Error::ConfigurationRequired),
                    Some("service_unavailable") => return Err(Error::ServiceUnavailable),
                    _ => return Err(Error::Protocol),
                }
            }
            let verified = self.validate(permit).and_then(|verified| {
                self.lock()
                    .market
                    .installed(&item.package, &self.0.bundled, p)?;
                if m.requires_preflight() && !m.uses_chat() {
                    self.remember(permit)?;
                }
                Ok(verified)
            });
            if verified.is_err() && m.requires_preflight() {
                host.release(&item.generation, true).await;
            }
            let verified = verified?;
            if !m.uses_chat() {
                verified.attach(&mut params["context"], m.api);
            }
        }
        let mut reply = if let Some(permit) = permit.filter(|_| m.uses_chat()) {
            chat::Call {
                plugins: self,
                host: &host,
                permit,
                cancel,
                deadline,
            }
            .run(&mut params)
            .await?
        } else {
            host.call_until(phase, params.clone(), cancel, deadline)
                .await?
        };
        let verified = permit.map(|permit| self.validate(permit)).transpose()?;
        let mut value = reply["value"].take();
        if encode(&value).len() > p.output_bytes {
            return Err(Error::Limit);
        }
        if let (Some(permit), Some(verified)) = (permit, verified) {
            output::validate(&mut value, m, permit, p, &verified.selection)?;
        } else {
            output::options(&value, m.api)?;
        }
        let updated: pkg::Data =
            serde_json::from_value(reply["data"].take()).map_err(|_| Error::Storage)?;
        let mut state = self.lock();
        if cancel.is_cancelled() || state.active(id)?.generation != item.generation {
            return Err(Error::Cancelled);
        }
        if updated != data {
            let mut forbidden = vec![
                params["context"]["text"].as_str().unwrap_or_default(),
                params["context"]["input"]["text"]
                    .as_str()
                    .unwrap_or_default(),
                value["content"].as_str().unwrap_or_default(),
            ];
            if let Some(items) = params["context"]["input"]["items"].as_array() {
                for row in items {
                    forbidden.extend([
                        row["ref"].as_str().unwrap_or_default(),
                        row["name"].as_str().unwrap_or_default(),
                    ]);
                }
            }
            if let Some(rows) = value["rows"].as_array() {
                for row in rows {
                    if let Some(cells) = row["cells"].as_object() {
                        forbidden.extend(cells.values().filter_map(Value::as_str));
                    }
                }
            }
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
    async fn catalog_page(
        &self,
        current: String,
        query: String,
        page: u32,
        limit: usize,
    ) -> Result<CatalogPage> {
        if query.len() > self.0.p.value_bytes || current.len() > self.0.p.value_bytes {
            return Err(Error::Limit);
        }
        let provider = self.0.provider.clone();
        let start = (page as usize).checked_mul(limit).ok_or(Error::Limit)?;
        tokio::task::spawn_blocking(move || provider.search(&current, &query, start, limit))
            .await
            .map_err(|_| Error::Host)?
    }

    pub async fn dispatch(&self, action: Action) -> Result<Reply> {
        if self.lock().closed {
            return Err(Error::Cancelled);
        }
        match action {
            Action::Snapshot => Ok(Reply::Snapshot(Box::new(self.snapshot()))),
            Action::Discover { query } => {
                let mut snapshot = self.snapshot();
                snapshot.search(&query)?;
                Ok(Reply::Snapshot(Box::new(snapshot)))
            }
            Action::RefreshMarket => self.refresh_market().await,
            Action::Download {
                id,
                digest,
                request,
            } => self.download(id, digest, request).await,
            Action::Preview { path } => self.preview(path, Source::Local),
            Action::Bundled { name } => self.preview(
                self.0.bundled.checked_path(&name, &self.0.p)?,
                Source::Bundled,
            ),
            #[cfg(debug_assertions)]
            Action::Develop { path } => self.preview(path, Source::Development),
            Action::Authorize {
                id,
                command,
                reference,
                request,
                locale,
            } => self.authorize(id, command, Target::Content(reference), request, locale),
            Action::CatalogContext { current } => {
                self.catalog_page(current, String::new(), 0, 0).await?;
                Ok(Reply::Done)
            }
            Action::Catalog {
                current,
                query,
                page,
            } => self
                .catalog_page(current, query, page, self.0.p.catalog_page_size)
                .await
                .map(Reply::Catalog),
            Action::Inspect {
                request,
                receipt,
                reference,
            } => self.inspect(&request, &receipt, reference.as_deref()),
            Action::Select {
                id,
                command,
                current,
                items,
                request,
                locale,
            } => self.authorize(
                id,
                command,
                Target::Selection { current, items },
                request,
                locale,
            ),
            Action::Run { permit, access } => self.run(permit, access).await,
            Action::ProbeModels {
                id,
                generation,
                request,
                endpoint,
                api_key,
            } => {
                self.probe_models(id, generation, request, endpoint, api_key)
                    .await
            }
            Action::Options {
                id,
                key,
                request,
                locale,
            } => {
                self.invoke(Invocation::Options {
                    id: &id,
                    request: &request,
                    locale: &locale,
                    key: &key,
                })
                .await
            }
            Action::Cancel { request } => {
                let mut s = self.lock();
                let count = s.previews.len();
                s.previews.retain(|_, pending| {
                    pending
                        .download
                        .as_ref()
                        .is_none_or(|d| d.request != request)
                });
                s.permits.retain(|_, p| p.binding.request != request);
                s.results.retain(|_, r| r.binding.request != request);
                if let Some((_, cancel, _)) = s.jobs.get(&request) {
                    cancel.cancel()
                }
                if count != s.previews.len() {
                    drop(s);
                    self.notify();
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

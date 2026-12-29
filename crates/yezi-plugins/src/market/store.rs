use super::*;

pub(super) fn now() -> u64 {
    yezi_model::now_secs().max(0) as u64
}

/// The complete signed document is the owner, version, key and revocation history.
/// Local cache metadata can never extend the signed expiry.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cache {
    source: String,
    signed: String,
    tag: Option<String>,
    verified_at: u64,
}

pub(super) struct View {
    cache: Cache,
    pub ledger: Ledger,
    pub admitted: Vec<Result<Package>>,
    pub withdrawn_bundles: std::collections::HashSet<String>,
}
impl View {
    fn read(cache: Cache, p: &Policy, bundles: &Bundles) -> Result<Self> {
        let ledger = Ledger::authenticate(cache.signed.as_bytes(), p)?;
        if cache.source != p.market.index_url
            || cache.verified_at < ledger.issued
            || cache.verified_at >= ledger.expires
        {
            return Err(Error::Expired);
        }
        let target = host_target();
        let admitted = ledger
            .packages
            .iter()
            .map(|item| ledger.admit(item, p, bundles, &target))
            .collect();
        // Only the pinned author can withdraw an exact bundled release. A newer
        // withdrawn version or an untrusted claim must not hide local resources.
        let withdrawn_bundles = ledger
            .packages
            .iter()
            .filter_map(|release| {
                let r = &release.record;
                if release.listed || !r.official || release.key != p.market.official_key {
                    return None;
                }
                let bundled = bundles.official(&r.id)?;
                (r.sha256 == bundled.digest
                    && r.publisher == bundled.manifest.publisher
                    && r.version == bundled.manifest.version
                    && r.api == bundled.manifest.api)
                    .then(|| r.sha256.clone())
            })
            .collect();
        Ok(Self {
            cache,
            ledger,
            admitted,
            withdrawn_bundles,
        })
    }

    pub fn fresh(&self, at: u64) -> bool {
        self.cache.verified_at <= at && at < self.ledger.expires
    }
}

#[derive(Default)]
pub(crate) struct Store {
    pub(super) current: Option<View>,
    retired: Vec<Ledger>,
    guard: Map<String, String>,
    enabled: bool,
    index_bytes: usize,
    pub(super) preview: bool,
    pub(super) damaged: bool,
    pub(super) error: Option<Error>,
    pub(super) fallback: Map<String, String>,
    online: bool,
    in_flight: usize,
    started: u64,
    completed: u64,
}

pub(crate) struct Request {
    id: u64,
    sequence: Option<u64>,
    tag: Option<String>,
}
pub(crate) struct Response(Option<View>);

impl Request {
    pub async fn fetch(&self, p: &Policy, bundles: &Bundles) -> Result<Response> {
        let view = match p.market.fetch(self.tag.as_deref()).await? {
            transport::Reply::Signed { body, tag } => {
                let signed = String::from_utf8(body).map_err(|_| Error::Integrity)?;
                let cache = Cache {
                    source: p.market.index_url.clone(),
                    signed,
                    tag,
                    verified_at: now(),
                };
                Some(View::read(cache, p, bundles)?)
            }
            transport::Reply::Unchanged => None,
        };
        Ok(Response(view))
    }
}

impl Store {
    pub fn open(root: &Path, channel: &str, p: &Policy, bundled: &Bundles) -> Self {
        let mut store = Self {
            index_bytes: p.market.index_bytes,
            enabled: !p.market.index_url.is_empty(),
            preview: channel == "preview",
            ..Default::default()
        };
        if store.restore(root, p, bundled).is_err() {
            store.damaged = true;
            store.error = Some(Error::History);
        }
        store
    }

    fn restore(&mut self, root: &Path, p: &Policy, bundled: &Bundles) -> Result<()> {
        if root.join("market.updating").try_exists()? {
            return Err(Error::History);
        }
        let path = root.join("market.guard");
        let dir = root.join("market");
        if !path.try_exists()? && !dir.try_exists()? {
            return Ok(());
        }
        if !pkg::regular(&dir)?.is_dir() {
            return Err(Error::History);
        }
        let bytes = pkg::read(&path, p.market.index_bytes)?;
        reject_duplicate_keys(&bytes)?;
        self.guard = serde_json::from_slice(&bytes).map_err(|_| Error::History)?;
        if self.guard.is_empty() || fs::read_dir(&dir)?.count() != self.guard.len() {
            return Err(Error::History);
        }
        for (name, checksum) in &self.guard {
            if !ledger::is_hash(name) {
                return Err(Error::History);
            }
            let bytes = pkg::read(&dir.join(name), p.market.index_bytes * 2 + 2048)?;
            if digest(&bytes) != *checksum {
                return Err(Error::History);
            }
            let cache: Cache = serde_json::from_slice(&bytes).map_err(|_| Error::History)?;
            if digest(cache.source.as_bytes()) != *name {
                return Err(Error::History);
            }
            if cache.source == p.market.index_url {
                self.current = Some(View::read(cache, p, bundled)?);
            } else {
                // A previous location can contribute revocations, never new offers.
                let mut previous = p.clone();
                previous.market.index_url = cache.source;
                self.retired
                    .push(Ledger::authenticate(cache.signed.as_bytes(), &previous)?);
            }
        }
        Ok(())
    }

    fn unchanged(&self, root: &Path) -> Result<()> {
        let pin = root.join("market.guard");
        let dir = root.join("market");
        if self.guard.is_empty() {
            return if pin.try_exists()? || dir.try_exists()? {
                Err(Error::History)
            } else {
                Ok(())
            };
        }
        if !pkg::regular(&dir)?.is_dir()
            || pkg::read(&pin, self.index_bytes)? != encode(&self.guard)
            || fs::read_dir(&dir)?.count() != self.guard.len()
        {
            return Err(Error::History);
        }
        for (name, hash) in &self.guard {
            if digest(&pkg::read(&dir.join(name), self.index_bytes * 2 + 2048)?) != *hash {
                return Err(Error::History);
            }
        }
        Ok(())
    }

    fn persist(&mut self, root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let marker = root.join("market.updating");
        fs::File::create_new(&marker)?.sync_all()?;
        self.unchanged(root)?;
        let view = self.current.as_ref().ok_or(Error::History)?;
        let name = digest(view.cache.source.as_bytes());
        let data = encode(&view.cache);
        self.guard.insert(name.clone(), digest(&data));
        // A missing file or interrupted replacement disagrees with the independent guard.
        // Recovery must not interpret it as the first run.
        atomic(&root.join("market").join(name), &data)?;
        atomic(&root.join("market.guard"), &encode(&self.guard))?;
        fs::remove_file(marker)?;
        Ok(())
    }

    pub fn begin(&mut self) -> Result<Request> {
        if self.damaged {
            return Err(Error::History);
        }
        if !self.enabled {
            return Err(Error::Denied);
        }
        if self.in_flight >= 2 {
            return Err(Error::Busy);
        }
        self.in_flight += 1;
        self.started += 1;
        let current = self.current.as_ref();
        Ok(Request {
            id: self.started,
            sequence: current.map(|v| v.ledger.sequence),
            tag: current
                .filter(|v| v.fresh(now()))
                .and_then(|v| v.cache.tag.clone()),
        })
    }

    pub fn finish(
        &mut self,
        root: &Path,
        request: Request,
        response: Result<Response>,
    ) -> Result<()> {
        self.in_flight -= 1;
        if self.damaged {
            return Err(Error::History);
        }
        let current = request.sequence == self.current.as_ref().map(|view| view.ledger.sequence);
        let outcome = self.accept(root, &request, response);
        if (current && request.id > self.completed) || outcome.is_ok() || self.damaged {
            self.completed = self.completed.max(request.id);
            self.error = outcome.err();
            self.online = outcome.is_ok();
        }
        outcome
    }

    fn accept(&mut self, root: &Path, request: &Request, response: Result<Response>) -> Result<()> {
        let at = now();
        match response?.0 {
            Some(view) => {
                // A server without conditional requests can return the very same document.
                // Rechecking it never advances the ledger or changes the signed expiry.
                if let Some(prior) = self
                    .current
                    .as_ref()
                    .filter(|p| p.cache.signed == view.cache.signed)
                {
                    if request.id <= self.completed
                        || request.sequence != Some(prior.ledger.sequence)
                        || !prior.fresh(at)
                        || !view.fresh(at)
                    {
                        return Err(Error::Stale);
                    }
                } else {
                    view.ledger
                        .accept_after(self.current.as_ref().map(|v| &v.ledger), at)?;
                }
                self.current = Some(view);
            }
            None => {
                let view = self.current.as_mut().ok_or(Error::Stale)?;
                if request.id <= self.completed
                    || request.sequence != Some(view.ledger.sequence)
                    || request.tag.is_none()
                    || request.tag != view.cache.tag
                    || !view.fresh(at)
                {
                    return Err(Error::Stale);
                }
                view.cache.verified_at = at;
            }
        }
        self.fallback.clear();
        if self.persist(root).is_err() {
            self.damaged = true;
            return Err(Error::History);
        }
        Ok(())
    }

    pub fn check(&self, package: &Package) -> Result<()> {
        if self.damaged {
            return Err(Error::History);
        }
        let history = self
            .retired
            .iter()
            .chain(self.current.iter().map(|v| &v.ledger));
        if Ledger::revoked_in(history, package) {
            return Err(Error::Revoked);
        }
        Ok(())
    }

    pub(crate) fn info(&self) -> MarketInfo {
        let active = self.current.as_ref();
        let state = match active {
            _ if self.damaged => MarketState::History,
            _ if !self.enabled => MarketState::Unconfigured,
            Some(view) if !view.fresh(now()) => MarketState::Expired,
            _ if self.error.is_some() => MarketState::Offline,
            Some(_) if self.online => MarketState::Verified,
            Some(_) => MarketState::Cached,
            None => MarketState::Idle,
        };
        MarketInfo {
            state,
            error: self.error,
            refreshing: self.in_flight != 0,
            verified_at: active.map(|v| v.cache.verified_at),
            expires_at: active.map(|v| v.ledger.expires),
            sequence: active.map(|v| v.ledger.sequence),
            ..Default::default()
        }
    }
}

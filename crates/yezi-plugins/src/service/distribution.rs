use super::*;

pub(super) struct Staged {
    pub sequence: u64,
    pub request: String,
    _file: tempfile::TempPath,
}

impl Plugins {
    pub(super) fn preview(&self, path: PathBuf, source: Source) -> Result<Reply> {
        let p = &self.0.p;
        let package = pkg::inspect(&pkg::bytes(&path, &source, p)?, source.clone(), p)?;
        if source == Source::Bundled && path != self.0.bundled.path(&package.manifest.id)? {
            return Err(Error::Identity);
        }
        self.prepare(&mut self.lock(), package, path, None)
    }

    fn prepare(
        &self,
        s: &mut State,
        package: Package,
        path: PathBuf,
        download: Option<Staged>,
    ) -> Result<Reply> {
        if s.closed {
            return Err(Error::Cancelled);
        }
        let created = pkg::regular(&path)?.created().ok();
        let p = &self.0.p;
        let sequence = download.as_ref().map(|d| d.sequence);
        s.market
            .verify_new(&package, sequence, &self.0.bundled, p)?;
        let id = pkg::identity(&package);
        if s.changing.as_deref() == Some(&id) {
            return Err(Error::Busy);
        }
        let current = s.registry.get(&id).cloned();
        if let Some(old) = &current {
            if old.purge_pending {
                return Err(Error::Storage);
            }
            if !market::compatible_identity(&old.package, &package) {
                return Err(Error::Identity);
            }
            if package.source == Source::Market && old.package.manifest.api > package.manifest.api {
                return Err(Error::UnsupportedApi);
            }
            if package.source != Source::Development
                && !pkg::newer(&package.manifest.version, &old.package.manifest.version)
            {
                return Err(Error::Identity);
            }
        }
        s.previews.retain(|_, v| v.expires > Instant::now());
        if s.previews.len() >= p.queue {
            return Err(Error::Busy);
        }
        let preview = Preview {
            changes: package.changes(current.as_ref()),
            settings: self.effective_settings(&package, current.as_ref())?,
            id,
            token: nonce(),
            package,
            current,
        };
        let expires = Instant::now() + Duration::from_secs(p.preview_seconds);
        if download.is_some() {
            let token = preview.token.clone();
            let service = Arc::downgrade(&self.0);
            tokio::spawn(async move {
                tokio::time::sleep_until(expires.into()).await;
                if let Some(inner) = service.upgrade() {
                    let plugins = Plugins(inner);
                    if plugins.lock().previews.remove(&token).is_some() {
                        plugins.notify();
                    }
                }
            });
        }
        s.previews.insert(
            preview.token.clone(),
            Pending {
                preview: preview.clone(),
                download,
                path,
                created,
                expires,
            },
        );
        Ok(Reply::Preview(Box::new(preview)))
    }

    pub(super) async fn download(
        &self,
        id: String,
        digest: String,
        request: String,
    ) -> Result<Reply> {
        let p = &self.0.p;
        let (plan, stop, generation) = {
            let mut s = self.lock();
            if s.downloads.len() >= p.market.downloads
                || s.downloads.contains_key(&id)
                || s.changing.as_deref() == Some(&id)
            {
                return Err(Error::Busy);
            }
            let plan = s.market.plan(&id, &digest, &self.0.bundled, &s.registry)?;
            let generation = s.registry.get(&id).map(|item| item.generation.clone());
            let stop = s.register(&id, &request, p, self.0.runtime.epoch())?;
            s.downloads.insert(
                id.clone(),
                DownloadProgress {
                    request: request.clone(),
                    received: 0,
                    total: plan.total,
                },
            );
            (plan, stop, generation)
        };
        self.notify();
        let dir = self.0.root.join("staging");
        let transfer = plan.download(&p.market, &dir, |received| {
            if let Some(progress) = self.lock().downloads.get_mut(&id) {
                progress.received = received;
            }
            self.notify();
        });
        let file = tokio::select! {
            biased;
            _=stop.cancelled()=>Err(Error::Cancelled),
            result=transfer=>result,
        };
        let result = (|| {
            let mut s = self.lock();
            s.jobs.remove(&request);
            s.downloads.remove(&id);
            if stop.is_cancelled() || s.closed {
                return Err(Error::Cancelled);
            }
            if s.registry.get(&id).map(|item| &item.generation) != generation.as_ref() {
                return Err(Error::Stale);
            }
            let file = file
                .and_then(|file| {
                    let bytes = pkg::read(&file, p.zip_bytes)?;
                    s.market
                        .verify_bytes(&plan.package, Some(plan.sequence), &bytes, p)?;
                    Ok(file)
                })
                .inspect_err(|_| s.market.download_failed(&plan, &self.0.bundled))?;
            let path = file.to_path_buf();
            let staged = Staged {
                sequence: plan.sequence,
                request,
                _file: file,
            };
            self.prepare(&mut s, plan.package, path, Some(staged))
        })();
        self.notify();
        result
    }
}

// Hold the same state lock used by permit consumption and final install commit. The
// gate serializes Worker teardown with a cooperative cancellation already in flight.
pub(super) struct Retired {
    gate: Arc<Gate<()>>,
    generation: String,
}

impl State {
    fn withdraw_downloads(&mut self) {
        for progress in self.downloads.values() {
            if let Some((_, stop, _)) = self.jobs.get(&progress.request) {
                stop.cancel();
            }
        }
        self.previews
            .retain(|_, pending| pending.download.is_none());
    }

    pub(super) fn apply_market_policy(&mut self, withdraw_offers: bool) -> Vec<Retired> {
        if withdraw_offers {
            self.withdraw_downloads();
        }
        self.previews
            .retain(|_, pending| self.market.distributable(&pending.preview.package).is_ok());
        self.verified_dev
            .retain(|_, saved| self.market.check(&saved.package).is_ok());
        let blocked = self
            .registry
            .iter()
            .filter_map(|(id, item)| {
                let reason = self.market.executable(&item.package).err()?;
                let reason = format!("{reason:?}");
                (item.enabled || !item.grants.is_empty() || item.paused.as_ref() != Some(&reason))
                    .then(|| (id.clone(), reason))
            })
            .collect::<Vec<_>>();
        let mut retired = Vec::new();
        for (id, reason) in blocked {
            self.cancel(Some(&id));
            self.previews.retain(|_, q| q.preview.id != id);
            let item = self.registry.get_mut(&id).expect("affected registration");
            item.enabled = false;
            item.paused = Some(reason);
            item.grants.clear();
            let generation = std::mem::replace(&mut item.generation, nonce());
            retired.push(Retired {
                generation,
                gate: self.gate(&id),
            });
        }
        retired
    }
}

impl Plugins {
    // An open window must switch to read-only even if the user never refreshes again.
    // The timer owns neither a service nor an HTTP request.
    pub(super) fn schedule_expiration(&self, s: &mut State) {
        use std::time::{SystemTime, UNIX_EPOCH};
        s.market_expiration = None;
        let info = s.market.info();
        let (Some(expires), Ok(runtime)) = (info.expires_at, tokio::runtime::Handle::try_current())
        else {
            return;
        };
        if matches!(info.state, MarketState::History | MarketState::Expired) {
            return;
        }
        let deadline = UNIX_EPOCH + Duration::from_secs(expires);
        let service = Arc::downgrade(&self.0);
        let stop = CancellationToken::new();
        s.market_expiration = Some(stop.clone().drop_guard());
        runtime.spawn(async move {
            while let Ok(delay) = deadline.duration_since(SystemTime::now()) {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tokio::time::sleep(delay) => (),
                }
            }
            let Some(inner) = service.upgrade() else {
                return;
            };
            let plugins = Plugins(inner);
            {
                let mut s = plugins.lock();
                if stop.is_cancelled() || s.closed || s.market.info().state != MarketState::Expired
                {
                    return;
                }
                s.withdraw_downloads();
            }
            plugins.notify();
        });
    }

    pub(super) async fn refresh_market(&self) -> Result<Reply> {
        let request = self.lock().market.begin()?;
        self.notify();
        let response = request.fetch(&self.0.p, &self.0.bundled).await;
        let (result, retired) = {
            let mut s = self.lock();
            if s.closed {
                return Err(Error::Cancelled);
            }
            let before = s.market.info();
            let result = s.market.finish(&self.0.root, request, response);
            let after = s.market.info();
            if result.is_ok() {
                self.schedule_expiration(&mut s);
            }
            let retired = s.apply_market_policy(
                after.state != MarketState::Verified || after.sequence != before.sequence,
            );
            if !retired.is_empty() {
                self.revoke_saved(&mut s);
            }
            (result, retired)
        };
        self.notify();
        for item in retired {
            let _exclusive = item.gate.lock().await;
            if let Some(host) = self.0.runtime.current() {
                host.release(&item.generation, false).await;
            }
        }
        result.map(|()| Reply::Done)
    }
}

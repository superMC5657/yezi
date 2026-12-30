use super::*;
use std::collections::HashSet;

pub(super) enum Target {
    Content(Reference),
    Selection { current: String, items: Vec<String> },
}

pub(super) struct Permit {
    pub(super) binding: Arc<Binding>,
    pub(super) locale: String,
    expires: Instant,
    grant: Option<Grant>,
    granted: bool,
}

/// A result can reuse the evidence, but never the authority to run the command.
pub(super) struct Mapping {
    pub(super) binding: Arc<Binding>,
    expires: Instant,
}

impl Binding {
    pub(super) fn involves(&self, id: &str) -> bool {
        self.id == id
            || self
                .chat
                .as_ref()
                .is_some_and(|(provider, _)| provider == id)
    }
}

pub(super) struct Binding {
    pub(super) chat: Option<(String, String)>,
    pub(super) id: String,
    pub(super) request: String,
    pub(super) generation: String,
    pub(super) command: String,
    pub(super) references: Vec<String>,
    target: Target,
    fields: Vec<Field>,
    proof: String,
    epoch: u64,
    host_epoch: u64,
}

#[derive(serde::Serialize)]
struct Origin {
    app: String,
    repo: String,
    release_id: Option<String>,
    published_at: Option<i64>,
}

pub(super) struct Verified {
    account: String,
    session: String,
    repo: String,
    input: Value,
    pub(super) selection: Vec<SelectionRow>,
    details: Vec<PublicApp>,
    origins: Vec<Origin>,
}

impl Verified {
    fn proof(&self) -> String {
        digest(&encode(&(
            &self.account,
            &self.session,
            &self.repo,
            &self.origins,
            &self.input,
        )))
    }
    pub(super) fn attach(mut self, context: &mut Value, api: u32) {
        if api == 1 {
            context["text"] = self.input["text"].take();
            let mut source = self.input["source"].take();
            source["kind"] = json!(if self.input["kind"] == "content.readme" {
                "readme"
            } else {
                "changelog"
            });
            context["source"] = source;
        } else {
            context["input"] = self.input;
        }
    }
}

impl Target {
    fn scope(&self, command: &Command) -> Result<Vec<Field>> {
        match self {
            Self::Content(r) if r.kind.location() == command.location => Ok(vec![]),
            Self::Selection { current, items } => {
                let Some(Input::Selection { min, max, fields }) = &command.input else {
                    return Err(Error::Denied);
                };
                if !(usize::from(*min)..=usize::from(*max)).contains(&items.len())
                    || items.first() != Some(current)
                    || items.iter().any(|id| id.is_empty() || id.len() > 512)
                    || items.iter().collect::<HashSet<_>>().len() != items.len()
                {
                    return Err(Error::Denied);
                }
                Ok(fields.clone())
            }
            _ => Err(Error::Denied),
        }
    }
    fn resolve(
        &self,
        provider: &dyn Provider,
        fields: &[Field],
        refs: &[String],
        limit: usize,
    ) -> Result<Verified> {
        let verified = match self {
            Self::Content(r) => {
                let e = provider.resolve(r)?;
                if e.text.is_empty() || e.text.len() > limit {
                    return Err(Error::Limit);
                }
                if e.repo.is_empty() || digest(e.text.as_bytes()) != r.digest {
                    return Err(Error::MissingEvidence);
                }
                let kind = match r.kind {
                    Kind::Readme => "content.readme",
                    Kind::Changelog => "content.changelog",
                };
                Verified {
                    input: json!({"kind":kind,"text":e.text,"source":{"repo":e.repo,"language":r.language}}),
                    repo: e.repo,
                    account: e.account,
                    session: e.session,
                    selection: vec![],
                    details: vec![],
                    origins: vec![],
                }
            }
            Self::Selection { items, .. } => {
                let evidence = provider.project(items)?;
                if evidence.apps.len() != items.len() {
                    return Err(Error::MissingEvidence);
                }
                let mut selection = Vec::new();
                let mut public = Vec::new();
                let mut origins = Vec::new();
                for ((id, app), reference) in items.iter().zip(&evidence.apps).zip(refs) {
                    if app.id != *id || app.name.trim().is_empty() || app.release_repo.is_empty() {
                        return Err(Error::MissingEvidence);
                    }
                    let version = fields.contains(&Field::LatestVersion);
                    origins.push(Origin {
                        app: app.id.clone(),
                        repo: app.release_repo.clone(),
                        release_id: app.release_id.clone().filter(|_| version),
                        published_at: app.published_at.filter(|_| version),
                    });
                    let mut row = json!({"ref": reference, "name":app.name});
                    let mut values = Map::new();
                    for f in fields {
                        let (key, sdk, value) = match f {
                            Field::License => ("license", "license", json!(app.license)),
                            Field::LatestVersion => {
                                ("latest_version", "latestVersion", json!(app.latest_version))
                            }
                            Field::Platforms => ("platforms", "platforms", json!(app.platforms)),
                        };
                        values.insert(key.into(), value.clone());
                        row[sdk] = value;
                    }
                    public.push(row);
                    selection.push(SelectionRow {
                        reference: reference.clone(),
                        name: app.name.clone(),
                        values,
                    });
                }
                let input = json!({"kind":"catalog.selection","items":public});
                if encode(&input).len() > limit {
                    return Err(Error::Limit);
                }
                Verified {
                    account: evidence.account,
                    session: evidence.session,
                    repo: String::new(),
                    input,
                    selection,
                    origins,
                    details: evidence.apps,
                }
            }
        };
        if verified.account.is_empty() || verified.session.is_empty() {
            return Err(Error::MissingEvidence);
        }
        Ok(verified)
    }
}

impl Plugins {
    pub(super) fn authorize(
        &self,
        id: String,
        command: String,
        target: Target,
        request: String,
        locale: String,
    ) -> Result<Reply> {
        validate_request(&request)?;
        validate_request(&locale)?;
        let host_epoch = self.0.runtime.epoch();
        let (epoch, plugin, chat_provider, cancel) = {
            let mut s = self.lock();
            let plugin = s.active(&id)?.clone();
            if !plugin.needs_configuration.is_empty() {
                return Err(Error::ConfigurationRequired);
            }
            let provider = s.resolve_chat(&plugin)?.cloned();
            s.permits.retain(|_, v| v.expires > Instant::now());
            s.results.retain(|_, v| v.expires > Instant::now());
            if s.permits.len() >= self.0.p.queue
                || s.permits.values().any(|p| p.binding.request == request)
                || s.results.values().any(|r| r.binding.request == request)
            {
                return Err(Error::Busy);
            }
            (
                s.epoch,
                plugin,
                provider,
                s.register(&id, &request, &self.0.p, host_epoch)?,
            )
        };
        let prepared: Result<_> = (|| {
            self.lock()
                .market
                .installed(&plugin.package, &self.0.bundled, &self.0.p)?;
            if let Some(provider) = &chat_provider {
                self.lock()
                    .market
                    .installed(&provider.package, &self.0.bundled, &self.0.p)?;
            }
            let cmd = plugin
                .package
                .manifest
                .commands
                .iter()
                .find(|c| c.id == command)
                .ok_or(Error::Denied)?;
            let fields = target.scope(cmd)?;
            let references = match &target {
                Target::Selection { items, .. } => items.iter().map(|_| nonce()).collect(),
                _ => Vec::new(),
            };
            let verified = target.resolve(
                self.0.provider.as_ref(),
                &fields,
                &references,
                self.0.p.input_bytes,
            )?;
            let grant = match &target {
                Target::Content(reference)
                    if plugin.package.source != Source::Development
                        && !chat_provider
                            .as_ref()
                            .is_some_and(|i| i.package.source == Source::Development) =>
                {
                    let mut scope = digest(&encode(&(
                        plugin.package.identity(),
                        cmd,
                        reference.kind,
                        &verified.account,
                        &plugin.settings,
                    )));
                    if let Some(i) = &chat_provider {
                        // The default flag only affects selection. A pinned consumer keeps
                        // the same provider and settings when another provider becomes default.
                        let mut settings = i.settings.clone();
                        settings.remove("ai.default");
                        scope = digest(&encode(&(
                            scope,
                            i.package.identity(),
                            &i.generation,
                            settings,
                        )));
                    }
                    Some(Grant {
                        provider: chat_provider.as_ref().map(|i| pkg::identity(&i.package)),
                        account: verified.account.clone(),
                        command: command.clone(),
                        kind: reference.kind,
                        scope,
                        duration: Access::Once,
                    })
                }
                _ => None,
            };
            Ok((verified, fields, references, grant))
        })();
        let mut s = self.lock();
        s.jobs.remove(&request);
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let (e, fields, references, grant) = prepared?;
        let chat = chat_provider.as_ref().map(chat::binding);
        if chat != s.resolve_chat(&plugin)?.map(chat::binding)
            || epoch != s.epoch
            || plugin.generation != s.active(&id)?.generation
            || host_epoch != self.0.runtime.epoch()
        {
            return Err(Error::Stale);
        }
        if s.permits.len() >= self.0.p.queue {
            return Err(Error::Busy);
        }
        let granted = grant
            .as_ref()
            .is_some_and(|g| plugin.grants.iter().any(|old| old.scope == g.scope));
        let permit = nonce();
        s.permits.insert(
            permit.clone(),
            Permit {
                binding: Arc::new(Binding {
                    chat,
                    id,
                    request,
                    command: command.clone(),
                    generation: plugin.generation.clone(),
                    proof: e.proof(),
                    target,
                    fields,
                    references,
                    epoch,
                    host_epoch,
                }),
                locale,
                grant,
                granted,
                expires: Instant::now() + Duration::from_secs(self.0.p.permit_seconds),
            },
        );
        Ok(Reply::Prompt(Box::new(Prompt {
            delivery: Delivery::new(&plugin, chat_provider.as_ref()),
            chat_provider,
            permit,
            granted,
            repo: e.repo,
            account: e.account,
            selection: e.selection,
            plugin,
            command,
        })))
    }

    pub(super) fn validate(&self, permit: &Permit) -> Result<Verified> {
        self.verify(&permit.binding, permit.expires)
    }

    fn verify(&self, permit: &Binding, expires: Instant) -> Result<Verified> {
        if permit.host_epoch != self.0.runtime.epoch() {
            return Err(Error::Host);
        }
        let e = permit.target.resolve(
            self.0.provider.as_ref(),
            &permit.fields,
            &permit.references,
            self.0.p.input_bytes,
        )?;
        if e.proof() != permit.proof {
            return Err(Error::Stale);
        }
        let s = self.lock();
        let consumer = s.active(&permit.id)?;
        if permit.epoch != s.epoch
            || consumer.generation != permit.generation
            || permit.chat != s.resolve_chat(consumer)?.map(chat::binding)
        {
            return Err(Error::Stale);
        }
        if expires <= Instant::now() {
            return Err(Error::Expired);
        }
        Ok(e)
    }

    pub(super) async fn run(&self, token: String, access: Access) -> Result<Reply> {
        // Transfer the permit to the job without a gap where cancellation could miss both.
        let (permit, stop) = {
            let mut s = self.lock();
            let mut p = s.permits.remove(&token).ok_or(Error::Expired)?;
            if p.expires <= Instant::now() {
                return Err(Error::Expired);
            }
            if access != Access::Once {
                p.grant.as_mut().ok_or(Error::Denied)?.duration = access;
            }
            let stop = s.register(
                &p.binding.id,
                &p.binding.request,
                &self.0.p,
                p.binding.host_epoch,
            )?;
            if let Some((id, _)) = &p.binding.chat {
                s.routes.insert(p.binding.request.clone(), id.clone());
            }
            (p, stop)
        };
        let run = self.run_registered(&permit);
        tokio::pin!(run);
        let result = tokio::select! {
            biased;
            _=tokio::time::sleep_until(permit.expires.into())=>{
                stop.cancel();
                // Wait for cooperative cancellation or confirmed Worker teardown.
                let _=run.await;
                Err(Error::Expired)
            }
            result=&mut run=>result,
        };
        let mut state = self.lock();
        state.jobs.remove(&permit.binding.request);
        state.routes.remove(&permit.binding.request);
        let reply = result?;
        if stop.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if matches!(permit.binding.target, Target::Selection { .. }) {
            let Reply::Output(value) = reply else {
                return Err(Error::Protocol);
            };
            return self
                .attach_mapping(&mut state, &permit.binding, value)
                .map(Reply::Selection);
        }
        Ok(reply)
    }

    fn attach_mapping(
        &self,
        state: &mut State,
        binding: &Arc<Binding>,
        output: Value,
    ) -> Result<CatalogResult> {
        if binding.epoch != state.epoch
            || self.0.runtime.epoch() != binding.host_epoch
            || state.active(&binding.id)?.generation != binding.generation
        {
            return Err(Error::Stale);
        }
        let now = Instant::now();
        state.results.retain(|_, r| r.expires > now);
        if state.results.len() >= self.0.p.queue {
            return Err(Error::Busy);
        }
        let lifetime = Duration::from_secs(self.0.p.permit_seconds);
        let expires = now + lifetime;
        let receipt = nonce();
        let result = CatalogResult {
            output,
            receipt: receipt.clone(),
            valid_ms: self.0.p.permit_seconds.saturating_mul(1000),
        };
        state.results.insert(
            receipt.clone(),
            Mapping {
                binding: binding.clone(),
                expires,
            },
        );
        let owner = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep_until(expires.into()).await;
            if let Some(inner) = owner.upgrade() {
                Plugins(inner).lock().results.remove(&receipt);
            }
        });
        Ok(result)
    }

    /// Only the owning view may re-open a host-provided row. A failed proof
    /// retires the whole mapping even if the old state later becomes valid again.
    pub(super) fn inspect(
        &self,
        request: &str,
        receipt: &str,
        reference: Option<&str>,
    ) -> Result<Reply> {
        let (binding, expires, index) = {
            let state = self.lock();
            let result = state.results.get(receipt).ok_or(Error::Expired)?;
            if result.binding.request != request {
                return Err(Error::Denied);
            }
            let index = reference
                .map(|r| {
                    result
                        .binding
                        .references
                        .iter()
                        .position(|v| v == r)
                        .ok_or(Error::Denied)
                })
                .transpose()?;
            (result.binding.clone(), result.expires, index)
        };
        let checked = self.verify(&binding, expires);
        let mut state = self.lock();
        if !state.results.contains_key(receipt) {
            return Err(Error::Expired);
        }
        let mut verified = checked.inspect_err(|_| {
            state.results.remove(receipt);
        })?;
        match index {
            None => Ok(Reply::Done),
            Some(i) if i < verified.details.len() => {
                Ok(Reply::Detail(Box::new(verified.details.swap_remove(i))))
            }
            _ => Err(Error::Denied),
        }
    }

    async fn run_registered(&self, permit: &Permit) -> Result<Reply> {
        self.validate(permit)?;
        if permit.binding.chat.is_none()
            && !self
                .lock()
                .active(&permit.binding.id)?
                .package
                .manifest
                .requires_preflight()
        {
            self.remember(permit)?;
        }
        self.invoke(Invocation::Command(permit)).await
    }

    pub(super) fn remember(&self, permit: &Permit) -> Result<()> {
        let Some(grant) = permit
            .grant
            .as_ref()
            .filter(|g| g.duration != Access::Once && !permit.granted)
        else {
            return Ok(());
        };
        let mut s = self.lock();
        let item = s.active(&permit.binding.id)?;
        if s.jobs
            .get(&permit.binding.request)
            .is_none_or(|(_, token, _)| token.is_cancelled())
        {
            return Err(Error::Cancelled);
        }
        if item.generation != permit.binding.generation
            || item.package.source == Source::Development
        {
            return Err(Error::Denied);
        }
        let mut records = s.registry.clone();
        let item = records.get_mut(&permit.binding.id).ok_or(Error::Stale)?;
        if !item.grants.iter().any(|g| g.scope == grant.scope) {
            item.grants.push(grant.clone());
        }
        if grant.duration == Access::Always {
            if s.revocation_pending {
                return Err(Error::Io);
            }
            self.persist(&records)?;
            self.save_grants(&records)?;
        }
        s.registry = records;
        drop(s);
        self.notify();
        Ok(())
    }
}

use super::*;
use std::collections::HashSet;

pub(super) enum Target {
    Content(Reference),
    Selection { current: String, items: Vec<String> },
}

pub(super) struct Permit {
    pub(super) id: String,
    pub(super) request: String,
    pub(super) generation: String,
    pub(super) expires: Instant,
    pub(super) command: String,
    pub(super) references: Vec<String>,
    target: Target,
    fields: Vec<Field>,
    proof: String,
    pub(super) locale: String,
    grant: Option<Grant>,
    epoch: u64,
    host_epoch: u64,
    granted: bool,
}

pub(super) struct Verified {
    account: String,
    session: String,
    repo: String,
    input: Value,
    pub(super) selection: Vec<SelectionRow>,
    origins: Vec<String>,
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
                for ((id, app), reference) in items.iter().zip(evidence.apps).zip(refs) {
                    if app.id != *id || app.name.trim().is_empty() || app.release_repo.is_empty() {
                        return Err(Error::MissingEvidence);
                    }
                    origins.push(app.release_repo);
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
                        name: app.name,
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
        let (epoch, plugin, cancel) = {
            let mut s = self.lock();
            let plugin = s.active(&id)?.clone();
            if !plugin.needs_configuration.is_empty() {
                return Err(Error::ConfigurationRequired);
            }
            s.permits.retain(|_, v| v.expires > Instant::now());
            if s.permits.len() >= self.0.p.queue || s.permits.values().any(|p| p.request == request)
            {
                return Err(Error::Busy);
            }
            (
                s.epoch,
                plugin,
                s.register(&id, &request, &self.0.p, host_epoch)?,
            )
        };
        let prepared: Result<_> = (|| {
            self.0
                .bundled
                .verify_installed(&plugin.package, &self.0.p)?;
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
                Target::Content(reference) if plugin.package.source != Source::Development => {
                    Some(Grant {
                        account: verified.account.clone(),
                        command: command.clone(),
                        kind: reference.kind,
                        scope: digest(&encode(&(
                            plugin.package.identity(),
                            cmd,
                            reference.kind,
                            &verified.account,
                            &plugin.settings,
                        ))),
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
        if epoch != s.epoch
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
                id,
                request,
                locale,
                command: command.clone(),
                generation: plugin.generation.clone(),
                proof: e.proof(),
                target,
                fields,
                references,
                grant,
                epoch,
                host_epoch,
                granted,
                expires: Instant::now() + Duration::from_secs(self.0.p.permit_seconds),
            },
        );
        Ok(Reply::Prompt(Box::new(Prompt {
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
        if permit.epoch != s.epoch || s.active(&permit.id)?.generation != permit.generation {
            return Err(Error::Stale);
        }
        if permit.expires <= Instant::now() {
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
            let stop = s.register(&p.id, &p.request, &self.0.p, p.host_epoch)?;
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
        self.lock().jobs.remove(&permit.request);
        result
    }

    async fn run_registered(&self, permit: &Permit) -> Result<Reply> {
        self.validate(permit)?;
        if !self
            .lock()
            .active(&permit.id)?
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
        let mut records = s.registry.clone();
        let item = records.get_mut(&permit.id).ok_or(Error::Stale)?;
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

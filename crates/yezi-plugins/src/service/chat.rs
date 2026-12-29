//! The service resolves an approved provider. Workers never select or address one another.
use super::*;
use crate::host::Host;

pub(super) fn binding(item: &Installed) -> (String, String) {
    (pkg::identity(&item.package), item.generation.clone())
}

impl State {
    fn default_provider(registry: &Registry) -> Option<&String> {
        registry.iter().find_map(|(id, item)| {
            (item.package.manifest.provides_chat()
                && item.settings.get("ai.default").is_some_and(|s| s == "true"))
            .then_some(id)
        })
    }

    fn providers<'a>(
        &'a self,
        registry: &'a Registry,
    ) -> impl Iterator<Item = (&'a String, &'a Installed)> {
        registry.iter().filter(move |(id, item)| {
            item.package.manifest.provides_chat() && self.active_in(registry, id).is_ok()
        })
    }

    pub(super) fn resolve_chat(&self, item: &Installed) -> Result<Option<&Installed>> {
        if !item.package.manifest.uses_chat() {
            return Ok(None);
        }
        let selected = item.settings.get("ai.provider").filter(|v| !v.is_empty());
        self.select_chat(&self.registry, selected).map(Some)
    }

    fn select_chat<'a>(
        &'a self,
        registry: &'a Registry,
        selected: Option<&String>,
    ) -> Result<&'a Installed> {
        let selected = selected.or_else(|| Self::default_provider(registry));
        let mut candidates = self
            .providers(registry)
            .filter(|(id, _)| selected.is_none_or(|v| v == *id));
        let (_, provider) = candidates.next().ok_or(Error::ProviderRequired)?;
        if candidates.next().is_some() || !provider.needs_configuration.is_empty() {
            return Err(Error::ProviderRequired);
        }
        Ok(provider)
    }

    pub(super) fn reconcile_automatic_routes(&mut self, records: &mut Registry) {
        if self.select_chat(&self.registry, None).map(binding)
            == self.select_chat(records, None).map(binding)
        {
            return;
        }
        let automatic = |item: &Installed| {
            item.package.manifest.uses_chat()
                && item
                    .settings
                    .get("ai.provider")
                    .is_none_or(String::is_empty)
        };
        for item in records.values_mut().filter(|item| automatic(item)) {
            item.grants.clear();
        }
        self.permits
            .retain(|_, p| !records.get(&p.binding.id).is_some_and(automatic));
        for (request, (id, stop, _)) in &self.jobs {
            if self.routes.contains_key(request) && records.get(id).is_some_and(automatic) {
                stop.cancel();
            }
        }
    }

    pub(super) fn with_provider_choices(&self) -> Registry {
        let mut registry = self.registry.clone();
        let mut options = vec![String::new()];
        let mut labels = Map::new();
        labels.insert(
            String::new(),
            OptionLabel {
                title: "跟随默认提供方".into(),
                title_en: Some("Use default provider".into()),
            },
        );
        for (id, provider) in self.providers(&self.registry) {
            let m = &provider.package.manifest;
            options.push(id.clone());
            labels.insert(
                id.clone(),
                OptionLabel {
                    title: format!("{} · {id}", m.name),
                    title_en: m.name_en.as_ref().map(|name| format!("{name} · {id}")),
                },
            );
        }
        for item in registry
            .values_mut()
            .filter(|i| i.package.manifest.provides_chat())
        {
            item.has_api_key = item.protected_key.is_some();
            item.provider_choice = Some(Setting {
                id: "ai.default".into(),
                title: "设为默认 AI 对话提供方".into(),
                title_en: Some("Use as default AI chat provider".into()),
                kind: SettingKind::Boolean,
                required: false,
                options: vec![],
                option_labels: Map::new(),
                default: "false".into(),
            });
        }
        for item in registry
            .values_mut()
            .filter(|i| i.package.manifest.uses_chat())
        {
            item.provider_missing = self.resolve_chat(item).is_err();
            item.provider_choice = Some(Setting {
                id: "ai.provider".into(),
                title: "AI 对话提供方".into(),
                title_en: Some("AI chat provider".into()),
                kind: SettingKind::Enum,
                required: false,
                options: options.clone(),
                option_labels: labels.clone(),
                default: String::new(),
            });
        }
        registry
    }
}

pub(super) struct Call<'a> {
    pub plugins: &'a Plugins,
    pub host: &'a Host,
    pub permit: &'a Permit,
    pub cancel: &'a CancellationToken,
    pub deadline: tokio::time::Instant,
}

impl Call<'_> {
    fn verified(&self) -> Result<(Installed, permission::Verified)> {
        let verified = self.plugins.validate(self.permit)?;
        let (id, generation) = self.permit.binding.chat.as_ref().ok_or(Error::Denied)?;
        let state = self.plugins.lock();
        let item = state.active(id)?;
        if self.cancel.is_cancelled()
            || &item.generation != generation
            || !item.needs_configuration.is_empty()
        {
            return Err(Error::Stale);
        }
        state
            .market
            .installed(&item.package, &self.plugins.0.bundled, &self.plugins.0.p)?;
        Ok((item.clone(), verified))
    }

    async fn rpc(&self, method: &'static str, params: Value) -> Result<Value> {
        self.host
            .call_until(method, params, self.cancel, self.deadline)
            .await
    }

    pub(super) async fn run(&self, params: &mut Value) -> Result<Value> {
        // Each invocation owns its provider worker and preflight connection. Two consumers
        // can run concurrently without sharing an AbortSignal or writing provider preferences.
        let generation = nonce();
        let result = self.dispatch(params, &generation).await;
        self.host.release(&generation, result.is_err()).await;
        if result.is_err() {
            self.host
                .release(&self.permit.binding.generation, true)
                .await;
        }
        result
    }

    fn provider_error(&self, item: &Installed, error: Error) -> Error {
        let mut state = self.plugins.lock();
        let (id, generation) = binding(item);
        if self.cancel.is_cancelled()
            || !state
                .registry
                .get(&id)
                .is_some_and(|p| p.generation == generation)
        {
            return Error::Cancelled;
        }
        match error {
            Error::ConfigurationRequired => {
                let _ = self.plugins.record_configuration(
                    &mut state,
                    item,
                    &self.permit.binding.request,
                    "ai.chat",
                    false,
                    Err(error),
                );
                Error::ProviderRequired
            }
            Error::Load
            | Error::Execution
            | Error::Timeout
            | Error::Bundle
            | Error::Integrity
            | Error::InvalidPackage => {
                self.plugins
                    .record_fault(&mut state, item, &self.permit.binding.request, error);
                Error::ServiceUnavailable
            }
            _ => error,
        }
    }

    async fn dispatch(&self, params: &mut Value, generation: &str) -> Result<Value> {
        let (item, _) = self.verified()?;
        let m = &item.package.manifest;
        let inner = &self.plugins.0;
        let p = &inner.p;
        let failed = |e| self.provider_error(&item, e);
        let script = pkg::load(&inner.root, &item.package, p).map_err(failed)?;
        let data = pkg::storage(&inner.root, &item.package, p)?;
        let options: Vec<_> = m
            .settings
            .iter()
            .filter(|s| s.kind == SettingKind::Dynamic)
            .map(|s| &s.id)
            .collect();
        self.rpc(
            "load",
            json!({
                "generation":generation, "script":script, "commands":[], "options":options,
                "api":m.api, "provides":m.provides, "preflight":m.requires_preflight()
            }),
        )
        .await
        .map_err(failed)?;
        self.plugins.record_loaded(&item, self.cancel)?;
        let mut provider = json!({
            "endpoint":m.permissions.endpoint.is_some(),
            "generation":generation, "context":item.context(&self.permit.locale), "data":data,
            "value_bytes":p.value_bytes, "storage_bytes":p.storage_bytes, "output_bytes":p.output_bytes,
        });
        // Loopback gateways can distinguish callers for local routing. The host supplies
        // the approved identity, never a name chosen by the command or its input.
        if !m.permissions.services.is_empty() {
            provider["context"]["consumer"] = json!(self.permit.binding.id);
        }
        if m.requires_preflight() {
            let mut check = provider.clone();
            check["context"]["command"] = json!("ai.chat");
            let mut reply = self.rpc("preflight", check).await.map_err(failed)?;
            match reply["value"].as_str() {
                Some("ready") => provider["data"] = reply["data"].take(),
                Some("configuration_required") => return Err(failed(Error::ConfigurationRequired)),
                Some("service_unavailable") => return Err(Error::ServiceUnavailable),
                _ => return Err(Error::Protocol),
            }
        }
        let (_, verified) = self.verified()?;
        self.plugins.remember(self.permit)?;
        verified.attach(&mut params["context"], 2);
        params["chat"] = json!(true);
        let mut reply = self.rpc("command", params.clone()).await?;
        let request = reply["chat"].take();
        if !request.as_object().is_some_and(|o| o.len() == 2)
            || ["input", "system"]
                .iter()
                .any(|key| !request[*key].as_str().is_some_and(|v| !v.trim().is_empty()))
            || encode(&request).len() > p.output_bytes
        {
            return Err(Error::InvalidInput);
        }
        self.verified()?;
        provider["context"]["request"] = request;
        let mut answer = self.rpc("chat", provider).await.map_err(failed)?;
        self.verified()?;
        if m.permissions.endpoint.is_some() {
            let body = answer["post"].take();
            let response = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return Err(Error::Cancelled),
                _ = tokio::time::sleep_until(self.deadline) => return Err(Error::GatewayTimeout),
                reply = endpoint::post(&item, body, p.output_bytes) => reply?,
            };
            self.verified()?;
            answer = self
                .rpc("resume", json!({"generation":generation,"answer":response}))
                .await
                .map_err(failed)?;
            self.verified()?;
        }
        let answer = answer["value"].take();
        if !answer.as_str().is_some_and(|v| !v.trim().is_empty())
            || encode(&answer).len() > p.output_bytes
        {
            return Err(Error::InvalidOutput);
        }
        self.rpc(
            "resume",
            json!({"generation":self.permit.binding.generation, "answer":answer}),
        )
        .await
    }
}

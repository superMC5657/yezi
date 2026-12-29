//! Authenticated requests to the configured service. Only the host may test a draft.
use super::*;
use url::Url;
use yezi_net::client_registry::{self, PoolKind};

fn address(raw: &str, path: &str) -> Result<Url> {
    let invalid = Error::InvalidEndpoint;
    if raw.contains(['\\', '?', '#', '@'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
        || !raw.contains("://")
    {
        return Err(invalid);
    }
    let mut url = Url::parse(raw).map_err(|_| invalid)?;
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local(&url)))
    {
        return Err(invalid);
    }
    let prefix = url.path().trim_end_matches('/');
    let suffix = format!("/{path}");
    let full = if prefix.ends_with(&suffix) {
        prefix.to_owned()
    } else {
        format!("{prefix}{suffix}")
    };
    url.set_path(&full);
    if url.as_str().len() > 1024 {
        return Err(invalid);
    }
    Ok(url)
}

fn local(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
}

fn binding(item: &Installed, url: &Url) -> Vec<u8> {
    encode(&(item.package.identity(), url.as_str()))
}

pub(super) fn configure(
    item: &mut Installed,
    mut settings: Settings,
    key: Option<ApiKey>,
) -> Result<()> {
    let m = &item.package.manifest;
    let path = m.permissions.endpoint.as_deref().ok_or(Error::Denied)?;
    let raw = settings.get("endpoint").ok_or(Error::InvalidEndpoint)?;
    let url = address(raw.trim(), path)?;
    if let Some(model) = settings.get_mut("model") {
        *model = model.trim().to_owned();
    }
    if key.is_none()
        && item.protected_key.is_some()
        && item.settings.get("endpoint").map(String::as_str) != Some(url.as_str())
    {
        return Err(Error::ReplaceKey);
    }
    settings.insert("endpoint".into(), url.to_string());
    item.apply_settings(settings)?;
    if let Some(ApiKey(key)) = key {
        item.protected_key = if key.is_empty() {
            None
        } else {
            if key.len() > 4096 || !key.bytes().all(|c| c.is_ascii_graphic()) {
                return Err(Error::InvalidKey);
            }
            Some(hex::encode(protect(
                key.as_bytes(),
                &binding(item, &url),
                true,
            )?))
        };
    }
    Ok(())
}

#[cfg(windows)]
fn protect(bytes: &[u8], entropy: &[u8], seal: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    fn blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: data.len().try_into().map_err(|_| Error::Limit)?,
            pbData: data.as_ptr().cast_mut(),
        })
    }
    let input = blob(bytes)?;
    let extra = blob(entropy)?;
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads the two borrowed buffers synchronously. On success it
    // returns a LocalAlloc buffer of cbData bytes owned by this call.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                &extra,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &extra,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(Error::Storage);
        }
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let value = data.to_vec();
        data.fill(0);
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: &[u8], _: bool) -> Result<Vec<u8>> {
    Err(Error::Unsupported)
}

pub(super) async fn post(item: &Installed, body: Value, limit: usize) -> Result<Value> {
    if !body.is_object() || encode(&body).len() > limit {
        return Err(Error::InvalidInput);
    }
    exchange(item, Some(body), limit).await
}

impl Plugins {
    pub(super) async fn probe_models(
        &self,
        id: String,
        generation: String,
        request: String,
        endpoint: String,
        key: Option<ApiKey>,
    ) -> Result<Reply> {
        let (mut draft, cancel) = {
            let mut state = self.lock();
            let item = state.active(&id)?;
            if item.generation != generation {
                return Err(Error::Stale);
            }
            if item.package.manifest.permissions.models_path.is_none() {
                return Err(Error::Denied);
            }
            state
                .market
                .installed(&item.package, &self.0.bundled, &self.0.p)?;
            (
                item.clone(),
                state.register(&id, &request, &self.0.p, self.0.runtime.epoch())?,
            )
        };
        // Use the same address and key replacement rules as Save, on an isolated copy.
        let probe = async {
            let mut settings = draft.settings.clone();
            settings.insert("endpoint".into(), endpoint);
            configure(&mut draft, settings, key)?;
            let limit = self.0.p.output_bytes;
            let body = exchange(&draft, None, limit).await?;
            model_choices(body, limit).map(Reply::Output)
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            _ = tokio::time::sleep(Duration::from_secs(10)) => Err(Error::GatewayTimeout),
            result = probe => result,
        };
        let mut state = self.lock();
        state.jobs.remove(&request);
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if state.active(&id)?.generation != generation {
            return Err(Error::Stale);
        }
        result
    }
}

fn model_choices(body: Value, limit: usize) -> Result<Value> {
    let rows = body["data"].as_array().ok_or(Error::ModelsUnavailable)?;
    if !body["error"].is_null() {
        return Err(Error::ModelsUnavailable);
    }
    let mut seen = std::collections::HashSet::new();
    let mut choices = Vec::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        if id.is_empty()
            || id.trim() != id
            || id.len() > 1024
            || id.chars().any(char::is_control)
            || !seen.insert(id)
        {
            continue;
        }
        choices.push(json!({"value":id,"label":id}));
    }
    if choices.is_empty() && !rows.is_empty() {
        return Err(Error::ModelsUnavailable);
    }
    let value = Value::Array(choices);
    if encode(&value).len() > limit {
        return Err(Error::Limit);
    }
    Ok(value)
}

async fn exchange(item: &Installed, body: Option<Value>, limit: usize) -> Result<Value> {
    let permissions = &item.package.manifest.permissions;
    let path = permissions.endpoint.as_deref().ok_or(Error::Denied)?;
    let chat_url = address(
        item.settings
            .get("endpoint")
            .ok_or(Error::InvalidEndpoint)?,
        path,
    )?;
    // The key remains bound to the canonical chat URL even for a sibling GET.
    let models = body.is_none();
    let mut url = chat_url.clone();
    if models {
        let relative = permissions.models_path.as_deref().ok_or(Error::Denied)?;
        let base = chat_url
            .path()
            .strip_suffix(path)
            .ok_or(Error::InvalidEndpoint)?;
        url.set_path(&format!("{base}{relative}"));
    }
    let client = if local(&url) {
        client_registry::current().client(
            PoolKind::PluginEndpoint,
            &yezi_net::proxy::ProxySnapshot::direct(),
            &[],
        )
    } else {
        client_registry::configured(PoolKind::PluginEndpoint, &[])
    }
    .map_err(|_| Error::ServiceUnavailable)?;
    let mut request = match body {
        Some(body) => client.post(url.clone()).json(&body),
        None => client.get(url.clone()),
    };
    let mut key = Vec::new();
    if let Some(ciphertext) = &item.protected_key {
        let bytes = hex::decode(ciphertext).map_err(|_| Error::Storage)?;
        key = protect(&bytes, &binding(item, &chat_url), false)?;
        request = request.bearer_auth(std::str::from_utf8(&key).map_err(|_| Error::Storage)?);
    }
    let mut response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            Error::GatewayTimeout
        } else {
            Error::ServiceUnavailable
        }
    })?;
    if response.url() != &url {
        return Err(Error::Denied);
    }
    match response.status().as_u16() {
        200 => (),
        401 | 403 => return Err(Error::GatewayAuth),
        404 | 405 | 501 if models => return Err(Error::ModelsUnavailable),
        408 | 504 => return Err(Error::GatewayTimeout),
        413 => return Err(Error::Limit),
        429 => return Err(Error::RateLimited),
        _ => return Err(Error::ServiceUnavailable),
    }
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(Error::Limit);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| Error::ServiceUnavailable)?
    {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(Error::Limit);
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| {
        if models {
            Error::ModelsUnavailable
        } else {
            Error::InvalidOutput
        }
    })?;
    // An endpoint may accidentally echo request headers even on a 200 response.
    if !key.is_empty()
        && contains_key(
            &value,
            std::str::from_utf8(&key).map_err(|_| Error::Storage)?,
        )
    {
        return Err(Error::InvalidOutput);
    }
    Ok(value)
}

fn contains_key(value: &Value, key: &str) -> bool {
    // Local servers often accept a short placeholder like "x". A substring match
    // on those values would reject ordinary fields such as "text".
    let reflected = |s: &str| {
        if key.len() >= 8 {
            s.contains(key)
        } else {
            s == key || s.contains(&format!("Bearer {key}"))
        }
    };
    match value {
        Value::String(s) => reflected(s),
        Value::Object(o) => o.iter().any(|(k, v)| reflected(k) || contains_key(v, key)),
        Value::Array(a) => a.iter().any(|v| contains_key(v, key)),
        _ => false,
    }
}

#[test]
fn endpoints_accept_base_and_full_paths_and_reject_implicit_credentials() {
    assert!(!contains_key(&json!({"text":"example"}), "x"));
    assert!(contains_key(&json!({"header":"Bearer x"}), "x"));
    for raw in [
        "https://example.org/custom/v1/",
        "https://example.org/custom/v1/chat/completions",
    ] {
        assert_eq!(
            address(raw, "chat/completions").unwrap().as_str(),
            "https://example.org/custom/v1/chat/completions"
        );
    }
    for raw in [
        "http://127.0.0.1:8080/v1",
        "http://localhost:9000",
        "http://[::1]:443/v1",
    ] {
        assert!(address(raw, "chat/completions").is_ok());
    }
    for raw in [
        "http://example.org",
        "https://abc@host",
        "https://host/#token",
        "https://host/?key=x",
        "file:///a",
        "http://localhost.example.org",
        "https://host/\n",
    ] {
        assert_eq!(
            address(raw, "chat/completions"),
            Err(Error::InvalidEndpoint)
        );
    }
}

#[cfg(windows)]
#[tokio::test]
async fn authenticated_post_rejects_redirects_and_never_returns_errors_or_reflected_keys() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/custom/v1", listener.local_addr().unwrap());
    let manifest =
        Manifest::parse(include_bytes!("../../../../plugins/openai/plugin.json")).unwrap();
    let mut item: Installed = serde_json::from_value(json!({
        "package": { "manifest":manifest, "source":"bundled", "digest":"example" },
        "enabled":true,"settings":{},"generation":"example"
    }))
    .unwrap();
    let settings = Settings::from([
        ("endpoint".into(), url.clone()),
        ("model".into(), "choice".into()),
    ]);
    let secret = "fixture-only-credential";
    configure(&mut item, settings.clone(), Some(secret.to_owned().into())).unwrap();
    let saved = json!(item);
    assert!(saved.get("protected_key").is_none());
    for (status, reply, expected) in [
        (307, "{}", Err(Error::ServiceUnavailable)),
        (401, "{}", Err(Error::GatewayAuth)),
        (429, "{}", Err(Error::RateLimited)),
        (504, "{}", Err(Error::GatewayTimeout)),
        (
            200,
            r#"{"header":"Bearer fixture-only-credential"}"#,
            Err(Error::InvalidOutput),
        ),
        (200, "invalid", Err(Error::InvalidOutput)),
        (200, r#"{"answer":true}"#, Ok(json!({"answer":true}))),
    ] {
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            while !data.ends_with(b"\r\n\r\n") {
                data.push(stream.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(data).unwrap().to_lowercase();
            assert!(headers.starts_with("post /custom/v1/chat/completions "));
            assert!(headers.contains("authorization: bearer fixture-only-credential\r\n"));
            let mut body = [0; 2];
            stream.read_exact(&mut body).await.unwrap();
            assert_eq!(&body, b"{}");
            let response = format!("HTTP/1.1 {status} Test\r\nConnection: close\r\nLocation: {url}/redirected\r\nContent-Length: {}\r\n\r\n{reply}",reply.len());
            stream.write_all(response.as_bytes()).await.unwrap();
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(post(&item, json!({}), 1024), serve)
        })
        .await
        .unwrap();
        assert_eq!(result, expected);
    }
    item.settings
        .insert("endpoint".into(), format!("{url}/other"));
    assert_eq!(post(&item, json!({}), 1024).await, Err(Error::Storage));
}

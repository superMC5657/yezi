use super::*;
use yezi_net::client_registry::{configured, PoolKind};
use yezi_net::executor::HttpError;

fn transport_error(error: impl Into<HttpError>) -> Error {
    let cause = error.into();
    if let HttpError::Transport(ref source) = cause {
        yezi_net::proxy::note_transport_error(source);
    }
    if cause.is_timeout() {
        Error::Timeout
    } else {
        Error::Download
    }
}

pub(super) enum Reply {
    Signed { body: Vec<u8>, tag: Option<String> },
    Unchanged,
}

fn valid_tag(tag: &str) -> bool {
    (2..=256).contains(&tag.len())
        && tag.starts_with('"')
        && tag.ends_with('"')
        && tag[1..tag.len() - 1]
            .bytes()
            .all(|c| c.is_ascii_graphic() && c != b'"')
}

impl Config {
    pub(super) async fn fetch(&self, condition: Option<&str>) -> Result<Reply> {
        let url = self.origin()?;
        // Reuse the no-redirect manifest pool. No API credentials, fallback mirrors or cookies.
        let client = configured(PoolKind::CatalogManifest, &[]).map_err(|_| Error::Download)?;
        let mut request = client
            .get(url.clone())
            .timeout(Duration::from_secs(self.timeout_seconds));
        if let Some(tag) = condition {
            request = request.header("If-None-Match", tag);
        }
        let mut response = request.send().await.map_err(transport_error)?;
        if response.url() != &url {
            return Err(Error::Denied);
        }
        let mut values = response.headers().get_all("etag").iter();
        let tag = values
            .next()
            .and_then(|v| v.to_str().ok())
            .filter(|s| valid_tag(s))
            .map(str::to_owned);
        if values.next().is_some() {
            return Err(Error::Integrity);
        }
        match response.status().as_u16() {
            304 if condition.is_some() && tag.as_deref() == condition => {
                return Ok(Reply::Unchanged)
            }
            304 => return Err(Error::Stale),
            200 => (),
            _ => return Err(Error::Download),
        }
        if response
            .content_length()
            .is_some_and(|size| size > self.index_bytes as u64)
        {
            return Err(Error::Limit);
        }
        let mut body = Vec::new();
        while let Some(data) = response.chunk().await.map_err(transport_error)? {
            if body.len() + data.len() > self.index_bytes {
                return Err(Error::Limit);
            }
            body.extend_from_slice(&data);
        }
        Ok(Reply::Signed { body, tag })
    }
}

impl Plan {
    pub async fn download(
        &self,
        config: &Config,
        dir: &Path,
        progress: impl Fn(usize),
    ) -> Result<tempfile::TempPath> {
        use tokio::io::AsyncWriteExt;
        let index = config.origin()?;
        let url = index.join(&self.path).map_err(|_| Error::Denied)?;
        if url.origin() != index.origin() || url.path() != format!("/{}.zip", self.package.digest) {
            return Err(Error::Denied);
        }
        let client = configured(PoolKind::CatalogManifest, &[]).map_err(|_| Error::Download)?;
        let mut response = client
            .get(url.clone())
            .timeout(Duration::from_secs(config.timeout_seconds))
            .send()
            .await
            .map_err(transport_error)?;
        if response.url() != &url || response.status().as_u16() != 200 {
            return Err(Error::Download);
        }
        if response
            .content_length()
            .is_some_and(|size| size != self.total as u64)
        {
            return Err(Error::Integrity);
        }
        fs::create_dir_all(dir)?;
        let (file, path) = tempfile::NamedTempFile::new_in(dir)?.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut received = 0;
        let mut last = 0;
        while let Some(data) = response.chunk().await.map_err(transport_error)? {
            received += data.len();
            if received > self.total {
                return Err(Error::Limit);
            }
            file.write_all(&data).await?;
            if last == 0 || received == self.total || received - last >= self.total.div_ceil(100) {
                progress(received);
                last = received;
            }
        }
        if received != self.total {
            return Err(Error::Integrity);
        }
        file.flush().await?;
        Ok(path)
    }
}

//! A signed index binds the publisher ledger and distribution metadata.
//! The host decides separately which signed combinations it is allowed to run.
mod admission;
mod distribution;
pub(crate) use distribution::{compatible_identity, Plan};
mod discovery;
mod ledger;
mod store;
mod transport;

pub(crate) use store::Store;

use super::*;
use crate::bundle::{Bundles, Record};
use crate::package as pkg;
use ledger::{Ledger, Release};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub index_url: String,
    root_key: String,
    official_key: String,
    pub index_bytes: usize,
    pub timeout_seconds: u64,
    lifetime_seconds: u64,
    pub downloads: usize,
    #[serde(skip)]
    isolated: bool,
}

impl Config {
    fn origin(&self) -> Result<url::Url> {
        let url = url::Url::parse(&self.index_url).map_err(|_| Error::Denied)?;
        let allowed = if self.isolated {
            url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1")
                && url.port().is_some_and(|p| p > 0)
        } else {
            url.scheme() == "https"
        };
        if !allowed
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/index.json"
            || url.as_str() != self.index_url
            || !ledger::is_hash(&self.root_key)
            || self.official_key == self.root_key
            || (!self.official_key.is_empty() && !ledger::is_hash(&self.official_key))
        {
            return Err(Error::Denied);
        }
        Ok(url)
    }
}

// No environment variable, user config, API request or plugin can select a test origin.
#[cfg(any(test, feature = "test-isolated-config"))]
impl Policy {
    pub fn isolated_market(mut self, index: &str, root: &str, official: &str) -> Result<Self> {
        self.market.index_url = index.to_owned();
        self.market.root_key = root.to_owned();
        self.market.official_key = official.to_owned();
        self.market.isolated = true;
        self.market.origin()?;
        Ok(self)
    }

    /// Review local release inputs without fetching anything, installing or loading code.
    pub fn review_market(
        &self,
        resources: PathBuf,
        files: &Path,
        signed: &[u8],
        previous: Option<&[u8]>,
        now: u64,
    ) -> Result<Vec<Package>> {
        let bundled = Bundles::open(resources, self);
        if bundled.error() {
            return Err(Error::Bundle);
        }
        let previous = previous
            .map(|bytes| Ledger::authenticate(bytes, self))
            .transpose()?;
        let index = Ledger::authenticate(signed, self)?;
        index.accept_after(previous.as_ref(), now)?;
        let mut packages = Vec::new();
        for release in &index.packages {
            if !release.listed {
                continue;
            }
            let package = index.admit(release, self, &bundled, "windows-x86_64")?;
            let bytes = pkg::read(&files.join(&release.record.path), self.zip_bytes)?;
            release.verify_archive(&bytes, &package, self)?;
            packages.push(package);
        }
        Ok(packages)
    }
}

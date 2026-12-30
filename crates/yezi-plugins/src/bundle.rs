//! A package is official only when the client-pinned index attests to its identity and bytes.
use super::*;
use crate::package as pkg;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: u32,
    packages: Vec<Record>,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub id: String,
    pub publisher: String,
    pub official: bool,
    pub version: String,
    pub api: u32,
    pub requires: Vec<String>,
    pub manifest: Value,
    pub bytes: usize,
    pub sha256: String,
    pub path: String,
    pub history: Vec<String>,
    pub summary: String,
    pub summary_en: Option<String>,
    pub icon: OfferIcon,
}

struct Resource {
    path: PathBuf,
    offer: Offer,
    failed: AtomicBool,
    history: Vec<String>,
}

pub(crate) struct Bundles {
    root: PathBuf,
    resources: Vec<Resource>,
    /// Every pinned ID in index order, including those whose archive is damaged.
    claims: Vec<(String, OfferIcon)>,
    error: bool,
}

impl Bundles {
    pub fn open(root: PathBuf, policy: &Policy) -> Self {
        let mut bundles = Self {
            root,
            resources: vec![],
            claims: vec![],
            error: false,
        };
        let Ok(index) = bundles.read_index(policy) else {
            bundles.error = true;
            return bundles;
        };
        bundles.claims = index
            .packages
            .iter()
            .map(|p| (p.id.clone(), p.icon))
            .collect();
        let unique: HashSet<_> = index.packages.iter().map(|p| &p.id).collect();
        if unique.len() != index.packages.len() {
            bundles.error = true;
            return bundles;
        }
        let mut paths = HashSet::new();
        for record in index.packages {
            if !paths.insert(record.path.to_lowercase()) {
                bundles.error = true;
                bundles.resources.clear();
                break;
            }
            match record.verify(&bundles.root, policy) {
                Ok(resource) => bundles.resources.push(resource),
                Err(_) => bundles.error = true,
            }
        }
        bundles
    }

    fn pinned(&self, policy: &Policy) -> Result<Vec<u8>> {
        if !self.root.is_absolute() || !pkg::regular(&self.root)?.is_dir() {
            return Err(Error::Integrity);
        }
        let bytes = pkg::read(&self.root.join("index.json"), policy.zip_bytes)?;
        if digest(&bytes) != policy.bundled_index_sha256 {
            return Err(Error::Integrity);
        }
        Ok(bytes)
    }
    fn read_index(&self, policy: &Policy) -> Result<Index> {
        let bytes = self.pinned(policy)?;
        let index: Index = serde_json::from_slice(&bytes).map_err(|_| Error::Integrity)?;
        if index.format != 1 || index.packages.is_empty() {
            return Err(Error::Integrity);
        }
        Ok(index)
    }
    fn resource(&self, id: &str) -> Result<&Resource> {
        self.resources
            .iter()
            .find(|r| r.offer.package.manifest.id == id)
            .ok_or(Error::Bundle)
    }

    pub fn official(&self, id: &str) -> Option<&Package> {
        self.resource(id).ok().map(|r| &r.offer.package)
    }

    pub fn claims(&self, id: &str) -> bool {
        self.claims.iter().any(|(claimed, _)| claimed == id)
    }

    pub fn tone(&self, id: &str) -> u8 {
        self.claims
            .iter()
            .find(|(claimed, _)| claimed == id)
            .map_or_else(|| hashed_tone(id), |(_, icon)| icon.tone())
    }

    /// Registrations keep their shelf when the index or an archive is unreadable.
    fn builtin(&self, id: &str, installed: Option<&Installed>) -> bool {
        self.claims(id)
            || installed.is_some_and(|i| match i.package.source {
                Source::Bundled => true,
                Source::Market => self.claims.is_empty() && pkg::reserved(id, API),
                _ => false,
            })
    }

    pub fn shelves(
        &self,
        offers: &[Offer],
        notices: &Map<String, MarketNotice>,
        installed: &Map<String, Installed>,
    ) -> Shelves {
        let builtin = |id: &str| self.builtin(id, installed.get(id));
        let offered = |id: &str| offers.iter().any(|o| o.package.manifest.id == id);
        let mut shelves = Shelves {
            // A damaged archive that was never installed has nothing to describe it.
            builtin: self
                .claims
                .iter()
                .map(|(id, _)| id)
                .filter(|id| {
                    offered(id) || installed.contains_key(*id) || notices.contains_key(*id)
                })
                .cloned()
                .collect(),
            discover: offers
                .iter()
                .map(|o| &o.package.manifest.id)
                .chain(notices.keys().filter(|id| !offered(id)))
                .filter(|id| !builtin(id))
                .cloned()
                .collect(),
            installed: vec![],
        };
        for id in installed.keys().filter(|id| !self.claims(id)) {
            if builtin(id) {
                shelves.builtin.push(id.clone());
            } else {
                shelves.installed.push(id.clone());
            }
        }
        shelves
    }

    pub fn error(&self) -> bool {
        self.error
            || self
                .resources
                .iter()
                .any(|r| r.failed.load(Ordering::Acquire))
    }

    pub fn path(&self, id: &str) -> Result<PathBuf> {
        Ok(self.resource(id)?.path.clone())
    }

    pub fn checked_path(&self, id: &str, policy: &Policy) -> Result<PathBuf> {
        let resource = self.resource(id)?;
        self.check_files(resource, policy)?;
        Ok(resource.path.clone())
    }

    fn check_files(&self, resource: &Resource, policy: &Policy) -> Result<()> {
        let valid = self.pinned(policy).is_ok()
            && pkg::read(&resource.path, policy.zip_bytes)
                .is_ok_and(|file| digest(&file) == resource.offer.package.digest);
        resource.failed.store(!valid, Ordering::Release);
        if valid {
            Ok(())
        } else {
            Err(Error::Bundle)
        }
    }

    /// Only the current artifact may enter an install transaction.
    pub fn verify_install(&self, package: &Package, policy: &Policy) -> Result<()> {
        if package.source == Source::Bundled {
            if self.resource(&package.manifest.id)?.offer.package.digest != package.digest {
                return Err(Error::Bundle);
            }
        } else if self.claims.is_empty() && package.manifest.id.starts_with("dev.yezi.") {
            return Err(Error::Identity);
        }
        self.verify_installed(package, policy)
    }

    /// A newer client may endorse previously installed bytes for continued use and rollback.
    pub fn verify_installed(&self, package: &Package, policy: &Policy) -> Result<()> {
        let m = &package.manifest;
        if package.source != Source::Bundled {
            return if pkg::reserved(&m.id, m.api) || self.claims(&m.id) {
                Err(Error::Identity)
            } else {
                Ok(())
            };
        }
        let resource = self.resource(&m.id)?;
        if !resource.accepts(package) {
            return Err(Error::Bundle);
        }
        self.check_files(resource, policy)
    }

    pub fn discovery(&self, installed: &Map<String, Installed>) -> Vec<Offer> {
        self.resources
            .iter()
            .map(|r| {
                let mut offer = r.offer.clone();
                let p = &offer.package;
                if let Some(current) = installed.get(&p.manifest.id) {
                    offer.action = if current.purge_pending || !r.accepts(&current.package) {
                        OfferAction::Conflict
                    } else if p.digest == current.package.digest {
                        OfferAction::Installed
                    } else if pkg::newer(&p.manifest.version, &current.package.manifest.version) {
                        OfferAction::Update
                    } else {
                        OfferAction::Conflict
                    };
                }
                offer
            })
            .collect()
    }
}

impl Resource {
    fn accepts(&self, package: &Package) -> bool {
        let latest = &self.offer.package;
        pkg::same(package, latest)
            && (package.digest == latest.digest && package.manifest == latest.manifest
                || (self.history.contains(&package.digest)
                    && package.manifest.api == latest.manifest.api
                    && pkg::newer(&latest.manifest.version, &package.manifest.version)))
    }
}

impl Record {
    fn verify(self, root: &Path, p: &Policy) -> Result<Resource> {
        if !self.official
            || !pkg::reserved(&self.id, self.api)
            || self.api != API
            || self.publisher.trim().is_empty()
            || !self.path.strip_suffix(".zip").is_some_and(key)
            || self.bytes > p.zip_bytes
            || self.history.iter().any(|d| {
                d.len() != 64 || !d.bytes().all(|c| c.is_ascii_hexdigit()) || d == &self.sha256
            })
        {
            return Err(Error::Integrity);
        }
        let path = root.join(self.path);
        let bytes = pkg::read(&path, p.zip_bytes)?;
        if bytes.len() != self.bytes
            || digest(&bytes) != self.sha256
            || pkg::raw_manifest(&bytes, p)? != self.manifest
        {
            return Err(Error::Integrity);
        }
        let package = pkg::inspect(&bytes, Source::Bundled, p)?;
        let m = &package.manifest;
        if m.id != self.id
            || m.publisher != self.publisher
            || m.version != self.version
            || m.api != self.api
            || m.requires != self.requires
        {
            return Err(Error::Integrity);
        }
        Ok(Resource {
            path,
            failed: AtomicBool::new(false),
            offer: Offer {
                package,
                action: OfferAction::Install,
                summary: self.summary,
                summary_en: self.summary_en,
                icon: self.icon,
                tone: self.icon.tone(),
            },
            history: self.history,
        })
    }
}

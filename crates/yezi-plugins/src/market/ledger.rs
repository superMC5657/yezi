use super::*;
use ring::signature::{UnparsedPublicKey, ED25519};
use std::collections::{BTreeSet, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ledger {
    format: u32,
    source: String,
    pub sequence: u64,
    pub issued: u64,
    pub expires: u64,
    publishers: Vec<Publisher>,
    pub packages: Vec<Release>,
    revocations: BTreeSet<Revocation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publisher {
    publisher: String,
    keys: Vec<AuthorKey>,
    ids: BTreeSet<String>,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct AuthorKey {
    public: String,
    since: u64,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    published: u64,
    pub record: Record,
    pub listed: bool,
    pub app: String,
    pub notes: String,
    pub target: String,
    pub mode: String,
    pub reviewed: bool,
    pub key: String,
    signature: String,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
enum Revocation {
    Publisher { publisher: String },
    Key { key: String },
    Id { id: String },
    Version { id: String, version: String },
    Digest { sha256: String },
}

pub(super) fn is_hash(text: &str) -> bool {
    canonical_hex(text, 64)
}

fn canonical_hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn verify(key: &str, domain: &[u8], message: &[u8], signature: &str) -> Result<()> {
    if !canonical_hex(signature, 128) {
        return Err(Error::Signature);
    }
    let public = hex::decode(key).map_err(|_| Error::Signature)?;
    let signature = hex::decode(signature).map_err(|_| Error::Signature)?;
    UnparsedPublicKey::new(&ED25519, public)
        .verify(&[domain, message].concat(), &signature)
        .map_err(|_| Error::Signature)
}

impl Ledger {
    /// Authentication also applies to an expired disk snapshot. Its revocations never expire.
    pub fn authenticate(bytes: &[u8], p: &Policy) -> Result<Self> {
        let cfg = &p.market;
        cfg.origin()?;
        if bytes.len() > cfg.index_bytes {
            return Err(Error::Limit);
        }
        let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Error::Integrity)?;
        let raw = envelope.payload.as_bytes();
        verify(&cfg.root_key, b"yezi-index-v1\0", raw, &envelope.signature)?;
        reject_duplicate_keys(raw)?;
        let ledger: Self = serde_json::from_slice(raw).map_err(|_| Error::Integrity)?;
        if ledger.format != 1
            || ledger.sequence == 0
            || ledger.source != cfg.index_url
            || ledger.issued >= ledger.expires
            || ledger.expires - ledger.issued > cfg.lifetime_seconds
        {
            return Err(Error::Integrity);
        }
        ledger.validate(p)?;
        Ok(ledger)
    }

    fn validate(&self, p: &Policy) -> Result<()> {
        let mut owners = Map::new();
        let mut publishers = HashSet::new();
        let mut keys = HashSet::new();
        for owner in &self.publishers {
            if !label(&owner.publisher)
                || owner.publisher.trim() != owner.publisher
                || !publishers.insert(owner.publisher.to_lowercase())
                || owner.keys.is_empty()
                || owner
                    .keys
                    .windows(2)
                    .any(|pair| pair[0].since >= pair[1].since)
                || owner.keys.iter().any(|k| {
                    !is_hash(&k.public)
                        || !keys.insert(&k.public)
                        || k.public == p.market.root_key
                        || k.since == 0
                        || k.since > self.sequence
                })
                || owner
                    .ids
                    .iter()
                    .any(|id| !valid_id(id) || owners.insert(id, owner).is_some())
            {
                return Err(Error::Identity);
            }
        }
        for rule in &self.revocations {
            let ok = match rule {
                Revocation::Publisher { publisher } => label(publisher),
                Revocation::Key { key } => is_hash(key),
                Revocation::Id { id } => valid_id(id),
                Revocation::Version { id, version } => {
                    valid_id(id) && semver::Version::parse(version).is_ok()
                }
                Revocation::Digest { sha256 } => is_hash(sha256),
            };
            if !ok {
                return Err(Error::Integrity);
            }
        }
        let mut versions = HashSet::new();
        let mut paths = HashSet::new();
        for release in &self.packages {
            let r = &release.record;
            let owner = owners.get(&r.id).ok_or(Error::Identity)?;
            let signing_key = owner
                .keys
                .iter()
                .rev()
                .find(|k| k.since <= release.published);
            let mut version = semver::Version::parse(&r.version).map_err(|_| Error::Integrity)?;
            version.build = semver::BuildMetadata::EMPTY;
            if owner.publisher != r.publisher
                || release.published > self.sequence
                || signing_key.is_none_or(|k| k.public != release.key)
                || !versions.insert((&r.id, version))
                || !paths.insert(&r.path)
            {
                return Err(Error::Identity);
            }
            if !is_hash(&r.sha256)
                || r.path != format!("{}.zip", r.sha256)
                || r.bytes == 0
                || r.bytes > p.zip_bytes
                || !r.history.is_empty()
                || r.manifest["id"] != r.id
                || r.manifest["publisher"] != r.publisher
                || r.manifest["version"] != r.version
                || r.manifest["api"] != r.api
                || encode(&r.manifest).len() > p.manifest_bytes
                || !label(&release.target)
                || !label(&release.mode)
                || !label(&release.app)
                || r.requires.iter().any(|c| !label(c))
                || semver::VersionReq::parse(&release.app).is_err()
                || !label(&r.summary)
                || r.summary_en.as_deref().is_some_and(|s| !label(s))
                || !label(&release.notes)
            {
                return Err(Error::Integrity);
            }
            release.verify_digest(&r.sha256)?;
        }
        Ok(())
    }

    pub fn accept_after(&self, previous: Option<&Self>, now: u64) -> Result<()> {
        if now < self.issued || now >= self.expires {
            return Err(Error::Expired);
        }
        if let Some(old) = previous {
            if self.sequence <= old.sequence
                || self.issued < old.issued
                || !old.revocations.is_subset(&self.revocations)
                || old.publishers.iter().any(|prior| {
                    !self.publishers.iter().any(|current| {
                        current.publisher == prior.publisher
                            && current.keys.starts_with(&prior.keys)
                            && current.keys[prior.keys.len()..]
                                .iter()
                                .all(|k| k.since > old.sequence)
                            && prior.ids.is_subset(&current.ids)
                    })
                })
                || old.packages.iter().any(|prior| {
                    !self.packages.iter().any(|current| {
                        prior.record == current.record
                            && prior.key == current.key
                            && prior.signature == current.signature
                            && prior.published == current.published
                    })
                })
                || self
                    .packages
                    .iter()
                    .filter(|item| item.published <= old.sequence)
                    .count()
                    != old.packages.len()
            {
                return Err(Error::History);
            }
        }
        Ok(())
    }

    /// A key or publisher can be revoked at a new index location that does not
    /// repeat every old signing record. Only authenticated histories participate.
    pub fn revoked_in<'a>(
        history: impl Iterator<Item = &'a Self> + Clone,
        package: &Package,
    ) -> bool {
        let m = &package.manifest;
        history
            .clone()
            .flat_map(|index| &index.revocations)
            .any(|r| match r {
                Revocation::Publisher { publisher } => {
                    m.publisher == *publisher
                        || history
                            .clone()
                            .flat_map(|i| &i.publishers)
                            .any(|owner| owner.publisher == *publisher && owner.ids.contains(&m.id))
                }
                Revocation::Key { key } => history.clone().flat_map(|i| &i.packages).any(|item| {
                    item.key == *key
                        && (item.record.sha256 == package.digest
                            || item.record.id == m.id
                                && pkg::same_release(&item.record.version, &m.version))
                }),
                Revocation::Id { id } => &m.id == id,
                Revocation::Version { id, version } => {
                    &m.id == id && pkg::same_release(&m.version, version)
                }
                Revocation::Digest { sha256 } => &package.digest == sha256,
            })
    }
}

impl Release {
    pub(super) fn verify_digest(&self, sha256: &str) -> Result<()> {
        let hash = hex::decode(sha256).map_err(|_| Error::Signature)?;
        verify(&self.key, b"yezi-package-v1\0", &hash, &self.signature)
    }
}

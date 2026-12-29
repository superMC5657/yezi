use super::*;
use semver::{Version, VersionReq};

impl Ledger {
    pub fn admit(
        &self,
        release: &Release,
        policy: &Policy,
        bundled: &Bundles,
        target: &str,
    ) -> Result<Package> {
        let r = &release.record;
        if r.api == 1
            && self.packages.iter().any(|prior| {
                prior.record.id == r.id
                    && prior.record.api >= API
                    && pkg::newer(&r.version, &prior.record.version)
            })
        {
            return Err(Error::UnsupportedApi);
        }
        if r.api == 1 {
            // The local v1 reader permits descriptive extensions. Online review uses a
            // closed set so an installer hook cannot masquerade as optional metadata.
            let fields = r.manifest.as_object().ok_or(Error::InvalidPackage)?;
            if fields.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "api"
                        | "id"
                        | "entry"
                        | "name"
                        | "name_en"
                        | "version"
                        | "publisher"
                        | "purpose"
                        | "purpose_en"
                        | "requires"
                        | "description"
                        | "paid"
                        | "forwarding"
                        | "commands"
                        | "permissions"
                        | "settings"
                )
            }) || fields
                .get("purpose_en")
                .is_some_and(|v| !v.as_str().is_some_and(label))
                || fields.get("description").is_some_and(|v| !v.is_string())
                || !r.manifest["forwarding"].is_boolean()
                || !r.manifest["paid"].is_boolean()
                || !r.manifest["purpose"].as_str().is_some_and(label)
                || r.manifest["commands"].as_array().is_some_and(|rows| {
                    rows.iter().any(|c| {
                        c.as_object().is_some_and(|obj| {
                            obj.keys().any(|k| {
                                !matches!(k.as_str(), "id" | "title" | "title_en" | "location")
                            })
                        })
                    })
                })
            {
                return Err(Error::InvalidPackage);
            }
        }
        let manifest = Manifest::parse(&encode(&r.manifest))?;
        let capabilities = manifest.capabilities();
        if capabilities.len() != r.requires.len()
            || capabilities != r.requires.iter().map(String::as_str).collect()
        {
            return Err(Error::UnsupportedCapability);
        }
        let package = Package {
            manifest,
            digest: r.sha256.clone(),
            source: Source::Market,
        };
        if Self::revoked_in(std::iter::once(self), &package) {
            return Err(Error::Revoked);
        }
        let m = &package.manifest;
        if let Some(official) = bundled.official(&r.id) {
            if !r.official
                || release.key != policy.market.official_key
                || m.publisher != official.manifest.publisher
                || m.api != official.manifest.api
                || (pkg::same_release(&m.version, &official.manifest.version)
                    && package.digest != official.digest)
            {
                return Err(Error::Identity);
            }
            let original = &official.manifest;
            if original.permissions != m.permissions
                || original.forwarding != m.forwarding
                || original.paid != m.paid
                || original.provides != m.provides
                || original.capabilities() != capabilities
                || original.commands != m.commands
                || original.settings != m.settings
                || original.purpose != m.purpose
                || original.purpose_en != m.purpose_en
            {
                return Err(Error::Unreviewed);
            }
        } else {
            if r.official
                || pkg::reserved(&r.id, API)
                || r.publisher.eq_ignore_ascii_case("yezi")
                || release.key == policy.market.official_key
            {
                return Err(Error::Identity);
            }
            if !m.provides.is_empty()
                || m.forwarding
                || m.paid
                || !m.permissions.services.is_empty()
                || !m.permissions.network.is_empty()
                || m.settings.iter().any(|s| s.kind == SettingKind::Dynamic)
                || !capabilities.iter().all(|&c| {
                    matches!(
                        c,
                        "content.readme"
                            | "content.changelog"
                            | "catalog.selection"
                            | "result.markdown"
                            | "result.text"
                            | "result.table"
                    )
                })
            {
                return Err(Error::Unreviewed);
            }
        }
        if !release.reviewed || !policy.market.isolated || release.mode != "shared-bun" {
            return Err(Error::Unreviewed);
        }
        if target != "windows-x86_64"
            || release.target != target
            || !policy.targets.contains_key(target)
        {
            return Err(Error::Unsupported);
        }
        if !VersionReq::parse(&release.app).is_ok_and(|range| {
            range.matches(&Version::parse(env!("CARGO_PKG_VERSION")).expect("client semver"))
        }) {
            return Err(Error::Incompatible);
        }
        Ok(package)
    }
}

impl Release {
    pub fn verify_archive(&self, bytes: &[u8], expected: &Package, p: &Policy) -> Result<()> {
        if bytes.len() != self.record.bytes
            || digest(bytes) != expected.digest
            || expected.digest != self.record.sha256
            || expected.source != Source::Market
        {
            return Err(Error::Integrity);
        }
        self.verify_digest(&expected.digest)?;
        if pkg::raw_manifest(bytes, p)? != self.record.manifest {
            return Err(Error::Integrity);
        }
        pkg::script(bytes, expected, p)?;
        Ok(())
    }
}

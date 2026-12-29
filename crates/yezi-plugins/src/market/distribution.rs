use super::*;

pub(crate) fn compatible_identity(a: &Package, b: &Package) -> bool {
    pkg::same(a, b)
        || matches!(
            (&a.source, &b.source),
            (Source::Market, Source::Bundled) | (Source::Bundled, Source::Market)
        ) && a.manifest.id == b.manifest.id
            && a.manifest.publisher == b.manifest.publisher
}

pub(crate) struct Plan {
    pub package: Package,
    pub sequence: u64,
    pub total: usize,
    pub path: String,
}

impl Store {
    fn release(&self, package: &Package) -> Result<(&Ledger, &Release)> {
        self.check(package)?;
        let view = self.current.as_ref().ok_or(Error::History)?;
        let (release, admitted) = view
            .ledger
            .packages
            .iter()
            .zip(&view.admitted)
            .find(|(r, _)| r.record.sha256 == package.digest)
            .ok_or(Error::Identity)?;
        let expected = admitted.as_ref().map_err(|e| *e)?;
        if expected.manifest != package.manifest || package.source != Source::Market {
            return Err(Error::Identity);
        }
        if !self.preview
            && semver::Version::parse(&package.manifest.version).is_ok_and(|v| !v.pre.is_empty())
        {
            return Err(Error::Incompatible);
        }
        Ok((&view.ledger, release))
    }

    /// A trusted package may be withdrawn from distribution and still executable.
    fn listing(&self, package: &Package) -> Result<bool> {
        if package.source == Source::Market {
            return self.release(package).map(|(_, release)| release.listed);
        }
        self.check(package)?;
        Ok(package.source != Source::Bundled
            || !self
                .current
                .as_ref()
                .is_some_and(|v| v.withdrawn_bundles.contains(&package.digest)))
    }

    pub fn executable(&self, package: &Package) -> Result<()> {
        self.listing(package).map(|_| ())
    }

    pub fn distributable(&self, package: &Package) -> Result<()> {
        if self.listing(package)? {
            Ok(())
        } else {
            Err(Error::Delisted)
        }
    }

    pub(super) fn restriction(&self, package: &Package) -> Option<MarketRestriction> {
        self.distributable(package)
            .err()
            .map(|reason| MarketRestriction {
                reason,
                blocked: reason != Error::Delisted,
            })
    }

    pub fn installed(&self, package: &Package, bundled: &Bundles, p: &Policy) -> Result<()> {
        self.executable(package)?;
        if package.source != Source::Market {
            bundled.verify_installed(package, p)?;
        }
        Ok(())
    }

    fn available(&self, package: &Package, sequence: u64) -> Result<(&Ledger, &Release)> {
        let (ledger, release) = self.release(package)?;
        if !release.listed {
            return Err(Error::Delisted);
        }
        if ledger.sequence != sequence {
            return Err(Error::Stale);
        }
        match self.info().state {
            MarketState::Verified => Ok((ledger, release)),
            MarketState::Expired => Err(Error::Expired),
            _ => Err(Error::Download),
        }
    }

    /// Failed package transfers do not invalidate the signed index or other offers.
    pub fn download_failed(&mut self, plan: &Plan, bundled: &Bundles) {
        let id = &plan.package.manifest.id;
        if self.available(&plan.package, plan.sequence).is_ok()
            && bundled
                .official(id)
                .is_some_and(|p| self.distributable(p).is_ok())
        {
            self.fallback
                .insert(id.clone(), plan.package.digest.clone());
        }
    }

    pub fn plan(
        &self,
        id: &str,
        digest: &str,
        bundled: &Bundles,
        installed: &Map<String, Installed>,
    ) -> Result<Plan> {
        let (offers, info) = self.discovery(bundled, installed);
        let item = offers
            .into_iter()
            .find(|o| o.package.manifest.id == id && o.package.source == Source::Market)
            .ok_or_else(|| {
                info.notices
                    .get(id)
                    .map_or(Error::Stale, |notice| notice.reason)
            })?;
        let sequence = info.sequence.ok_or(Error::Stale)?;
        let (_, release) = self.available(&item.package, sequence)?;
        if digest != item.package.digest
            || !matches!(item.action, OfferAction::Install | OfferAction::Update)
        {
            return Err(Error::Stale);
        }
        Ok(Plan {
            package: item.package,
            sequence,
            total: release.record.bytes,
            path: release.record.path.clone(),
        })
    }

    pub fn verify_new(
        &self,
        package: &Package,
        sequence: Option<u64>,
        bundled: &Bundles,
        p: &Policy,
    ) -> Result<()> {
        self.distributable(package)?;
        match (package.source.clone(), sequence) {
            (Source::Market, Some(sequence)) => {
                let (ledger, release) = self.available(package, sequence)?;
                let target = host_target();
                ledger.admit(release, p, bundled, &target)?;
                Ok(())
            }
            (Source::Market, None) | (_, Some(_)) => Err(Error::Identity),
            _ => bundled.verify_install(package, p),
        }
    }

    pub fn verify_bytes(
        &self,
        package: &Package,
        sequence: Option<u64>,
        bytes: &[u8],
        p: &Policy,
    ) -> Result<()> {
        if let Some(sequence) = sequence {
            let (_, release) = self.available(package, sequence)?;
            release.verify_archive(bytes, package, p)
        } else {
            pkg::script(bytes, package, p).map(|_| ())
        }
    }
}

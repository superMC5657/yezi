use super::*;
use std::collections::BTreeSet;

fn matches(words: &[String], parts: &[&str]) -> bool {
    let text = parts.join(" ").to_lowercase();
    words.iter().all(|w| text.contains(w))
}

fn package_matches(words: &[String], m: &Manifest, summary: &str, english: Option<&str>) -> bool {
    matches(
        words,
        &[
            &m.name,
            m.name_en.as_deref().unwrap_or_default(),
            &m.id,
            &m.publisher,
            &m.provides.join(" "),
            summary,
            english.unwrap_or_default(),
            &m.purpose,
            m.purpose_en.as_deref().unwrap_or_default(),
            &m.capabilities().into_iter().collect::<Vec<_>>().join(" "),
        ],
    )
}

impl Snapshot {
    fn offer(&self, id: &str) -> Option<&Offer> {
        self.discovery.iter().find(|o| o.package.manifest.id == id)
    }

    fn package(&self, id: &str) -> Option<&Package> {
        self.plugins
            .get(id)
            .map(|p| &p.package)
            .or_else(|| self.offer(id).map(|o| &o.package))
    }

    pub(crate) fn official(&self) -> Vec<String> {
        let published = |id: &str, p: &Package| {
            self.offer(id).is_some_and(|o| o.package.digest == p.digest)
                && self.market.publications.get(id).is_some_and(|r| r.official)
        };
        self.shelves
            .builtin
            .iter()
            .chain(&self.shelves.discover)
            .chain(&self.shelves.installed)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|id| {
                self.package(id).is_some_and(|p| match p.source {
                    Source::Bundled => true,
                    Source::Market => published(id, p),
                    _ => false,
                })
            })
            .cloned()
            .collect()
    }

    /// One already on but unfinished comes first, then one that needs no other software.
    pub(crate) fn connect(&self) -> Option<String> {
        let providers: Vec<_> = self
            .shelves
            .builtin
            .iter()
            .chain(&self.shelves.installed)
            .filter_map(|id| Some((id, &self.package(id)?.manifest)))
            .filter(|(_, m)| m.provides_chat())
            .collect();
        providers
            .iter()
            .find(|(id, _)| self.plugins.get(*id).is_some_and(|p| p.enabled))
            .or_else(|| {
                providers
                    .iter()
                    .find(|(_, m)| m.permissions.endpoint.is_some())
            })
            .or_else(|| providers.first())
            .map(|(id, _)| (*id).clone())
    }

    /// Search is local and never sends queries to a market or to a plugin.
    /// It removes entries from each shelf without moving them. `updates`, `official` and
    /// `connect` stay complete.
    pub fn search(&mut self, query: &str) -> Result<()> {
        if query.len() > 1024 {
            return Err(Error::InvalidInput);
        }
        let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Ok(());
        }
        let mut matched = std::collections::HashSet::new();
        self.discovery.retain(|o| {
            let m = &o.package.manifest;
            let keep = package_matches(&words, m, &o.summary, o.summary_en.as_deref());
            if keep {
                matched.insert(m.id.clone());
            }
            keep
        });
        self.plugins.retain(|id, p| {
            matched.contains(id) || package_matches(&words, &p.package.manifest, "", None)
        });
        self.market
            .publications
            .retain(|id, _| matched.contains(id));
        self.market.notices.retain(|id, n| {
            matched.contains(id)
                || matches(
                    &words,
                    &[
                        id,
                        &n.name,
                        n.name_en.as_deref().unwrap_or_default(),
                        &n.publisher,
                        &n.requires.join(" "),
                    ],
                )
        });
        let Self {
            shelves,
            discovery,
            plugins,
            market,
            ..
        } = self;
        for shelf in [
            &mut shelves.builtin,
            &mut shelves.discover,
            &mut shelves.installed,
        ] {
            shelf.retain(|id| {
                plugins.contains_key(id)
                    || market.notices.contains_key(id)
                    || discovery.iter().any(|o| o.package.manifest.id == *id)
            });
        }
        Ok(())
    }
}

fn action(item: &Package, current: Option<&Installed>) -> Result<OfferAction> {
    let Some(current) = current else {
        return Ok(OfferAction::Install);
    };
    let old = &current.package;
    if current.purge_pending || !compatible_identity(item, old) {
        return Err(Error::Identity);
    }
    if item.digest == old.digest && item.manifest == old.manifest {
        return Ok(OfferAction::Installed);
    }
    if pkg::newer(&old.manifest.version, &item.manifest.version) {
        return Ok(OfferAction::Installed);
    }
    if item.manifest.api < old.manifest.api {
        return Err(Error::UnsupportedApi);
    }
    if !pkg::newer(&item.manifest.version, &old.manifest.version) {
        return Err(Error::Identity);
    }
    Ok(OfferAction::Update)
}

impl MarketNotice {
    fn from_release(release: &Release, reason: Error) -> Self {
        let r = &release.record;
        Self {
            app: Some(release.app.clone()),
            target: Some(release.target.clone()),
            name: r.manifest["name"]
                .as_str()
                .filter(|v| label(v))
                .unwrap_or(&r.id)
                .into(),
            name_en: r.manifest["name_en"]
                .as_str()
                .filter(|v| label(v))
                .map(str::to_owned),
            publisher: r.publisher.clone(),
            version: r.version.clone(),
            api: r.api,
            requires: r.requires.clone(),
            reason,
        }
    }
    fn from_package(p: &Package, reason: Error) -> Self {
        let m = &p.manifest;
        Self {
            app: None,
            target: None,
            name: m.name.clone(),
            name_en: m.name_en.clone(),
            publisher: m.publisher.clone(),
            version: m.version.clone(),
            api: m.api,
            requires: m.capabilities().into_iter().map(str::to_owned).collect(),
            reason,
        }
    }
}

impl Store {
    pub fn discovery(
        &self,
        bundled: &Bundles,
        installed: &Map<String, Installed>,
    ) -> (Vec<Offer>, MarketInfo) {
        let mut info = self.info();
        for (id, item) in installed {
            if let Some(restriction) = self.restriction(&item.package) {
                info.installed.insert(id.clone(), restriction);
            }
            if let Some(previous) = &item.previous {
                if let Err(reason) = self.executable(previous) {
                    info.rollback.insert(id.clone(), reason);
                }
            }
        }
        let mut offers = bundled.discovery(installed);
        offers.retain_mut(|offer| {
            let p = &offer.package;
            let id = &p.manifest.id;
            if let Err(e) = self.distributable(p) {
                offer.action = OfferAction::Conflict;
                info.notices
                    .insert(id.clone(), MarketNotice::from_package(p, e));
                if e == Error::Delisted {
                    return false;
                }
            } else if let Some(current) = installed
                .get(id)
                .filter(|c| c.package.source == Source::Market)
            {
                offer.action = action(p, Some(current)).unwrap_or(OfferAction::Conflict);
            }
            true
        });
        let Some(view) = &self.current else {
            return (offers, info);
        };
        for (release, admitted) in view.ledger.packages.iter().zip(&view.admitted) {
            let r = &release.record;
            let current = installed.get(&r.id);
            if !release.listed
                || !self.preview
                    && semver::Version::parse(&r.version).is_ok_and(|v| !v.pre.is_empty())
            {
                continue;
            }
            let existing = offers.iter().position(|o| o.package.manifest.id == r.id);
            let result = admitted.as_ref().map_err(|e| *e).and_then(|p| {
                self.check(p)?;
                let act = action(p, current)?;
                Ok((p, act))
            });
            let (package, mut act) = match result {
                Ok(pair) => pair,
                Err(e) => {
                    if info
                        .notices
                        .get(&r.id)
                        .is_none_or(|n| pkg::newer(&r.version, &n.version))
                        && existing.is_none_or(|i| {
                            !pkg::newer(&offers[i].package.manifest.version, &r.version)
                        })
                    {
                        info.notices
                            .insert(r.id.clone(), MarketNotice::from_release(release, e));
                    }
                    continue;
                }
            };
            if let Some(i) = existing {
                let old = &offers[i].package;
                let trusted = self.check(old).is_ok();
                if trusted && !pkg::newer(&r.version, &old.manifest.version) {
                    continue;
                }
                if trusted && old.source == Source::Bundled {
                    if info.state != MarketState::Verified {
                        continue;
                    }
                    if let Some(failed) = self.fallback.get(&r.id) {
                        if failed == &r.sha256 {
                            info.notices.insert(
                                r.id.clone(),
                                MarketNotice::from_release(release, Error::Download),
                            );
                        }
                        continue;
                    }
                }
            }
            if info
                .notices
                .get(&r.id)
                .is_some_and(|n| pkg::newer(&r.version, &n.version))
            {
                info.notices.remove(&r.id);
            }
            if info.state != MarketState::Verified && act != OfferAction::Installed {
                act = OfferAction::Conflict;
                let reason = if info.state == MarketState::Expired {
                    Error::Expired
                } else {
                    Error::Download
                };
                info.notices
                    .entry(r.id.clone())
                    .or_insert_with(|| MarketNotice::from_release(release, reason));
            }
            info.publications.insert(
                r.id.clone(),
                Publication {
                    official: r.official,
                    notes: release.notes.clone(),
                    app: release.app.clone(),
                    target: release.target.clone(),
                    bytes: r.bytes,
                },
            );
            let offer = Offer {
                package: package.clone(),
                summary: r.summary.clone(),
                summary_en: r.summary_en.clone(),
                icon: r.icon,
                tone: bundled.tone(&r.id),
                action: act,
            };
            match existing {
                Some(i) => offers[i] = offer,
                None => offers.push(offer),
            }
        }
        (offers, info)
    }
}

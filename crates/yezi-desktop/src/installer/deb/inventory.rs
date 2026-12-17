//! Read the system package inventory once. A repository/display name never
//! identifies a package, and an absent file alone never identifies its replacement.
use super::{
    install::{logical_path, Identity},
    policy::QUERY,
    Host,
};
use std::{collections::BTreeMap, sync::Arc};
use yezi_model::models::{InstalledApp, VersionSource};
pub(in crate::installer) struct InventorySource(Arc<dyn Host>);
impl InventorySource {
    pub(in crate::installer) fn new(state: &dyn super::InstallerHost) -> Result<Self, String> {
        super::host(state).map(Self)
    }
    pub(in crate::installer) fn read(&self) -> Result<Inventory<'_>, String> {
        let rows = self.0.query(
            QUERY,
            &[
                "-W",
                "-f=${Package}|${Architecture}|${Version}|${db:Status-Status}\n",
            ],
        )?;
        let mut all = BTreeMap::new();
        let mut sentinel = false;
        for line in rows.lines() {
            let (label, status) = line.rsplit_once('|').ok_or("dpkg 清单不完整")?;
            if matches!(status, "config-files" | "not-installed") {
                continue;
            }
            let identity = Identity::parse(label)?;
            if label.starts_with("dpkg|") && status == "installed" {
                sentinel = true;
            }
            if all
                .insert(identity.id(), (identity, status.to_owned()))
                .is_some()
            {
                return Err("dpkg 身份不唯一".into());
            }
        }
        if !sentinel {
            return Err("dpkg 状态未知".into());
        }
        Ok(Inventory { sys: &*self.0, all })
    }
}
pub(in crate::installer) enum Observed {
    Unchanged,
    Missing,
    Changed(Box<InstalledApp>, String),
    Uncertain,
}
pub(in crate::installer) struct Inventory<'a> {
    sys: &'a dyn Host,
    all: BTreeMap<String, (Identity, String)>,
}
impl Inventory<'_> {
    pub(in crate::installer) fn app(&self, app: &InstalledApp, prior: &str) -> Observed {
        let Ok(old) = Identity::parse(prior) else {
            return Observed::Uncertain;
        };
        let Some((current, status)) = self.all.get(&old.id()) else {
            return Observed::Missing;
        };
        if status != "installed" {
            return Observed::Uncertain;
        }
        let Ok(old_path) = logical_path(self.sys, &app.install_path) else {
            return Observed::Uncertain;
        };
        if &old == current
            && current.attest(self.sys, &old_path).ok().as_deref() == Some(prior)
            && std::path::Path::new(&app.install_path).is_file()
        {
            return Observed::Unchanged;
        }
        if let Some(key) = super::install::selected_entry_key(prior) {
            return match current.inspect_explicit(self.sys, &[old_path], key) {
                Err(_) => Observed::Uncertain,
                Ok(Some((path, _))) if &old == current && path == app.install_path => {
                    Observed::Unchanged
                }
                // The old selected command cannot be replaced by another one
                // just because the distributor changed this package externally.
                Ok(_) => Observed::Missing,
            };
        }
        let selected = prior.ends_with("|choice|unbound") && &old == current;
        let located = current.locate(self.sys, &[old_path, app.app_name.clone()]);
        if selected && located.as_ref().is_ok_and(|p| p != &app.install_path) {
            // A hidden row retains the instance-bound choice. Only an explicit,
            // reverified scanner selection can associate a new launch target.
            return Observed::Missing;
        }
        let Ok(path) = located else {
            // dpkg has the package, but do not keep a stale executable visible.
            return match std::fs::metadata(&app.install_path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Observed::Missing,
                Ok(_) if current.owns(self.sys, &app.install_path) == Ok(false) => {
                    Observed::Missing
                }
                _ => Observed::Uncertain,
            };
        };
        if prior.ends_with("|unbound") && &old == current && path == app.install_path {
            // An explicitly selected launch entry is already bound to this
            // generation. A normal inventory pass is not new ownership evidence.
            return Observed::Unchanged;
        }
        let Ok(logical) = logical_path(self.sys, &path) else {
            return Observed::Uncertain;
        };
        let Ok(mut proof) = current.attest(self.sys, &logical) else {
            return Observed::Uncertain;
        };
        if prior.ends_with("|unbound") {
            proof = format!("{}|unbound", current.label());
        }
        let mut next = app.clone();
        next.install_path = path;
        if next.version_source != VersionSource::Manual {
            next.version = current.display_version();
            next.version_source = VersionSource::Auto;
        }
        // The old GitHub asset is no longer evidence of the externally installed bytes.
        if next.install_method == "deb" {
            next.asset_sha256.clear();
        }
        Observed::Changed(Box::new(next), proof)
    }
}

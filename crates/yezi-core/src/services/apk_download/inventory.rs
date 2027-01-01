//! Only a confirmed system session or an explicit, rechecked link creates a
//! managed package. A catalog identifier alone is never installation evidence.
use super::{
    install::{ApkInstaller, ObservedPackage},
    *,
};
use crate::services::{apk_inspection::version_code, catalog_detail::browse::mapping};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Origin {
    Yezi,
    Manual,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Visibility {
    Confirmed,
    Removed,
    Restricted,
    Conflict,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Project {
    pub(super) release_repo: String,
    app_name: String,
    pub(super) package_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Managed {
    pub(super) id: String,
    pub(super) app_id: String,
    pub(super) app_name: String,
    pub(super) package_name: String,
    pub(super) release_repo: String,
    pub(super) origin: Origin,
    pub(super) visibility: Visibility,
    pub(super) version: String,
    #[serde(default)]
    pub(super) release_id: Option<String>,
    #[serde(with = "version_code")]
    pub(super) version_code: u64,
    pub(super) version_name: Option<String>,
    pub(super) signer_sha256: Vec<String>,
    pub(super) update: Option<updates::Check>,
}

#[derive(Deserialize, Debug)]
pub struct PackageReport {
    status: String,
    installed: Option<ObservedPackage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub version_code: String,
    pub signer_sha256: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionTarget {
    package_name: String,
    #[serde(flatten)]
    expected: Expected,
}

#[derive(Debug, Serialize)]
pub struct InstallPreview {
    pub id: String,
    pub(super) previous: Option<Managed>,
    #[serde(flatten)]
    pub requirements: InstallRequirements,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct InstallRequirements {
    #[serde(skip)]
    pub unverified: bool,
    pub source_changed: bool,
}

impl InstallRequirements {
    pub fn check(self, request: &install::StartInstall) -> Result<()> {
        request.check_digest_consent(self.unverified)?;
        if self.source_changed && !request.allow_source_change {
            return Err("source_changed");
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Link,
    Unlink,
    Open,
    Uninstall,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManageApk {
    app_id: String,
    id: String,
    action: Action,
}

impl ManageApk {
    pub fn is_uninstall(&self) -> bool {
        self.action == Action::Uninstall
    }
}

fn token(state: &AppState) -> Result<String> {
    state
        .db()
        .map_err(|_| STORAGE)?
        .apk_inventory_token()
        .map_err(|_| STORAGE)
}

pub(super) fn managed(state: &AppState) -> Result<Vec<Managed>> {
    state
        .db()
        .map_err(|_| STORAGE)?
        .apk_inventory()
        .map_err(|_| STORAGE)?
        .into_iter()
        .map(|(json, legacy)| {
            if legacy {
                install::legacy(&json)
            } else {
                serde_json::from_str(&json).map_err(|_| STORAGE)
            }
        })
        .collect()
}

pub(super) fn save(state: &AppState, row: &Managed) -> Result<()> {
    let body = serde_json::to_string(row).map_err(|_| STORAGE)?;
    state
        .db()
        .map_err(|_| STORAGE)?
        .set_apk_inventory(&row.package_name, Some(&body))
        .map_err(|_| STORAGE)
}

pub(super) fn same_signers(a: &[String], b: &[String]) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.iter().enumerate().all(|(i, s)| {
            yezi_model::digest::is_sha256_hex(s)
                && !a[..i].iter().any(|p| p.eq_ignore_ascii_case(s))
                && b.iter().any(|p| p.eq_ignore_ascii_case(s))
        })
}

impl PackageReport {
    fn visible(self, name: &str) -> Result<ObservedPackage> {
        match (self.status.as_str(), self.installed) {
            ("absent", None) => Err("not_installed"),
            ("visible", Some(f)) if f.package_name == name && f.version_code > 0 => {
                if !same_signers(&f.signer_sha256, &f.signer_sha256) {
                    return Err("signature");
                }
                Ok(f)
            }
            _ => Err("not_visible"),
        }
    }
}

impl Managed {
    pub(super) fn expected(&self) -> Expected {
        Expected {
            version_code: self.version_code.to_string(),
            signer_sha256: self.signer_sha256.clone(),
        }
    }

    fn verify(&self, actual: &ObservedPackage) -> Result<()> {
        if !same_signers(&self.signer_sha256, &actual.signer_sha256) {
            return Err("signature");
        }
        if self.visibility != Visibility::Confirmed
            || self.version_code != actual.version_code
            || self.version_name != actual.version_name
        {
            return Err("stale");
        }
        Ok(())
    }

    fn reconcile(
        &mut self,
        state: &AppState,
        report: Result<PackageReport>,
        pending: Option<install::PendingVersion>,
    ) -> Result<bool> {
        let mut changed = false;
        let status = match report.and_then(|r| r.visible(&self.package_name)) {
            Ok(f) if same_signers(&self.signer_sha256, &f.signer_sha256) => {
                // A matching target still needs a successful system receipt.
                if pending == Some(install::PendingVersion::Waiting(f.version_code)) {
                    return Ok(false);
                }
                if pending == Some(install::PendingVersion::Unknown(f.version_code))
                    && self.version_code != f.version_code
                {
                    Visibility::Restricted
                } else {
                    if f.version_code != self.version_code || f.version_name != self.version_name {
                        self.version_code = f.version_code;
                        self.version_name = f.version_name;
                        self.version.clear();
                        self.release_id = None;
                        self.update = None;
                        changed = true;
                    }
                    Visibility::Confirmed
                }
            }
            Ok(_) | Err("signature") => Visibility::Conflict,
            Err("not_installed") => Visibility::Removed,
            Err(_) => Visibility::Restricted,
        };
        if changed || self.visibility != status {
            self.id = token(state)?;
            self.visibility = status;
            save(state, self)?;
            return Ok(true);
        }
        Ok(false)
    }
}

pub(super) fn mapping_for(state: &AppState, app: &str) -> Result<Project> {
    let (repo, name) = {
        let db = state.db().map_err(|_| STORAGE)?;
        (
            db.release_source(app).map_err(|_| "conflict")?,
            db.get_catalog_app(app)
                .map_err(|_| STORAGE)?
                .ok_or("conflict")?
                .name,
        )
    };
    let package = mapping::resolve(state, app, &repo)
        .map_err(|_| "conflict")?
        .ok_or("conflict")?
        .name;
    Ok(Project {
        release_repo: repo,
        app_name: name,
        package_name: package,
    })
}

fn vacant(state: &AppState, app: &str, package: &str) -> Result<()> {
    if managed(state)?
        .iter()
        .any(|row| row.app_id == app || row.package_name == package)
    {
        return Err("conflict");
    }
    install::idle(state, app, package)
}

impl CoreRuntime {
    pub async fn preview_apk_link(
        &self,
        app: String,
        system: &impl ApkInstaller,
    ) -> Result<Managed> {
        let app = crate::services::require_app_id(&app).map_err(|_| "conflict")?;
        let project = app.clone();
        let (generation, mapping) = self
            .install_access(move |s, r| {
                r.link_generation += 1;
                r.link_preview = None;
                let mapping = mapping_for(s, &project)?;
                vacant(s, &project, &mapping.package_name)?;
                Ok((r.link_generation, mapping))
            })
            .await?;
        let f = system
            .package(&mapping.package_name)
            .await?
            .visible(&mapping.package_name)?;
        self.install_access(move |s, r| {
            if generation != r.link_generation || mapping_for(s, &app)? != mapping {
                return Err("stale");
            }
            vacant(s, &app, &mapping.package_name)?;
            let row = Managed {
                app_id: app,
                app_name: mapping.app_name,
                package_name: mapping.package_name,
                release_repo: mapping.release_repo,
                origin: Origin::Manual,
                visibility: Visibility::Confirmed,
                id: token(s)?,
                version: String::new(),
                release_id: None,
                version_code: f.version_code,
                version_name: f.version_name,
                signer_sha256: f.signer_sha256,
                update: None,
            };
            r.link_preview = Some(row.clone());
            Ok(row)
        })
        .await
    }

    pub async fn manage_apk(&self, request: ManageApk, system: &impl ApkInstaller) -> Result<()> {
        let ManageApk { app_id, id, action } = request;
        let app = crate::services::require_app_id(&app_id).map_err(|_| "stale")?;
        let link = action == Action::Link;
        let unlink = action == Action::Unlink;
        let target = self
            .install_access(move |s, r| {
                let row = if link {
                    let preview = r
                        .link_preview
                        .as_ref()
                        .filter(|p| p.id == id && p.app_id == app)
                        .ok_or("stale")?;
                    vacant(s, &app, &preview.package_name)?;
                    r.link_preview.take().ok_or("stale")?
                } else {
                    managed(s)?
                        .into_iter()
                        .find(|p| p.id == id && p.app_id == app)
                        .ok_or("stale")?
                };
                install::idle(s, &app, &row.package_name)?;
                if unlink {
                    s.db()
                        .map_err(|_| STORAGE)?
                        .set_apk_inventory(&row.package_name, None)
                        .map_err(|_| STORAGE)?;
                    r.revision += 1;
                    return Ok(None);
                }
                Ok(Some(row))
            })
            .await?;
        let Some(row) = target else { return Ok(()) };
        let actual = system
            .package(&row.package_name)
            .await?
            .visible(&row.package_name)?;
        row.verify(&actual)?;
        let target = self
            .install_access(move |s, r| {
                install::idle(s, &row.app_id, &row.package_name)?;
                if link {
                    vacant(s, &row.app_id, &row.package_name)?;
                    let project = mapping_for(s, &row.app_id)?;
                    if project.release_repo != row.release_repo
                        || project.package_name != row.package_name
                        || project.app_name != row.app_name
                    {
                        return Err("stale");
                    }
                    save(s, &row)?;
                    r.revision += 1;
                    return Ok(None);
                }
                if !managed(s)?
                    .iter()
                    .any(|p| p.id == row.id && p.app_id == row.app_id)
                {
                    return Err("stale");
                }
                Ok(Some(ActionTarget {
                    expected: row.expected(),
                    package_name: row.package_name,
                }))
            })
            .await?;
        if let Some(target) = target {
            system.launch(target, action == Action::Uninstall).await?;
        }
        Ok(())
    }

    pub(super) async fn package_for_attempt(
        &self,
        attempt: String,
        system: &impl ApkInstaller,
    ) -> Result<PackageReport> {
        let package = self
            .install_access(move |_, r| Ok(r.completed_task(&attempt)?.package_name.clone()))
            .await?;
        system.package(&package).await
    }

    pub async fn preview_apk_install(
        &self,
        attempt: String,
        system: &impl ApkInstaller,
    ) -> Result<InstallPreview> {
        let report = self.package_for_attempt(attempt.clone(), system).await?;
        self.install_access(move |s, r| {
            let task = r.completed_task(&attempt)?;
            preview(s, task, report)
        })
        .await
    }

    /// Give the prompt its own identity. Only the shell keeps the deterministic
    /// binding that reserve() rechecks against the current attempt and inventory.
    pub async fn apk_install_prompt(
        &self,
        attempt: String,
        system: &impl ApkInstaller,
    ) -> Result<(InstallPreview, String)> {
        let mut preview = self.preview_apk_install(attempt, system).await?;
        let id = self.install_access(|state, _| token(state)).await?;
        let binding = std::mem::replace(&mut preview.id, id);
        Ok((preview, binding))
    }

    pub(super) async fn reconcile_inventory(&self, system: &impl ApkInstaller) -> Result<u64> {
        let (generation, rows) = self
            .install_access(|s, r| {
                r.observation += 1;
                Ok((r.observation, managed(s)?))
            })
            .await?;
        if rows.is_empty() {
            return Ok(generation);
        }
        let mut observations = Vec::new();
        for row in rows {
            observations.push((row.id, system.package(&row.package_name).await));
        }
        self.install_access(move |s, r| {
            if r.observation != generation {
                return Ok(generation);
            }
            let mut current = managed(s)?;
            let pending = install::pending_versions(s)?;
            for (id, report) in observations {
                if let Some(row) = current.iter_mut().find(|p| p.id == id) {
                    if row.reconcile(s, report, pending.get(&row.package_name).copied())? {
                        r.revision += 1;
                    }
                }
            }
            Ok(generation)
        })
        .await
    }
}

pub(super) fn preview(
    state: &AppState,
    task: &Task,
    report: PackageReport,
) -> Result<InstallPreview> {
    let actual = report.visible(&task.package_name);
    let mut related = managed(state)?
        .into_iter()
        .filter(|p| p.app_id == task.app_id || p.package_name == task.package_name);
    let row = related.next();
    if related.next().is_some()
        || row
            .as_ref()
            .is_some_and(|p| p.app_id != task.app_id || p.package_name != task.package_name)
    {
        return Err("conflict");
    }
    let previous = match (row, actual) {
        (None, Err("not_installed")) => None,
        (Some(row), Err("not_installed")) if row.visibility == Visibility::Removed => None,
        (None, Ok(_)) => return Err("unlinked"),
        (_, Err(reason)) => return Err(reason),
        (Some(row), Ok(installed)) => {
            row.verify(&installed)?;
            let facts = task.facts.as_ref().ok_or(STALE)?;
            if !same_signers(&installed.signer_sha256, &facts.signer_sha256) {
                return Err("signature");
            }
            match facts.version_code.cmp(&installed.version_code) {
                std::cmp::Ordering::Less => return Err("downgrade"),
                std::cmp::Ordering::Equal => return Err("same_version"),
                std::cmp::Ordering::Greater => Some(row),
            }
        }
    };
    let source_changed = previous
        .as_ref()
        .is_some_and(|p| p.release_repo != task.release_repo);
    let id = match &previous {
        None => task.attempt_id.clone(),
        Some(row) => {
            yezi_model::sha256_digest_hex(format!("{}:{}", task.attempt_id, row.id).as_bytes())
        }
    };
    Ok(InstallPreview {
        id,
        previous,
        requirements: InstallRequirements {
            unverified: task.status == Status::CompletedUnverified,
            source_changed,
        },
    })
}

#[cfg(test)]
pub(super) fn fixture(app_id: &str, package_name: &str) -> Managed {
    Managed {
        id: app_id.into(),
        app_id: app_id.into(),
        app_name: app_id.into(),
        package_name: package_name.into(),
        release_repo: app_id.into(),
        origin: Origin::Yezi,
        visibility: Visibility::Confirmed,
        version: "v1".into(),
        release_id: None,
        version_code: 1,
        version_name: Some("1".into()),
        signer_sha256: vec!["a".repeat(64)],
        update: None,
    }
}

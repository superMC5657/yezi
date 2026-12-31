//! Only a confirmed system session or an explicit, rechecked link creates a
//! managed package. A catalog identifier alone is never installation evidence.
use super::{
    install::{ApkInstaller, ObservedPackage},
    *,
};
use crate::services::{apk_inspection::version_code, catalog_detail::browse::mapping};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Managed {
    pub(super) id: String,
    pub(super) app_id: String,
    pub(super) app_name: String,
    pub(super) package_name: String,
    pub(super) release_repo: String,
    pub(super) origin: String,
    pub(super) visibility: String,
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
    pub(super) id: String,
    pub(super) previous: Option<Managed>,
    pub(super) source_changed: bool,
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
        if self.visibility != "confirmed"
            || self.version_code != actual.version_code
            || self.version_name != actual.version_name
        {
            return Err("stale");
        }
        Ok(())
    }

    fn reconcile(&mut self, state: &AppState, report: Result<PackageReport>) -> Result<bool> {
        let mut changed = false;
        let status = match report.and_then(|r| r.visible(&self.package_name)) {
            Ok(f) if same_signers(&self.signer_sha256, &f.signer_sha256) => {
                if f.version_code != self.version_code || f.version_name != self.version_name {
                    self.version_code = f.version_code;
                    self.version_name = f.version_name;
                    self.version.clear();
                    self.release_id = None;
                    self.update = None;
                    changed = true;
                }
                "confirmed"
            }
            Ok(_) | Err("signature") => "conflict",
            Err("not_installed") => "removed",
            Err(_) if self.visibility == "removed" => "removed",
            Err(_) => "restricted",
        };
        if changed || self.visibility != status {
            self.id = token(state)?;
            self.visibility = status.into();
            save(state, self)?;
            return Ok(true);
        }
        Ok(false)
    }
}

pub(super) fn mapping_for(state: &AppState, app: &str) -> Result<(String, String, String)> {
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
    Ok((repo, name, package))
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
        let mapping = self
            .install_access(move |s, _| {
                let mapping = mapping_for(s, &project)?;
                vacant(s, &project, &mapping.2)?;
                Ok(mapping)
            })
            .await?;
        let f = system.package(&mapping.2).await?.visible(&mapping.2)?;
        self.install_access(move |s, r| {
            if mapping_for(s, &app)? != mapping {
                return Err("stale");
            }
            vacant(s, &app, &mapping.2)?;
            let row = Managed {
                app_id: app,
                app_name: mapping.1,
                package_name: mapping.2,
                release_repo: mapping.0,
                origin: "manual".into(),
                visibility: "confirmed".into(),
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
                    let (repo, _, name) = mapping_for(s, &row.app_id)?;
                    if repo != row.release_repo || name != row.package_name {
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
        let id = attempt.clone();
        let package = self
            .install_access(move |_, r| {
                Ok(r.tasks
                    .iter()
                    .find(|t| t.attempt_id == id && t.complete())
                    .ok_or(STALE)?
                    .package_name
                    .clone())
            })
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
            let task = r
                .tasks
                .iter()
                .find(|t| t.attempt_id == attempt && t.complete())
                .ok_or(STALE)?;
            preview(s, task, report)
        })
        .await
    }

    pub(super) async fn reconcile_inventory(&self, system: &impl ApkInstaller) -> Result<()> {
        let (generation, rows) = self
            .install_access(|s, r| {
                r.observation += 1;
                Ok((r.observation, managed(s)?))
            })
            .await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut observations = Vec::new();
        for row in rows {
            observations.push((row.id, system.package(&row.package_name).await));
        }
        self.install_access(move |s, r| {
            if r.observation != generation {
                return Ok(());
            }
            let mut current = managed(s)?;
            for (id, report) in observations {
                if let Some(row) = current.iter_mut().find(|p| p.id == id) {
                    match install::idle(s, &row.app_id, &row.package_name) {
                        Ok(()) => {
                            if row.reconcile(s, report)? {
                                r.revision += 1;
                            }
                        }
                        Err("already_started") => continue,
                        Err(reason) => return Err(reason),
                    }
                }
            }
            Ok(())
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
        (Some(row), Err("not_installed")) if row.visibility == "removed" => None,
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
        source_changed,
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
        origin: "yezi".into(),
        visibility: "confirmed".into(),
        version: "v1".into(),
        release_id: None,
        version_code: 1,
        version_name: Some("1".into()),
        signer_sha256: vec!["a".repeat(64)],
        update: None,
    }
}

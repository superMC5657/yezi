//! Full names include version, CPU and resource identity. A bundle gives a
//! bounded list, never a guessed device choice; the current user's registration
//! supplies the one main member Windows actually deployed.
use super::{external_check::Program, external_identity::ExpectedProduct};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Intent {
    pub members: Vec<(String, String)>, // (OS-computed package full name, AUMID)
}
impl Intent {
    pub fn read(expected: &ExpectedProduct) -> Option<Self> {
        let stamp = expected.native_stamp.as_deref()?.strip_prefix("appx.v1:")?;
        if stamp.len() > 256 * 1024 {
            return None;
        }
        let intent: Self = serde_json::from_str(stamp).ok()?;
        (expected.product.starts_with("appx:")
            && !intent.members.is_empty()
            && intent.members.len() <= 128
            && intent.members.iter().all(|(name, id)| {
                !name.is_empty() && !id.is_empty() && name.len() <= 256 && id.len() <= 256
            }))
        .then_some(intent)
    }
    pub fn successor(&self, expected: &ExpectedProduct, before: &Program) -> bool {
        before.native_stamp.is_some()
            && expected.matches(&before.identity)
            && self
                .members
                .iter()
                .any(|(_, id)| id == &before.identity.component)
    }
    pub fn registered(&self, expected: &ExpectedProduct, after: &Program) -> bool {
        expected.matches(&after.identity)
            && after.version.as_ref().is_some_and(|s| !s.is_empty())
            && self.members.iter().any(|(name, id)| {
                after.native_stamp.as_ref() == Some(name) && id == &after.identity.component
            })
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::installer::{
        external_identity::{ProductIdentity, ProgramEvidence},
        platform::windows::{app_package, appx_native},
    };
    use std::path::{Path, PathBuf};
    pub(in crate::installer) fn archive(path: &Path) -> Option<ExpectedProduct> {
        let data = appx_native::inspect(path)?;
        let intent = Intent {
            members: data
                .members
                .into_iter()
                .map(|m| (m.full, m.aumid))
                .collect(),
        };
        let expected = ExpectedProduct {
            product: format!("appx:{}", data.family),
            publisher: data.publisher,
            msi_related: vec![],
            msi_code: None,
            native_stamp: Some(format!("appx.v1:{}", serde_json::to_string(&intent).ok()?)),
        };
        Intent::read(&expected)?;
        Some(expected)
    }
    pub(in crate::installer) fn candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
        Intent::read(expected)?;
        let family = expected.product.strip_prefix("appx:")?;
        Some(
            appx_native::current(family)?
                .into_iter()
                .map(|r| r.entry)
                .collect(),
        )
    }
    pub(in crate::installer) fn program(path: &Path) -> Option<ProgramEvidence> {
        let family = app_package::registered_family(path)?;
        let mut rows = appx_native::current(&family)?
            .into_iter()
            .filter(|r| r.entry == path);
        let row = rows.next()?;
        if rows.next().is_some() {
            return None;
        }
        Some(ProgramEvidence {
            msi_registration: None,
            rpm_instance: None,
            native_stamp: Some(row.full),
            identity: ProductIdentity {
                product: format!("appx:{}", row.family),
                publisher: row.publisher,
                component: row.aumid,
            },
            version: Some(row.version),
        })
    }
}
#[cfg(windows)]
pub(super) use native::{archive, candidates, program};

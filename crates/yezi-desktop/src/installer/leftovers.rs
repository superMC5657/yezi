use super::InstallerHost;
use serde::Serialize;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::{attest, capture, scan};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Cancelled,
    Confirm {
        app_id: String,
        name: String,
        version: String,
        source: String,
        target: String,
        package: Option<String>,
        token: String,
        purge: bool,
    },
    Done {
        token: String,
        items: Vec<String>,
        read_only: Vec<String>,
        warning: Option<String>,
    },
}
impl Outcome {
    pub(super) fn done() -> Self {
        Self::Done {
            token: String::new(),
            items: vec![],
            read_only: vec![],
            warning: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Sessions {
    pub(super) reviews: super::review::Reviews,
    #[cfg(windows)]
    pending: std::sync::Mutex<std::collections::HashMap<String, windows::Plan>>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Report {
    pub cleaned: Vec<String>,
    pub failed: Vec<String>,
    pub backups: Vec<String>,
}

pub fn revoke(state: &dyn InstallerHost, token: &str) -> bool {
    let sessions = &state.install_locks().leftovers;
    #[cfg(windows)]
    if sessions
        .pending
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(token)
        .is_some()
    {
        return true;
    }
    sessions.reviews.revoke(token)
}

pub async fn clean(
    state: &dyn InstallerHost,
    token: String,
    selected: Vec<usize>,
) -> crate::AppResult<Report> {
    #[cfg(windows)]
    return windows::clean(state, token, selected).await;
    #[cfg(not(windows))]
    {
        let _ = (&state.install_locks().leftovers, token, selected);
        Err("仅 Windows 支持残留清理".into())
    }
}

#[derive(Debug, Clone, serde::Deserialize, Serialize)]
pub struct History {
    pub id: String,
    pub app_id: String,
    pub name: String,
    pub created: i64,
    pub target: String,
    pub backup: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(default)]
    pub installation_id: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

pub fn history(state: &dyn InstallerHost) -> crate::AppResult<Vec<History>> {
    history_page(state, 0, 100)
}

pub fn history_page(
    state: &dyn InstallerHost,
    offset: u32,
    count: u32,
) -> crate::AppResult<Vec<History>> {
    Ok(state
        .db()?
        .installation_history_page(offset, count)?
        .into_iter()
        .map(|(id, json)| {
            if let Ok(mut row) = serde_json::from_str::<History>(&json) {
                if row.id == id {
                    row.digest = None;
                    return row;
                }
            }
            History {
                id,
                app_id: String::new(),
                name: String::new(),
                created: 0,
                target: String::new(),
                backup: None,
                status: "corrupt".into(),
                digest: None,
                installation_id: None,
                version: None,
                size_bytes: None,
            }
        })
        .collect())
}

pub async fn rescan(state: &dyn InstallerHost, id: String) -> crate::AppResult<Outcome> {
    #[cfg(windows)]
    return windows::rescan(state, id).await;
    #[cfg(not(windows))]
    {
        let _ = (state, id);
        Err("仅 Windows 支持残留扫描".into())
    }
}
pub async fn restore(state: &dyn InstallerHost, id: String) -> crate::AppResult<()> {
    #[cfg(windows)]
    return windows::restore(state, id).await;
    #[cfg(not(windows))]
    {
        let _ = (state, id);
        Err("仅 Windows 支持注册表恢复".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::TestInstallerHost;

    #[test]
    fn damaged_history_does_not_hide_other_backups() {
        let host = TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        let db = host.db().unwrap();
        db.save_uninstall_history("good", "backup", r#"{"id":"good","app_id":"demo/tool","name":"Tool","created":1,"target":"key","backup":"001.reg","status":"available","digest":"private"}"#).unwrap();
        db.save_uninstall_history("bad", "backup", "{").unwrap();
        drop(db);
        let rows = history(&host).unwrap();
        assert!(rows
            .iter()
            .any(|r| r.id == "good" && r.backup.is_some() && r.digest.is_none()));
        assert!(rows
            .iter()
            .any(|r| r.id == "bad" && r.status == "corrupt" && r.backup.is_none()));
    }
}

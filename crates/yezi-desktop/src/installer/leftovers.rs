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
    ConfirmDeb {
        package: String,
        token: String,
    },
    Done {
        token: String,
        items: Vec<String>,
        read_only: Vec<String>,
        warning: Option<String>,
    },
}
impl Outcome {
    pub(super) fn from_hit(hit: bool) -> Self {
        if hit {
            Self::Done {
                token: String::new(),
                items: vec![],
                read_only: vec![],
                warning: None,
            }
        } else {
            Self::Cancelled
        }
    }
}

#[derive(Default)]
pub(super) struct Sessions {
    #[cfg(any(target_os = "linux", test))]
    pub(super) deb: super::deb::Tickets,
    #[cfg(windows)]
    pending: std::sync::Mutex<std::collections::HashMap<String, windows::Plan>>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Report {
    pub cleaned: Vec<String>,
    pub failed: Vec<String>,
    pub backups: Vec<String>,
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
}

pub fn history(state: &dyn InstallerHost) -> crate::AppResult<Vec<History>> {
    state
        .db()?
        .uninstall_history()?
        .iter()
        .map(|s| {
            serde_json::from_str::<History>(s)
                .map(|mut r| {
                    r.digest = None;
                    r
                })
                .map_err(|e| e.to_string().into())
        })
        .collect()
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

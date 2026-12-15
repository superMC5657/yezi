use super::InstallerHost;
use serde::Serialize;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::scan;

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
        warning: Option<String>,
    },
}
impl Outcome {
    pub(super) fn from_hit(hit: bool) -> Self {
        if hit {
            Self::Done {
                token: String::new(),
                items: vec![],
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

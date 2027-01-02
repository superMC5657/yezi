//! The shell owns platform facts. A catalog filter is never an authorization input.
use super::{installs::InstallSupport, Reply};
use serde::{Deserialize, Serialize};
use std::{future::Future, path::PathBuf};

pub(super) struct Directories {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
}

impl Directories {
    pub(super) fn android(root: PathBuf, cache: PathBuf) -> Self {
        let data = root.join("files/yezi");
        Self {
            logs: data.join("logs"),
            data,
            cache: cache.join("yezi"),
        }
    }
}

#[cfg(test)]
impl From<(PathBuf, PathBuf)> for Directories {
    fn from((root, cache): (PathBuf, PathBuf)) -> Self {
        Self::android(root, cache)
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Platform {
    #[default]
    Android,
    #[cfg(test)]
    Ios,
}

/// Authorization method only. Neither Global nor Source indicates a grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Installation {
    Unsupported,
    Global,
    Source,
    Failed,
}

#[derive(Serialize)]
pub(super) struct Capabilities {
    pub platform: Platform,
    device: bool,
    apk_download: bool,
    query: bool,
    install: Installation,
    uninstall: bool,
    system_theme: bool,
    system_proxy: bool,
    documents: bool,
    pub(super) copy_verification: bool,
    pub(super) open_verification: bool,
    /// Saving release files through the system document picker.
    export_files: bool,
    /// Opening web pages in the system browser.
    open_links: bool,
    /// Copying text and pictures through the system clipboard.
    clipboard: bool,
}

impl Platform {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Android => "android",
            #[cfg(test)]
            Self::Ios => "ios",
        }
    }

    pub(super) fn has_apk(self) -> bool {
        self == Self::Android
    }

    pub(super) fn has_system_proxy(self) -> bool {
        self == Self::Android
    }

    pub(super) fn has_documents(self) -> bool {
        self == Self::Android
    }

    pub(super) fn has_links(self) -> bool {
        self == Self::Android
    }

    pub(super) fn has_clipboard(self) -> bool {
        self == Self::Android
    }

    pub(super) fn has_exports(self) -> bool {
        self == Self::Android
    }

    pub(super) fn require_exports(self) -> Reply<()> {
        self.has_exports().then_some(()).ok_or("unsupported")
    }

    pub(super) fn require_apk(self) -> Reply<()> {
        self.has_apk().then_some(()).ok_or("unsupported")
    }

    pub(super) fn without_installs(self) -> Capabilities {
        let android = self == Self::Android;
        Capabilities {
            platform: self,
            device: android,
            apk_download: self.has_apk(),
            query: false,
            install: Installation::Unsupported,
            uninstall: false,
            system_theme: android,
            system_proxy: self.has_system_proxy(),
            documents: self.has_documents(),
            copy_verification: android,
            open_verification: android,
            export_files: self.has_exports(),
            open_links: self.has_links(),
            clipboard: self.has_clipboard(),
        }
    }

    pub(super) async fn capabilities(
        self,
        support: impl Future<Output = Reply<InstallSupport>>,
    ) -> Capabilities {
        let mut result = self.without_installs();
        if self == Self::Android {
            match support.await {
                Ok(facts) => {
                    result.query = facts.query;
                    result.install = facts.install;
                    result.uninstall = facts.uninstall;
                }
                Err(_) => result.install = Installation::Failed,
            }
        }
        result
    }
}

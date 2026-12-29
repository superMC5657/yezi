use super::*;
pub const API: u32 = 1;
pub const IPC: u32 = 1;
pub type Result<T> = std::result::Result<T, Error>;
pub type Settings = Map<String, String>;

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Io,
    InvalidPackage,
    UnsupportedApi,
    UnsupportedCapability,
    Identity,
    InvalidSetting,
    Expired,
    Denied,
    MissingEvidence,
    Stale,
    Disabled,
    Cancelled,
    Busy,
    Limit,
    Unsupported,
    Download,
    Integrity,
    Host,
    Timeout,
    Protocol,
    Load,
    Execution,
    Paused,
    Storage,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}
impl From<zip::result::ZipError> for Error {
    fn from(_: zip::result::ZipError) -> Self {
        Self::InvalidPackage
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Policy {
    pub zip_bytes: usize,
    pub unpacked_bytes: usize,
    pub entries: usize,
    pub manifest_bytes: usize,
    pub preview_seconds: u64,
    pub permit_seconds: u64,
    pub storage_bytes: usize,
    pub value_bytes: usize,
    pub frame_bytes: usize,
    pub input_bytes: usize,
    pub output_bytes: usize,
    pub queue: usize,
    pub handshake_ms: u64,
    pub timeout_ms: u64,
    pub cancel_ms: u64,
    pub reap_ms: u64,
    pub idle_ms: u64,
    pub download_seconds: u64,
    pub diagnostics: usize,
    pub retention_seconds: u64,
    #[serde(flatten)]
    pub(crate) targets: Map<String, Build>,
}
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Build {
    pub version: String,
    pub url: String,
    pub bytes: usize,
    pub sha256: String,
    pub entry: String,
    pub size: usize,
    pub binary: String,
}
impl Default for Policy {
    fn default() -> Self {
        yezi_net::config::ProjectConfig::default()
            .plugins
            .try_into()
            .expect("embedded plugin policy")
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_en: Option<String>,
    pub version: String,
    pub api: u32,
    pub entry: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub forwarding: bool,
    #[serde(default)]
    pub paid: bool,
    pub permissions: Permissions,
    pub commands: Vec<Command>,
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub requires: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub content: Vec<Kind>,
    pub network: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Readme,
    Changelog,
}
impl Kind {
    pub fn location(self) -> &'static str {
        match self {
            Self::Readme => "app.readme.actions",
            Self::Changelog => "app.changelog.actions",
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Command {
    pub id: String,
    pub location: String,
    pub title: String,
    #[serde(default)]
    pub title_en: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Text,
    Enum,
    Dynamic,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_en: Option<String>,
    pub kind: SettingKind,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub default: String,
}

pub(crate) fn key(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !matches!(s, "constructor" | "prototype")
}
fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn unique<'a>(values: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = std::collections::HashSet::new();
    values.into_iter().all(|v| seen.insert(v))
}
impl Setting {
    pub fn valid(&self, v: &str) -> bool {
        v.len() <= 1024
            && !v.chars().any(char::is_control)
            && (self.kind != SettingKind::Enum || self.options.iter().any(|o| o == v))
    }
}
impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        // Reject repeated object members even for optional extensions.
        let mut stack = vec![];
        let mut string = None;
        let mut escaped = false;
        for (i, b) in bytes.iter().enumerate() {
            if let Some(start) = string {
                if escaped {
                    escaped = false;
                    continue;
                }
                if *b == b'\\' {
                    escaped = true;
                    continue;
                }
                if *b == b'"' {
                    if bytes[i + 1..].iter().find(|c| !c.is_ascii_whitespace()) == Some(&b':') {
                        let name: String = serde_json::from_slice(&bytes[start..=i])
                            .map_err(|_| Error::InvalidPackage)?;
                        if !stack
                            .last_mut()
                            .is_some_and(|s: &mut std::collections::HashSet<String>| s.insert(name))
                        {
                            return Err(Error::InvalidPackage);
                        }
                    }
                    string = None;
                }
            } else {
                match b {
                    b'{' => stack.push(std::collections::HashSet::new()),
                    b'}' => {
                        stack.pop();
                    }
                    b'"' => string = Some(i),
                    _ => (),
                }
            }
        }
        let m: Self = serde_json::from_slice(bytes).map_err(|_| Error::InvalidPackage)?;
        if m.api != API {
            return Err(Error::UnsupportedApi);
        }
        if !m.requires.is_empty() {
            return Err(Error::UnsupportedCapability);
        }
        let invalid = Err(Error::InvalidPackage);
        if !m.id.contains('.')
            || m.id.len() > 128
            || !m.id.split('.').all(key)
            || !label(&m.name)
            || m.name_en.as_deref().is_some_and(|s| !label(s))
            || m.entry != "index.js"
            || semver::Version::parse(&m.version).is_err()
            || m.commands.is_empty()
            || !unique(m.commands.iter().map(|c| c.id.as_str()))
            || !unique(m.settings.iter().map(|c| c.id.as_str()))
            || !unique(m.permissions.network.iter().map(String::as_str))
            || !unique(m.permissions.content.iter().map(|c| c.location()))
            || m.permissions.network.iter().any(|v| {
                !v.starts_with("https://")
                    || v.len() < 9
                    || v.contains(['@', '?', '#'])
                    || v.chars().any(char::is_whitespace)
            })
            || (!m.permissions.network.is_empty() && !label(&m.purpose))
            || m.commands.iter().any(|c| {
                !key(&c.id)
                    || !label(&c.title)
                    || c.title_en.as_deref().is_some_and(|s| !label(s))
                    || !m
                        .permissions
                        .content
                        .iter()
                        .any(|k| k.location() == c.location)
            })
        {
            return invalid;
        }
        for s in &m.settings {
            if !key(&s.id)
                || !label(&s.title)
                || s.title_en.as_deref().is_some_and(|s| !label(s))
                || !s.valid(&s.default)
                || match s.kind {
                    SettingKind::Text | SettingKind::Dynamic => !s.options.is_empty(),
                    SettingKind::Enum => {
                        s.options.is_empty()
                            || !s.options.iter().all(|o| label(o))
                            || !unique(s.options.iter().map(String::as_str))
                    }
                }
            {
                return Err(Error::InvalidSetting);
            }
        }
        Ok(m)
    }
    pub(crate) fn migrate(&self, old: &Settings) -> Settings {
        self.settings
            .iter()
            .map(|s| {
                (
                    s.id.clone(),
                    old.get(&s.id)
                        .filter(|v| s.valid(v))
                        .unwrap_or(&s.default)
                        .clone(),
                )
            })
            .collect()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Local,
    Bundled,
    Development,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Package {
    pub manifest: Manifest,
    pub digest: String,
    pub source: Source,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Installed {
    pub package: Package,
    pub previous: Option<Package>,
    pub enabled: bool,
    pub settings: Settings,
    pub generation: String,
    #[serde(default)]
    pub grants: Vec<Grant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<ErrorText>,
    #[serde(default)]
    pub purge_pending: bool,
}
impl Installed {
    pub fn can_read_options(&self, runtime: RuntimeState) -> bool {
        self.enabled && self.paused.is_none() && runtime != RuntimeState::Unsupported
    }
}
pub type ErrorText = String;
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Grant {
    pub account: String,
    pub command: String,
    pub kind: Kind,
    pub scope: String,
    pub duration: Access,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Once,
    Session,
    Always,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all(deserialize = "camelCase"))]
pub struct Reference {
    pub app_id: String,
    pub kind: Kind,
    pub language: String,
    pub digest: String,
    pub release_id: Option<String>,
    pub tag: Option<String>,
}
pub struct Evidence {
    pub text: String,
    pub account: String,
    pub session: String,
    pub repo: String,
}
pub trait Provider: Send + Sync {
    fn resolve(&self, reference: &Reference) -> Result<Evidence>;
}
pub trait Events: Send + Sync {
    fn changed(&self, revision: u64);
}
#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub token: String,
    pub id: String,
    pub package: Package,
    pub current: Option<Installed>,
    pub settings: Settings,
}
#[derive(Clone, Debug, Serialize)]
pub struct Prompt {
    pub permit: String,
    pub granted: bool,
    pub repo: String,
    pub account: String,
    pub plugin: Installed,
    pub command: String,
}
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeState {
    #[default]
    Unsupported,
    Missing,
    Preparing,
    Ready,
    Failed,
}
impl RuntimeState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Missing => "missing",
            Self::Preparing => "preparing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct RuntimeInfo {
    pub state: RuntimeState,
    pub target: String,
    pub version: String,
    pub bytes: usize,
    pub downloaded: usize,
    pub disk: usize,
    pub error: Option<Error>,
    pub pid: Option<u32>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub id: String,
    pub version: String,
    pub phase: String,
    pub elapsed_ms: u64,
    pub at: i64,
    pub error: Option<Error>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub storage_error: bool,
    pub bundled: Vec<String>,
    pub revision: u64,
    pub plugins: Map<String, Installed>,
    pub runtime: RuntimeInfo,
    pub diagnostics: Vec<Diagnostic>,
    pub development: bool,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Snapshot,
    Preview {
        path: PathBuf,
    },
    Bundled {
        name: String,
    },
    #[cfg(debug_assertions)]
    Develop {
        path: PathBuf,
    },
    Install {
        token: String,
        enable: bool,
    },
    Enable {
        id: String,
        enabled: bool,
    },
    Rollback {
        id: String,
    },
    Remove {
        id: String,
        purge: bool,
    },
    Configure {
        id: String,
        settings: Settings,
    },
    Revoke {
        id: String,
    },
    Options {
        id: String,
        key: String,
        request: String,
        locale: String,
    },
    Authorize {
        id: String,
        command: String,
        reference: Reference,
        request: String,
        locale: String,
    },
    Run {
        permit: String,
        access: Access,
    },
    Cancel {
        request: String,
    },
    Repair {
        request: String,
    },
    Clean,
}
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Snapshot(Box<Snapshot>),
    Preview(Box<Preview>),
    Prompt(Box<Prompt>),
    Output(Value),
    Done,
}

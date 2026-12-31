use super::*;
mod manifest;
pub use manifest::*;
pub const API: u32 = 2;
pub const IPC: u32 = 2;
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
    InvalidInput,
    ConfigurationRequired,
    ServiceUnavailable,
    ProviderRequired,
    InvalidEndpoint,
    ModelsUnavailable,
    InvalidKey,
    ReplaceKey,
    InvalidOutput,
    RateLimited,
    GatewayAuth,
    GatewayTimeout,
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
    Bundle,
    Signature,
    History,
    Revoked,
    Unreviewed,
    Incompatible,
    Delisted,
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
    pub(crate) market: market::Config,
    pub(crate) bundled_index_sha256: String,
    pub zip_bytes: usize,
    pub unpacked_bytes: usize,
    pub entries: usize,
    pub manifest_bytes: usize,
    pub preview_seconds: u64,
    pub permit_seconds: u64,
    pub catalog_page_size: usize,
    pub storage_bytes: usize,
    pub value_bytes: usize,
    pub frame_bytes: usize,
    pub input_bytes: usize,
    pub output_bytes: usize,
    pub table_columns: usize,
    pub table_title_bytes: usize,
    pub table_cell_bytes: usize,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose_en: Option<String>,
    #[serde(default)]
    pub forwarding: bool,
    #[serde(default)]
    pub paid: bool,
    pub permissions: Permissions,
    pub commands: Vec<Command>,
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub content: Vec<Kind>,
    pub network: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<Loopback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_path: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Input>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultType>,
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
    Boolean,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OptionLabel {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_en: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_en: Option<String>,
    pub kind: SettingKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub option_labels: Map<String, OptionLabel>,
    #[serde(default)]
    pub default: String,
}

pub(crate) fn host_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 128 && id.contains('.') && id.split('.').all(key)
}

pub(crate) fn key(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !matches!(s, "constructor" | "prototype")
}
pub(crate) fn label(s: &str) -> bool {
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
            && (self.kind != SettingKind::Boolean || matches!(v, "true" | "false"))
            && (self.kind != SettingKind::Enum || self.options.iter().any(|o| o == v))
    }
}
pub(crate) fn reject_duplicate_keys(bytes: &[u8]) -> Result<()> {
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
    Ok(())
}
impl Manifest {
    fn validate_common(&self) -> Result<()> {
        let m = self;
        let invalid = Err(Error::InvalidPackage);
        if !valid_id(&m.id)
            || !label(&m.name)
            || m.name_en.as_deref().is_some_and(|s| !label(s))
            || m.entry != "index.js"
            || semver::Version::parse(&m.version).is_err()
            || (m.commands.is_empty() != m.provides_chat())
            || !unique(m.commands.iter().map(|c| c.id.as_str()))
            || !unique(m.settings.iter().map(|c| c.id.as_str()))
            || !unique(m.permissions.network.iter().map(String::as_str))
            || !unique(m.permissions.content.iter().map(|c| c.location()))
            || m.permissions.network.iter().any(|v| {
                !v.starts_with("https://")
                    || url::Url::parse(v).is_err()
                    || v.contains(['@', '?', '#'])
                    || v.chars().any(char::is_whitespace)
            })
            || (!m.permissions.network.is_empty() && !label(&m.purpose))
            || m.commands.iter().any(|c| {
                !key(&c.id)
                    || !label(&c.title)
                    || c.title_en.as_deref().is_some_and(|s| !label(s))
                    || (m.api == 1
                        && !m
                            .permissions
                            .content
                            .iter()
                            .any(|k| k.location() == c.location))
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
                    SettingKind::Text | SettingKind::Dynamic | SettingKind::Boolean => {
                        !s.options.is_empty()
                    }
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
        Ok(())
    }
    pub fn requires_preflight(&self) -> bool {
        self.settings
            .iter()
            .any(|s| s.required && s.kind == SettingKind::Dynamic)
    }
    pub(crate) fn migrate(&self, old: &Settings) -> Settings {
        let mut values: Settings = self
            .settings
            .iter()
            .filter_map(|s| {
                let value = old.get(&s.id).filter(|v| s.valid(v)).unwrap_or(&s.default);
                if self.api == 2 && s.kind == SettingKind::Dynamic && value.trim().is_empty() {
                    return None;
                }
                Some((s.id.clone(), value.clone()))
            })
            .collect();
        if self.provides_chat() {
            if let Some(value) = old
                .get("ai.default")
                .filter(|v| matches!(v.as_str(), "true" | "false"))
            {
                values.insert("ai.default".into(), value.clone());
            }
        }
        if self.uses_chat() {
            if let Some(id) = old
                .get("ai.provider")
                .filter(|id| id.is_empty() || valid_id(id.strip_prefix("dev:").unwrap_or(id)))
            {
                values.insert("ai.provider".into(), id.clone());
            }
        }
        values
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Local,
    Bundled,
    Market,
    Development,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Package {
    pub manifest: Manifest,
    pub digest: String,
    pub source: Source,
}
// Keep the exact v1 grant encoding independent of display-only capabilities.
#[derive(Serialize)]
pub(crate) struct PackageIdentity<'a> {
    manifest: &'a Manifest,
    digest: &'a str,
    source: &'a Source,
}
impl Package {
    pub(crate) fn identity(&self) -> PackageIdentity<'_> {
        PackageIdentity {
            manifest: &self.manifest,
            digest: &self.digest,
            source: &self.source,
        }
    }
}
impl Serialize for Package {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct DisplayPackage<'a> {
            #[serde(flatten)]
            identity: PackageIdentity<'a>,
            capabilities: std::collections::BTreeSet<&'static str>,
        }
        DisplayPackage {
            identity: self.identity(),
            capabilities: self.manifest.capabilities(),
        }
        .serialize(serializer)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Installed {
    /// Host-managed routing control, populated only for the settings editor.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub provider_choice: Option<Setting>,
    /// Icon colour, filled in snapshots only. See [`OfferIcon::tone`].
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub tone: Option<u8>,
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub provider_missing: bool,
    #[serde(default, skip_serializing)]
    pub(crate) protected_key: Option<String>,
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub has_api_key: bool,
    pub package: Package,
    pub previous: Option<Package>,
    pub enabled: bool,
    pub settings: Settings,
    pub generation: String,
    #[serde(default)]
    pub grants: Vec<Grant>,
    #[serde(default)]
    pub needs_configuration: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<ErrorText>,
    #[serde(default)]
    pub purge_pending: bool,
}
impl Installed {
    pub(crate) fn new(
        package: Package,
        previous: Option<Package>,
        settings: Settings,
        enabled: bool,
    ) -> Self {
        Self {
            provider_choice: None,
            provider_missing: false,
            tone: None,
            protected_key: None,
            has_api_key: false,
            generation: nonce(),
            package,
            previous,
            purge_pending: false,
            enabled,
            settings,
            grants: vec![],
            needs_configuration: vec![],
            paused: None,
        }
    }
    /// Replaces only the listed values. An empty dynamic value clears that setting.
    pub(crate) fn apply_settings(&mut self, mut changes: Settings) -> Result<()> {
        let manifest = &self.package.manifest;
        let mut settings = self.settings.clone();
        if manifest.permissions.endpoint.is_some() {
            if let Some(model) = changes.get_mut("model") {
                *model = model.trim().to_owned();
            }
        }
        for field in &manifest.settings {
            if manifest.api == 2
                && field.kind == SettingKind::Dynamic
                && changes.get(&field.id).is_some_and(|v| v.trim().is_empty())
            {
                changes.remove(&field.id);
                settings.remove(&field.id);
                self.needs_configuration.retain(|key| key != &field.id);
            }
        }
        settings.extend(changes.clone());
        let effective = manifest.migrate(&settings);
        if changes.iter().any(|(k, v)| effective.get(k) != Some(v)) {
            return Err(Error::InvalidSetting);
        }
        self.settings = effective;
        // A value the provider rejected stays rejected until that value changes.
        let rejected = std::mem::take(&mut self.needs_configuration);
        self.check_settings();
        for key in rejected {
            if !changes.contains_key(&key) && !self.needs_configuration.contains(&key) {
                self.needs_configuration.push(key);
            }
        }
        Ok(())
    }
    pub(crate) fn check_settings(&mut self) {
        self.needs_configuration = self
            .package
            .manifest
            .settings
            .iter()
            .filter(|s| {
                s.required
                    && self
                        .settings
                        .get(&s.id)
                        .is_none_or(|v| v.trim().is_empty() || !s.valid(v))
            })
            .map(|s| s.id.clone())
            .collect();
    }
    pub(crate) fn context(&self, locale: &str) -> Value {
        let mut settings = json!(self.settings);
        if let Some(values) = settings.as_object_mut() {
            values.remove("ai.provider");
            values.remove("ai.default");
        }
        if self.package.manifest.api == 2 {
            // Keep the old choice in the editor, but expose only effective settings to callbacks.
            for key in &self.needs_configuration {
                if let Some(values) = settings.as_object_mut() {
                    values.remove(key);
                }
            }
        }
        for field in &self.package.manifest.settings {
            if field.kind == SettingKind::Boolean {
                settings[&field.id] =
                    json!(self.settings.get(&field.id).is_some_and(|v| v == "true"));
            }
        }
        json!({"settings":settings,"locale":locale})
    }
    pub fn can_read_options(&self, runtime: RuntimeState) -> bool {
        self.enabled && self.paused.is_none() && runtime != RuntimeState::Unsupported
    }
}
pub type ErrorText = String;
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Grant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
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
/// Only a trusted provider can supply these fields. No application DTO crosses into a Worker.
#[derive(Debug, Serialize)]
pub struct PublicApp {
    pub description: String,
    pub description_en: Option<String>,
    #[serde(skip)]
    pub release_id: Option<String>,
    #[serde(skip)]
    pub published_at: Option<i64>,
    pub id: String,
    pub name: String,
    pub release_repo: String,
    pub license: Option<String>,
    pub latest_version: Option<String>,
    pub platforms: Option<Vec<String>>,
}
pub struct SelectionEvidence {
    pub account: String,
    pub session: String,
    pub apps: Vec<PublicApp>,
}
#[derive(Clone, Debug, Serialize)]
pub struct SelectionRow {
    pub reference: String,
    pub name: String,
    pub values: Map<String, Value>,
}
/// Host-only picker rows. Neither the catalog IDs nor searches enter a plugin context.
#[derive(Clone, Debug, Serialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
}
#[derive(Debug, Serialize)]
pub struct CatalogPage {
    pub current: CatalogEntry,
    pub items: Vec<CatalogEntry>,
    pub has_more: bool,
}
pub trait Provider: Send + Sync {
    fn search(&self, _: &str, _: &str, _: usize, _: usize) -> Result<CatalogPage> {
        Err(Error::UnsupportedCapability)
    }
    fn project(&self, _: &[String]) -> Result<SelectionEvidence> {
        Err(Error::UnsupportedCapability)
    }
    fn resolve(&self, reference: &Reference) -> Result<Evidence>;
}
pub trait Events: Send + Sync {
    fn changed(&self, revision: u64);
}
#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub changes: Vec<Change>,
    pub token: String,
    pub id: String,
    pub package: Package,
    pub current: Option<Installed>,
    pub settings: Settings,
}
/// Where the text of one run goes, in the few words a confirmation has room for. The packages
/// in [`Prompt`] hold the full disclosure.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Delivery {
    /// Hosts from the manifests and the configured API address. Empty when none is declared.
    pub hosts: Vec<String>,
    pub model: Option<String>,
    pub forwarding: bool,
    pub paid: bool,
}
impl Delivery {
    fn host(address: &str) -> String {
        url::Url::parse(address)
            .ok()
            .and_then(|url| {
                let host = url.host_str()?;
                Some(match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_owned(),
                })
            })
            .unwrap_or_else(|| address.to_owned())
    }

    pub(crate) fn new(plugin: &Installed, provider: Option<&Installed>) -> Self {
        let mut delivery = Self::default();
        for item in [Some(plugin), provider].into_iter().flatten() {
            let m = &item.package.manifest;
            let value = |key: &str| item.settings.get(key).filter(|v| !v.is_empty());
            let mut hosts: Vec<_> = m
                .permissions
                .network
                .iter()
                .map(|v| Self::host(v))
                .collect();
            hosts.extend(m.permissions.services.iter().map(|s| s.host.clone()));
            if m.permissions.endpoint.is_some() {
                hosts.extend(value("endpoint").map(|v| Self::host(v)));
            }
            for host in hosts {
                if !delivery.hosts.contains(&host) {
                    delivery.hosts.push(host);
                }
            }
            if m.provides_chat() {
                delivery.model = value("model").cloned();
            }
            delivery.forwarding |= m.forwarding;
            delivery.paid |= m.paid;
        }
        delivery
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Prompt {
    pub delivery: Delivery,
    pub chat_provider: Option<Installed>,
    pub selection: Vec<SelectionRow>,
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
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OfferIcon {
    Languages,
    List,
    Package,
    Plug,
    Bird,
}
impl OfferIcon {
    /// Index into the eight hues both shells share.
    pub(crate) fn tone(self) -> u8 {
        match self {
            Self::Languages => 0,
            Self::List => 1,
            Self::Plug => 2,
            Self::Bird => 3,
            Self::Package => 4,
        }
    }
}
/// FNV-1a keeps the colour of an ID identical across platforms and releases.
pub(crate) fn hashed_tone(id: &str) -> u8 {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    ((hash >> 16) % 8) as u8
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OfferAction {
    Install,
    Update,
    Installed,
    Conflict,
}

#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    pub package: Package,
    pub action: OfferAction,
    pub summary: String,
    pub summary_en: Option<String>,
    pub icon: OfferIcon,
    pub tone: u8,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MarketState {
    #[default]
    Unconfigured,
    Idle,
    Verified,
    Cached,
    Offline,
    Expired,
    History,
}

/// Metadata for an admitted offer only. A signed flag alone never earns an official badge.
#[derive(Clone, Debug, Serialize)]
pub struct Publication {
    pub official: bool,
    pub notes: String,
    pub app: String,
    pub target: String,
    pub bytes: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct MarketNotice {
    pub app: Option<String>,
    pub target: Option<String>,
    pub name: String,
    pub name_en: Option<String>,
    pub publisher: String,
    pub version: String,
    pub api: u32,
    pub requires: Vec<String>,
    pub reason: Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct MarketRestriction {
    pub reason: Error,
    pub blocked: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct DownloadProgress {
    pub request: String,
    pub received: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MarketInfo {
    /// Request IDs only. Confirmation tokens stay with the requesting view.
    pub reviews: Vec<String>,
    pub downloads: Map<String, DownloadProgress>,
    pub state: MarketState,
    pub refreshing: bool,
    pub error: Option<Error>,
    pub verified_at: Option<u64>,
    pub expires_at: Option<u64>,
    pub sequence: Option<u64>,
    pub publications: Map<String, Publication>,
    pub notices: Map<String, MarketNotice>,
    pub installed: Map<String, MarketRestriction>,
    pub rollback: Map<String, Error>,
}

/// Plugin IDs per tab. `builtin` never overlaps the other two. An installed
/// third-party plugin can appear in both `discover` and `installed`.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Shelves {
    pub builtin: Vec<String>,
    pub discover: Vec<String>,
    pub installed: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub shelves: Shelves,
    /// IDs whose offer is an executable [`OfferAction::Update`].
    pub updates: Vec<String>,
    /// IDs whose shown package, installed or offered, is published by YeZi.
    pub official: Vec<String>,
    /// The AI chat provider to set up when a plugin has none it can use.
    pub connect: Option<String>,
    pub market: MarketInfo,
    pub storage_error: bool,
    pub bundle_error: bool,
    pub discovery: Vec<Offer>,
    pub revision: u64,
    pub plugins: Map<String, Installed>,
    pub runtime: RuntimeInfo,
    pub diagnostics: Vec<Diagnostic>,
    pub development: bool,
}
/// Write-only IPC value. Never include the contents in diagnostics or replies.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct ApiKey(pub(crate) String);
impl From<String> for ApiKey {
    fn from(value: String) -> Self {
        Self(value)
    }
}
impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Snapshot,
    Discover {
        query: String,
    },
    RefreshMarket,
    Download {
        id: String,
        digest: String,
        request: String,
    },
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
    ProbeModels {
        id: String,
        generation: String,
        request: String,
        endpoint: String,
        #[serde(rename = "apiKey", default, skip_serializing)]
        api_key: Option<ApiKey>,
    },
    /// Saves the address and its key together with any other listed settings.
    ConfigureEndpoint {
        id: String,
        generation: String,
        settings: Settings,
        #[serde(rename = "apiKey", default, skip_serializing)]
        api_key: Option<ApiKey>,
    },
    /// Saves the listed settings and keeps the others.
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
    CatalogContext {
        current: String,
    },
    Catalog {
        current: String,
        query: String,
        page: u32,
    },
    Inspect {
        request: String,
        receipt: String,
        reference: Option<String>,
    },
    Select {
        id: String,
        command: String,
        current: String,
        items: Vec<String>,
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
/// Display the configured instance only after the matching registry commit is visible.
#[derive(Debug, Serialize)]
pub struct Setup {
    pub id: String,
    pub generation: String,
    pub revision: u64,
}

/// The host attaches a temporary navigation handle only after validating the output.
#[derive(Debug, Serialize)]
pub struct CatalogResult {
    #[serde(flatten)]
    pub output: Value,
    pub receipt: String,
    pub valid_ms: u64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Reply {
    Catalog(CatalogPage),
    Selection(CatalogResult),
    Detail(Box<PublicApp>),
    Setup(Setup),
    Snapshot(Box<Snapshot>),
    Preview(Box<Preview>),
    Prompt(Box<Prompt>),
    Output(Value),
    Done,
}

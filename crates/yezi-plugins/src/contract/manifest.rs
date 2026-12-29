use super::*;
use std::collections::BTreeSet;

/// The host stores the two author formats as a single, typed display and dispatch model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Loopback {
    pub kind: String,
    pub service: String,
    pub host: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ResultType {
    Text,
    Markdown,
    Table,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    License,
    LatestVersion,
    Platforms,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Input {
    #[serde(rename = "content.readme")]
    Readme {},
    #[serde(rename = "content.changelog")]
    Changelog {},
    #[serde(rename = "catalog.selection")]
    Selection {
        min: u8,
        max: u8,
        fields: Vec<Field>,
    },
}

impl Input {
    fn validate(&self, location: &str, result: ResultType) -> Result<Option<Kind>> {
        let kind = match self {
            Self::Readme {} => Kind::Readme,
            Self::Changelog {} => Kind::Changelog,
            Self::Selection { min, max, fields } => {
                if location != "app.detail.actions"
                    || result == ResultType::Markdown
                    || *min < 2
                    || min > max
                    || *max > 4
                    || fields
                        .iter()
                        .collect::<std::collections::HashSet<_>>()
                        .len()
                        != fields.len()
                {
                    return Err(Error::UnsupportedCapability);
                }
                return Ok(None);
            }
        };
        if location != kind.location() || result == ResultType::Table {
            return Err(Error::UnsupportedCapability);
        }
        Ok(Some(kind))
    }
}

fn only(row: &Value, fields: &[&str]) -> Result<()> {
    if row.as_object().is_some_and(|obj| {
        obj.iter()
            .all(|(k, v)| fields.contains(&k.as_str()) && !v.is_null())
    }) {
        Ok(())
    } else {
        Err(Error::InvalidPackage)
    }
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        reject_duplicate_keys(bytes)?;
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| Error::InvalidPackage)?;
        let manifest = match raw["api"].as_u64() {
            Some(1) => Self::parse_v1(raw)?,
            Some(2) => Self::parse_v2(raw)?,
            _ => return Err(Error::UnsupportedApi),
        };
        manifest.validate_common()?;
        Ok(manifest)
    }

    fn parse_v1(mut raw: Value) -> Result<Self> {
        // v1 ignores unknown package metadata, including later display-only fields.
        if let Some(fields) = raw.as_object_mut() {
            fields.remove("purpose_en");
        }
        only(&raw["permissions"], &["content", "network"])?;
        if raw["commands"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|c| c.get("input").is_some() || c.get("result").is_some())
        }) || raw["settings"].as_array().is_some_and(|rows| {
            rows.iter().any(|s| {
                s.get("required").is_some()
                    || s.get("option_labels").is_some()
                    || s["kind"] == "boolean"
            })
        }) {
            return Err(Error::UnsupportedCapability);
        }
        let raw_provides = raw.get("provides").is_some();
        let m: Self = serde_json::from_value(raw).map_err(|_| Error::InvalidPackage)?;
        if !m.requires.is_empty() || raw_provides {
            return Err(Error::UnsupportedCapability);
        }
        Ok(m)
    }

    fn parse_v2(mut raw: Value) -> Result<Self> {
        if raw["permissions"].get("content").is_some() {
            return Err(Error::UnsupportedApi);
        }
        only(
            &raw,
            &[
                "api",
                "id",
                "entry",
                "name",
                "name_en",
                "version",
                "publisher",
                "purpose",
                "purpose_en",
                "paid",
                "forwarding",
                "commands",
                "requires",
                "provides",
                "permissions",
                "settings",
            ],
        )?;
        only(&raw["permissions"], &["network"])?;
        if !raw["forwarding"].is_boolean()
            || !raw["paid"].is_boolean()
            || !raw["purpose"].as_str().is_some_and(label)
            || raw["purpose_en"].as_str().is_some_and(|s| !label(s))
            || raw["publisher"].as_str().is_some_and(|s| !label(s))
        {
            return Err(Error::InvalidPackage);
        }
        let network = raw["permissions"]["network"].take();
        let mut endpoint = None;
        let mut models_path = None;
        let services: Vec<Loopback> = if network[0]["kind"] == "endpoint" {
            only(&network[0], &["kind", "path", "models_path"])?;
            let path = network[0]["path"].as_str().ok_or(Error::InvalidPackage)?;
            if network.as_array().is_none_or(|a| a.len() != 1)
                || path.len() > 128
                || !path.split('/').all(key)
            {
                return Err(Error::UnsupportedCapability);
            }
            if let Some(models) = network[0].get("models_path") {
                let models = models.as_str().ok_or(Error::InvalidPackage)?;
                if models == path || models.len() > 128 || !models.split('/').all(key) {
                    return Err(Error::UnsupportedCapability);
                }
                models_path = Some(models.to_owned());
            }
            endpoint = Some(path.to_owned());
            vec![]
        } else {
            serde_json::from_value(network).map_err(|_| Error::InvalidPackage)?
        };
        if services.len() > 1
            || services
                .iter()
                .any(|s| s.kind != "loopback" || s.host != "127.0.0.1" || !key(&s.service))
        {
            return Err(Error::UnsupportedCapability);
        }
        raw["permissions"] = json!({"network":[], "services":services, "content":[], "endpoint":endpoint, "models_path":models_path});
        for c in raw["commands"].as_array().ok_or(Error::InvalidPackage)? {
            only(
                c,
                &["id", "title", "title_en", "location", "input", "result"],
            )?;
            if c["input"]["kind"].as_str().is_some_and(|kind| {
                !matches!(
                    kind,
                    "content.readme" | "content.changelog" | "catalog.selection"
                )
            }) || c["result"]
                .as_str()
                .is_some_and(|kind| !matches!(kind, "text" | "markdown" | "table"))
            {
                return Err(Error::UnsupportedCapability);
            }
        }
        for s in raw["settings"]
            .as_array_mut()
            .ok_or(Error::InvalidSetting)?
        {
            only(
                s,
                &[
                    "id",
                    "title",
                    "title_en",
                    "kind",
                    "default",
                    "options",
                    "required",
                    "option_labels",
                ],
            )?;
            if let Some(labels) = s.get("option_labels") {
                if s["kind"] != "enum" {
                    return Err(Error::InvalidSetting);
                }
                for (key, row) in labels.as_object().ok_or(Error::InvalidSetting)? {
                    only(row, &["title", "title_en"])?;
                    if !s["options"]
                        .as_array()
                        .is_some_and(|opts| opts.iter().any(|v| v == key))
                        || !row["title"].as_str().is_some_and(label)
                        || row["title_en"].as_str().is_some_and(|s| !label(s))
                    {
                        return Err(Error::InvalidSetting);
                    }
                }
            }
            if s["kind"] == "boolean" {
                let v = match s.get("default") {
                    None => false,
                    Some(v) => v.as_bool().ok_or(Error::InvalidSetting)?,
                };
                s["default"] = Value::String(v.to_string());
            } else if s["kind"] == "dynamic" && s.get("default").is_some() {
                return Err(Error::InvalidSetting);
            }
        }
        let mut m: Self = serde_json::from_value(raw).map_err(|_| Error::InvalidPackage)?;
        if !unique(m.requires.iter().map(String::as_str)) {
            return Err(Error::UnsupportedCapability);
        }
        let mut selection = false;
        for c in &m.commands {
            let input = c.input.as_ref().ok_or(Error::UnsupportedCapability)?;
            let result = c.result.ok_or(Error::UnsupportedCapability)?;
            if let Some(kind) = input.validate(&c.location, result)? {
                if !m.permissions.content.contains(&kind) {
                    m.permissions.content.push(kind);
                }
            } else {
                selection = true;
            }
        }
        if m.permissions.models_path.is_some()
            && !m
                .settings
                .iter()
                .any(|s| s.id == "model" && s.kind == SettingKind::Text)
        {
            return Err(Error::UnsupportedCapability);
        }
        if m.permissions.endpoint.is_some()
            && (!m.provides_chat()
                || !m
                    .settings
                    .iter()
                    .any(|s| s.id == "endpoint" && s.kind == SettingKind::Text && s.required))
        {
            return Err(Error::UnsupportedCapability);
        }
        if (!m.provides.is_empty() && !m.provides_chat())
            || (m.uses_chat()
                && (selection
                    || m.provides_chat()
                    || !m.permissions.services.is_empty()
                    || m.forwarding
                    || m.paid))
        {
            return Err(Error::UnsupportedCapability);
        }
        if selection
            && (!m.permissions.content.is_empty()
                || !m.permissions.services.is_empty()
                || m.forwarding
                || m.paid)
        {
            return Err(Error::UnsupportedCapability);
        }
        if m.capabilities() != m.requires.iter().map(String::as_str).collect() {
            return Err(Error::UnsupportedCapability);
        }
        Ok(m)
    }

    pub fn provides_chat(&self) -> bool {
        self.api == 2 && self.provides == ["ai.chat"]
    }
    pub fn uses_chat(&self) -> bool {
        self.api == 2 && self.requires.iter().any(|r| r == "ai.chat")
    }

    /// Derived from actual usage, including v1 packages with no requires array.
    pub fn capabilities(&self) -> BTreeSet<&'static str> {
        let mut used = BTreeSet::new();
        if self.uses_chat() {
            used.insert("ai.chat");
        }
        for kind in &self.permissions.content {
            used.insert(match kind {
                Kind::Readme => "content.readme",
                Kind::Changelog => "content.changelog",
            });
        }
        for command in &self.commands {
            if matches!(command.input, Some(Input::Selection { .. })) {
                used.insert("catalog.selection");
            }
            match command.result {
                Some(ResultType::Table) => {
                    used.insert("result.table");
                }
                Some(ResultType::Text) => {
                    used.insert("result.text");
                }
                Some(ResultType::Markdown) => {
                    used.insert("result.markdown");
                }
                None => used.extend(["result.text", "result.markdown"]),
            }
        }
        if self.settings.iter().any(|s| s.kind == SettingKind::Dynamic) {
            used.insert("settings.dynamic");
        }
        if self.permissions.models_path.is_some() {
            used.insert("network.models");
        }
        if self.permissions.endpoint.is_some() {
            used.insert("network.endpoint");
        }
        if !self.permissions.services.is_empty() {
            used.insert("network.loopback");
        }
        if !self.permissions.network.is_empty() {
            used.insert("network.https");
        }
        used
    }
}

/// Both clients highlight the same differences, including changes invisible in "requires".
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Source,
    Api,
    Commands,
    Chat,
    Content,
    SelectionRange,
    SelectionFields,
    Network,
    Forwarding,
    Paid,
    Purpose,
    Settings,
}

impl Manifest {
    fn command_routes(&self) -> Map<&str, (&str, Option<ResultType>)> {
        self.commands
            .iter()
            .map(|c| (c.id.as_str(), (c.location.as_str(), c.result)))
            .collect()
    }
    fn selections(&self) -> impl Iterator<Item = (&str, u8, u8, &[Field])> {
        self.commands.iter().filter_map(|c| match &c.input {
            Some(Input::Selection { min, max, fields }) => {
                Some((c.id.as_str(), *min, *max, fields.as_slice()))
            }
            _ => None,
        })
    }
}

impl Package {
    pub(crate) fn changes(&self, current: Option<&Installed>) -> Vec<Change> {
        let Some(old) = current else { return vec![] };
        let a = &old.package.manifest;
        let b = &self.manifest;
        let ranges = |m: &Manifest| {
            m.selections()
                .map(|(id, min, max, _)| (id.to_owned(), (min, max)))
                .collect::<Map<_, _>>()
        };
        let fields = |m: &Manifest| {
            m.selections()
                .map(|(id, _, _, columns)| (id.to_owned(), columns.to_vec()))
                .collect::<Map<_, _>>()
        };
        [
            (Change::Source, self.source != old.package.source),
            (Change::Api, a.api != b.api),
            (Change::Commands, a.command_routes() != b.command_routes()),
            (
                Change::Chat,
                a.provides != b.provides || a.uses_chat() != b.uses_chat(),
            ),
            (
                Change::Content,
                a.permissions.content != b.permissions.content,
            ),
            (Change::SelectionRange, ranges(a) != ranges(b)),
            (Change::SelectionFields, fields(a) != fields(b)),
            (
                Change::Network,
                a.permissions.models_path != b.permissions.models_path
                    || a.permissions.endpoint != b.permissions.endpoint
                    || a.permissions.services != b.permissions.services
                    || a.permissions.network != b.permissions.network,
            ),
            (Change::Forwarding, a.forwarding != b.forwarding),
            (Change::Paid, a.paid != b.paid),
            (
                Change::Purpose,
                a.purpose != b.purpose || a.purpose_en != b.purpose_en,
            ),
            (Change::Settings, a.settings != b.settings),
        ]
        .into_iter()
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
    }
}

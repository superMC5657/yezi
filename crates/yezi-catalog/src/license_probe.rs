//! 广场合并所有托管源证据，目录草稿按目录仓规则补查 GitHub 主许可。
use crate::forge::{
    ForgeRegistry, ForgeRepoInfo, LicenseFiles, LicenseReadError, LicenseScope, UniversalRepoCoord,
};
use std::collections::BTreeSet;
use yezi_model::license::{no_claude_id, osi_name, DEFAULT_LICENSE_ALLOWLIST};

macro_rules! re {
    ($pattern:expr) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).unwrap());
        &*RE
    }};
}

mod draft;
mod evidence;
mod standard;
pub use draft::github_draft;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Read(LicenseReadError),
    Invalid,
    Closed,
    Conflict,
    Missing,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Confidence {
    Verified,
    MissingText,
    Uncertain,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Assessment {
    pub license: String,
    pub confidence: Confidence,
}

pub(crate) type Evidence = Result<Assessment, Failure>;

/// 上游只按明示标识匹配，空格、下划线和尾加号简写只用于本地草稿。
fn upstream_id(raw: &str) -> Option<&'static str> {
    no_claude_id(raw).or_else(|| {
        DEFAULT_LICENSE_ALLOWLIST
            .iter()
            .copied()
            .find(|s| s.eq_ignore_ascii_case(raw.trim()))
    })
}

fn placeholder(id: &str) -> bool {
    ["", "NOASSERTION", "OTHER", "UNKNOWN"]
        .iter()
        .any(|s| id.trim().eq_ignore_ascii_case(s))
}

fn comparable(id: &str) -> &str {
    id.strip_suffix("-ONLY").unwrap_or(id)
}

fn base(id: &str) -> &str {
    let id = comparable(id).trim_end_matches("-OR-LATER");
    match id {
        "MITNC-1.0" => "MIT",
        "NO-CLAUDE" => "",
        id if id.starts_with("BSD-") => "BSD",
        id => id.strip_suffix("-NO-CLAUDE").unwrap_or(id),
    }
}

fn variant(base: &str) -> &'static str {
    if base == "MIT" {
        "MITNC-1.0"
    } else {
        no_claude_id(&format!("{base}-NO-CLAUDE")).unwrap_or("NO-CLAUDE")
    }
}

pub(crate) async fn launchpad(
    coord: &UniversalRepoCoord,
    token: Option<&str>,
    repo: &ForgeRepoInfo,
) -> Evidence {
    let files = ForgeRegistry::fetch_license_files(
        coord,
        token,
        LicenseScope::Root {
            branch: &repo.default_branch,
        },
    )
    .await
    .map_err(Failure::Read)?;
    let metadata = repo.license_metadata.as_ref().ok_or(Failure::Missing)?;
    assess(
        &metadata.ids,
        metadata.name.as_deref().unwrap_or_default(),
        repo.description.as_deref().unwrap_or_default(),
        &files,
    )
}

fn assess(ids: &[String], title: &str, description: &str, source: &LicenseFiles) -> Evidence {
    use Failure::*;
    let title = title.trim();
    let summary_excluded = evidence::restrictions(description)?;
    if evidence::proprietary(title) {
        return Err(Closed);
    }
    let mut known: Vec<_> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|id| !placeholder(id))
        .collect();
    if let Some(primary) = source
        .primary_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !placeholder(id))
    {
        let key = |s: &str| upstream_id(s).map(comparable);
        if no_claude_id(primary).is_none()
            && known
                .iter()
                .any(|id| no_claude_id(id).is_none() && key(id) != key(primary))
        {
            return Err(Conflict);
        }
        if !known.iter().any(|id| {
            id.eq_ignore_ascii_case(primary)
                || (upstream_id(primary).is_some() && key(id) == key(primary))
        }) {
            known.push(primary);
        }
    }
    if known.iter().any(|id| evidence::proprietary(id)) {
        return Err(Closed);
    }
    let custom =
        known.len() == 1 && re!(r"(?i)^LicenseRef-(?:Custom|Other|Unknown)$").is_match(known[0]);
    if custom {
        known.clear();
    } else if ids.len() > 1 && known.len() != ids.len() {
        return Err(Conflict);
    }
    let normalized = known
        .iter()
        .map(|id| upstream_id(id).ok_or(Conflict))
        .collect::<Result<Vec<_>, _>>()?;
    let files = source
        .texts
        .iter()
        .map(|s| s.trim_start_matches('\u{feff}').trim())
        .filter(|s| !s.is_empty())
        .map(evidence::inspect)
        .collect::<Result<Vec<_>, _>>()?;
    let (id, uncertain) = reconcile(&normalized, title, &files)?;
    let special = no_claude_id(id).is_some();
    if custom && !special {
        return Err(Conflict);
    }
    let license = if special || osi_name(id).is_some() {
        id
    } else {
        known
            .iter()
            .copied()
            .find(|s| s.eq_ignore_ascii_case(id))
            .unwrap_or(id)
    };
    let confidence = if files.is_empty() {
        Confidence::MissingText
    } else if special
        || uncertain
        || summary_excluded
        || source.incomplete
        || files.len() != source.texts.len()
        || re!(r"(?i)\b(?:no[- ]claude|mitnc)\b").is_match(&format!("{title} {description}"))
    {
        Confidence::Uncertain
    } else {
        Confidence::Verified
    };
    Ok(Assessment {
        license: license.to_owned(),
        confidence,
    })
}

fn reconcile(
    known: &[&'static str],
    title: &str,
    files: &[evidence::File],
) -> Result<(&'static str, bool), Failure> {
    use Failure::Conflict;
    let declared = files.iter().filter_map(|f| f.id);
    let ordinary: Vec<_> = known
        .iter()
        .copied()
        .filter(|id| no_claude_id(id).is_none())
        .collect();
    let explicit: Vec<_> = declared
        .clone()
        .filter(|id| no_claude_id(id).is_none())
        .collect();
    let upstream: BTreeSet<_> = ordinary.iter().map(|id| comparable(id)).collect();
    let declarations: BTreeSet<_> = explicit.iter().map(|id| comparable(id)).collect();
    if declarations.len() > 1 || (!upstream.is_empty() && !declarations.is_subset(&upstream)) {
        return Err(Conflict);
    }
    let candidates = if explicit.is_empty() {
        &ordinary
    } else {
        &explicit
    };
    let matches = |id: &str| files.iter().all(|f| f.compatible(id));
    let matching = candidates.iter().copied().find(|id| matches(id));
    if !candidates.is_empty() && matching.is_none() {
        return Err(Conflict);
    }
    let specials: Vec<_> = known
        .iter()
        .copied()
        .chain([title])
        .chain(declared)
        .filter_map(no_claude_id)
        .collect();
    if !specials.is_empty() || files.iter().any(|f| f.excluded) {
        // 单独的排除文件可与另一文件的授权配对。元数据本身不构成基础授权。
        let bases: BTreeSet<_> = specials
            .iter()
            .chain(&ordinary)
            .chain(&explicit)
            .copied()
            .chain(
                files
                    .iter()
                    .flat_map(|f| f.hints.iter().map(String::as_str)),
            )
            .map(base)
            .filter(|s| !s.is_empty())
            .collect();
        let foundation = bases
            .first()
            .copied()
            .or_else(|| {
                files
                    .iter()
                    .find_map(|f| f.exact.first().map(|id| base(id)))
            })
            .unwrap_or("");
        if bases.len() > 1
            || files
                .iter()
                .any(|f| !f.exact.is_empty() && !f.exact.iter().any(|id| base(id) == foundation))
        {
            return Err(Conflict);
        }
        let grant = !explicit.is_empty() || files.iter().any(|f| f.grant);
        if specials.is_empty() && !grant {
            return Err(Conflict);
        }
        let id = specials
            .iter()
            .copied()
            .find(|id| *id != "NO-CLAUDE")
            .unwrap_or_else(|| {
                if grant {
                    variant(foundation)
                } else {
                    "NO-CLAUDE"
                }
            });
        return Ok((id, true));
    }
    let fallback = osi_name(known.first().copied().unwrap_or(title));
    if fallback.is_some_and(|name| !matches(name) || explicit.iter().any(|id| *id != name)) {
        return Err(Conflict);
    }
    let upstream_match = ordinary
        .into_iter()
        .find(|id| Some(comparable(id)) == matching.map(comparable));
    let id = fallback
        .or(upstream_match)
        .or_else(|| files.iter().find(|f| f.standalone).and_then(|f| f.id))
        .ok_or(Failure::Missing)?;
    Ok((id, upstream.len() != 1 || files.iter().any(|f| !f.verified)))
}

#[cfg(test)]
mod tests;

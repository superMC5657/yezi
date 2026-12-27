//! Windows EXE naming evidence. A lone unmarked file stays provisional until PE inspection.
use super::vocab::DetectedArch;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ExeRole {
    Uninstaller,
    Installer,
    Portable,
    Unmarked,
}

const SEPARATORS: [char; 4] = ['-', '_', '.', ' '];

// The same suffix determines the product boundary and the attached CPU,
// including Brave…SetupArm64 and Patchy…Arm64[No]Installer.
static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:standalone)?(?:silent)?(?:(arm64|x64)(?:no)?)?(?:setup|installer)(arm64|x64|32|64)?$",
    )
    .unwrap()
});

pub(crate) fn installer_arch(stem: &str) -> Option<DetectedArch> {
    let cpu = stem.split(SEPARATORS).find_map(|part| {
        let suffix = SUFFIX.captures(part)?;
        suffix.get(2).or_else(|| suffix.get(1))
    })?;
    match cpu.as_str() {
        "arm64" => Some(DetectedArch::Aarch64),
        "32" => Some(DetectedArch::X86),
        "64" | "x64" => Some(DetectedArch::X86_64),
        _ => None,
    }
}

pub fn is_uninstaller(stem: &str) -> bool {
    // Require a separate role so products such as BCUninstaller still work.
    stem.split(SEPARATORS).any(|part| {
        matches!(part, "uninstall" | "uninst")
            || part.strip_prefix("un").is_some_and(is_installer_token)
            || part
                .strip_prefix("unins")
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn is_installer_token(part: &str) -> bool {
    SUFFIX.find(part).is_some_and(|marker| marker.start() == 0)
}

fn no_installer(previous: &str, part: &str) -> bool {
    (previous == "no" && is_installer_token(part))
        || part.strip_prefix("no").is_some_and(is_installer_token)
        || (part.ends_with("noinstaller") && installer_arch(part).is_some())
}

pub fn has_explicit_installer_keyword(stem_lower: &str) -> bool {
    stem_role(stem_lower) == ExeRole::Installer
}

fn stem_role(stem_lower: &str) -> ExeRole {
    if is_uninstaller(stem_lower) {
        return ExeRole::Uninstaller;
    }
    if stem_lower.ends_with(".paf") || stem_lower.contains(".paf.") {
        return ExeRole::Installer;
    }
    let mut previous = "";
    let mut role = ExeRole::Unmarked;
    for part in stem_lower.split(SEPARATORS) {
        if no_installer(previous, part) || part == "portable" {
            role = ExeRole::Portable;
        } else if matches!(part, "install" | "bootstrapper") || SUFFIX.is_match(part) {
            return ExeRole::Installer;
        }
        previous = part;
    }
    role
}

fn strip_leading_marker(stem: &str) -> Option<&str> {
    let (first, rest) = stem.split_once(SEPARATORS)?;
    (matches!(first, "setup" | "installer") && !rest.is_empty()).then_some(rest)
}

/// Restore the product prefix for names such as BrowserStandaloneSetupArm64.
/// Ranking may use this weaker hint, but it cannot establish a portable pair.
pub(crate) fn product_stem(stem: &str) -> &str {
    let stem = strip_leading_marker(stem).unwrap_or(stem);
    match SUFFIX.find(stem) {
        Some(suffix) if suffix.start() > 0 => &stem[..suffix.start()],
        _ => stem,
    }
}

impl ExeRole {
    pub fn parse(filename: &str, stem_lower: &str) -> Self {
        let role = stem_role(stem_lower);
        if role != Self::Unmarked {
            return role;
        }
        let camel_portable = filename
            .rsplit_once('.')
            .and_then(|(stem, _)| stem.strip_suffix("Portable"))
            .is_some_and(|prefix| prefix.ends_with(char::is_lowercase));
        if camel_portable {
            Self::Portable
        } else {
            Self::Unmarked
        }
    }
}

/// Keep the complete product, version, arch and variant. Removing only the
/// marked segment also handles e.g. Tool-1.0-setup-arm64.exe.
pub(crate) fn paired_stem(stem: &str) -> Option<String> {
    if let Some(base) = strip_leading_marker(stem) {
        return Some(base.to_owned());
    }
    for (offset, sep) in stem.match_indices(SEPARATORS) {
        if offset == 0 {
            continue;
        }
        let tail = &stem[offset + sep.len()..];
        let marker = tail.split(SEPARATORS).next()?;
        if matches!(marker, "setup" | "installer") {
            return Some(format!("{}{}", &stem[..offset], &tail[marker.len()..]));
        }
    }
    None
}

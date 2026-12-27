//! Windows EXE naming evidence. A lone unmarked file stays provisional until PE inspection.
use super::vocab::contains_word;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ExeRole {
    Installer,
    Portable,
    Unmarked,
}

// Attached markers identify installers (OpenShellSetup, Brave...SetupArm64),
// but only a separate marker can be removed to match a sibling.
static INSTALLER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:setup|installer)(?:32|64|arm64|x64)?(?:$|[-_. ])|(?:^|[-_. ])(?:install|bootstrapper)(?:$|[-_. ])|\.paf(?:$|\.)").unwrap()
});

pub fn has_explicit_installer_keyword(stem_lower: &str) -> bool {
    INSTALLER.is_match(stem_lower)
}

/// Restore the product prefix for names such as BrowserStandaloneSetupArm64.
/// Ranking may use this weaker hint, but it cannot establish a portable pair.
pub(crate) fn product_stem(stem: &str) -> &str {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:standalone)?(?:silent)?(?:setup|installer)(?:arm64|x64|32|64)?$").unwrap()
    });
    match SUFFIX.find(stem) {
        Some(suffix) if suffix.start() > 0 => &stem[..suffix.start()],
        _ => stem,
    }
}

impl ExeRole {
    pub fn parse(filename: &str, stem_lower: &str) -> Self {
        if has_explicit_installer_keyword(stem_lower) {
            return Self::Installer;
        }
        let camel_portable = filename
            .rsplit_once('.')
            .and_then(|(stem, _)| stem.strip_suffix("Portable"))
            .is_some_and(|prefix| prefix.ends_with(char::is_lowercase));
        if contains_word(stem_lower, "portable") || camel_portable {
            Self::Portable
        } else {
            Self::Unmarked
        }
    }
}

/// Keep the complete product, version, arch and variant. Removing only the
/// marked segment also handles e.g. Tool-1.0-setup-arm64.exe.
pub(crate) fn paired_stem(stem: &str) -> Option<String> {
    for (offset, sep) in stem.match_indices(['-', '_', '.', ' ']) {
        if offset == 0 {
            continue;
        }
        let tail = &stem[offset + sep.len()..];
        let marker = tail.split(['-', '_', '.', ' ']).next()?;
        if matches!(marker, "setup" | "installer") {
            return Some(format!("{}{}", &stem[..offset], &tail[marker.len()..]));
        }
    }
    None
}

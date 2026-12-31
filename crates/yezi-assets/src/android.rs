//! Android ranks the filenames in one Release against the device's ordered ABIs.
//! Desktop presentation fields, process architecture and download counts are not evidence.
use crate::vocab::{self, contains_word, DetectedArch, DetectedOs};
use std::collections::HashSet;
use yezi_model::models::ReleaseAsset;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkCandidate {
    /// Index in the caller's original, unsorted Release.
    pub index: usize,
    /// A named Android ABI, "universal", or None when package inspection is required.
    pub abi: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApkRanking {
    pub candidates: Vec<ApkCandidate>,
    /// Index in the original Release, only for a unique, explicit best match.
    pub recommended: Option<usize>,
    pub excluded: Vec<(usize, ApkExclusion)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApkExclusion {
    NotApk,
    Bundle,
    Split,
    Checksum,
    Debug,
    Companion,
    AmbiguousAbi,
    UnsupportedAbi,
    DeviceUnknown,
    InvalidAsset,
}

impl ApkExclusion {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotApk => "not_apk",
            Self::Bundle => "bundle",
            Self::Split => "split",
            Self::Checksum => "checksum",
            Self::Debug => "debug",
            Self::Companion => "companion",
            Self::AmbiguousAbi => "ambiguous_abi",
            Self::UnsupportedAbi => "unsupported_abi",
            Self::DeviceUnknown => "device_unknown",
            Self::InvalidAsset => "invalid_asset",
        }
    }
}

fn words(stem: &str) -> String {
    stem.replace(['_', '.', '+', ' ', '(', ')', '[', ']'], "-")
}

/// Read explicit filename markers only. This does not attest the APK's contents.
pub fn apk_abi(name: &str) -> Result<Option<&'static str>, ApkExclusion> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".apk").ok_or(ApkExclusion::NotApk)?;
    abi_from_words(&words(stem))
}

fn abi_from_words(stem: &str) -> Result<Option<&'static str>, ApkExclusion> {
    let mut found = None;
    let mut tokens = stem.split('-').filter(|s| !s.is_empty()).peekable();
    while let Some(token) = tokens.next() {
        // Consume compound markers before their prefixes, especially x86_64.
        let pair = match (token, tokens.peek().copied()) {
            ("x86", Some("64")) => Some("x86_64"),
            ("arm" | "aarch", Some("64")) => Some("arm64"),
            ("armeabi", Some("v7a")) => Some("armeabi-v7a"),
            ("32" | "64", Some("bit")) => return Err(ApkExclusion::AmbiguousAbi),
            _ => None,
        };
        let marker = if let Some(pair) = pair {
            tokens.next();
            pair
        } else {
            token
        };
        let abi = match marker {
            "arm64v8a" => "arm64-v8a",
            "arm7" | "armeabiv7a" => "armeabi-v7a",
            "x32" => "x86",
            "arm" | "arm32" | "armeabi" | "32bit" | "64bit" => {
                return Err(ApkExclusion::AmbiguousAbi)
            }
            _ => {
                let arch = vocab::detect_arch(marker);
                if !arch.explicit {
                    continue;
                }
                match arch.arch {
                    DetectedArch::Aarch64 => "arm64-v8a",
                    DetectedArch::Armv7 => "armeabi-v7a",
                    DetectedArch::X86_64 => "x86_64",
                    DetectedArch::X86 => "x86",
                    DetectedArch::Riscv64 => "riscv64",
                    DetectedArch::Universal => "universal",
                    _ => return Err(ApkExclusion::UnsupportedAbi),
                }
            }
        };
        if found.replace(abi).is_some_and(|old| old != abi) {
            return Err(ApkExclusion::AmbiguousAbi);
        }
    }
    Ok(found)
}

fn repo_name(app_id: &str) -> String {
    words(
        &app_id
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase(),
    )
}

/// Evidence from one Release, including files omitted from the desktop display.
pub struct ApkInventory {
    split_modules: HashSet<String>,
}

impl ApkInventory {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut split_modules = HashSet::new();
        for name in names {
            if let Some(module) = name.to_ascii_lowercase().strip_suffix("-master.apk") {
                if !module.is_empty() {
                    split_modules.insert(module.to_owned());
                }
            }
        }
        Self { split_modules }
    }

    // bundletool uses the same module prefix for the master and its configuration
    // APKs. A matching ABI suffix alone is common on standalone builds too.
    fn is_module_split(&self, stem: &str) -> bool {
        let Some((module, config)) = stem.rsplit_once('-') else {
            return false;
        };
        self.split_modules.contains(module)
            && (matches!(
                config,
                "arm64_v8a"
                    | "armeabi_v7a"
                    | "x86"
                    | "x86_64"
                    | "riscv64"
                    | "ldpi"
                    | "mdpi"
                    | "tvdpi"
                    | "hdpi"
                    | "xhdpi"
                    | "xxhdpi"
                    | "xxxhdpi"
            ) || (config.len() == 2 && config.bytes().all(|b| b.is_ascii_lowercase())))
    }

    /// A filename alone can explain a missing row, never establish eligibility.
    pub fn filename_exclusion(&self, name: &str, app_id: &str) -> Option<ApkExclusion> {
        self.standalone(name, &repo_name(app_id)).err()
    }

    fn standalone(&self, name: &str, repo: &str) -> Result<Option<&'static str>, ApkExclusion> {
        use ApkExclusion::*;
        let lower = name.to_ascii_lowercase();
        if crate::single::is_checksum_or_signature(&lower)
            || crate::is_checksum_manifest_asset(&lower)
            || lower.ends_with(".minisig")
            || lower.ends_with(".gpg")
        {
            return Err(Checksum);
        }
        if [".aab", ".apks", ".xapk", ".apkm"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        {
            return Err(Bundle);
        }
        let stem = lower.strip_suffix(".apk").ok_or(NotApk)?;
        if stem.trim().is_empty()
            || name.contains(['/', '\\'])
            || name.contains(char::is_control)
            || crate::single::has_explicit_source_marker(&lower)
        {
            return Err(InvalidAsset);
        }
        if self.is_module_split(stem) {
            return Err(Split);
        }
        let stem = words(stem);
        let has = |tokens: &[&str]| tokens.iter().any(|t| contains_word(&stem, t));
        if has(&["sha256", "sha512", "sha1", "md5", "sig"]) {
            return Err(Checksum);
        }
        if has(&["split", "splits", "base", "config", "splitconfig"]) || stem.ends_with("-master") {
            return Err(Split);
        }
        if has(&["unsigned", "unaligned"]) {
            return Err(InvalidAsset);
        }
        if has(&["debug", "debuggable", "androidtest", "test", "tests"]) {
            return Err(Debug);
        }
        if vocab::is_companion_asset(&stem, repo)
            || [
                "companion",
                "plugin",
                "addon",
                "wear",
                "wearos",
                "watch",
                "perfetto",
            ]
            .iter()
            .any(|t| contains_word(&stem, t) && !contains_word(repo, t))
        {
            return Err(Companion);
        }
        // Alpine Linux also distributes .apk files.
        if vocab::detect_explicit_os(&stem).is_some_and(|os| os != DetectedOs::Android)
            || stem.split('-').any(|token| token.starts_with("alpine"))
        {
            return Err(NotApk);
        }
        abi_from_words(&stem)
    }

    // Device admission is shared by lightweight release checks and the full picker.
    fn candidate(
        &self,
        name: &str,
        valid_asset: bool,
        repo: &str,
        abis: &[String],
    ) -> Result<(usize, Option<&'static str>), ApkExclusion> {
        let abi = self.standalone(name, repo)?;
        if !valid_asset {
            return Err(ApkExclusion::InvalidAsset);
        }
        let tier = match abi {
            None => Ok(abis.len() + 1),
            Some("universal") => Ok(abis.len()),
            Some(_) if abis.is_empty() => Err(ApkExclusion::DeviceUnknown),
            Some(abi) => abis
                .iter()
                .position(|item| item == abi)
                .ok_or(ApkExclusion::UnsupportedAbi),
        }?;
        Ok((tier, abi))
    }

    /// Metadata alone can suggest a release to review. It never produces a selection key.
    pub fn has_candidate(
        assets: &std::collections::BTreeMap<String, u64>,
        app_id: &str,
        abis: &[String],
    ) -> bool {
        let inventory = Self::new(assets.keys().map(String::as_str));
        let gate = crate::size_gate_for_app(app_id, None);
        let repo = repo_name(app_id);
        assets.iter().any(|(name, &size)| {
            inventory
                .candidate(name, gate.allows(size), &repo, abis)
                .is_ok()
        })
    }

    /// Empty ABIs mean the device facts are unavailable. Only an explicit universal
    /// package can then be recommended. Same-tier variants always need a user choice.
    pub fn rank_apks(&self, assets: &[ReleaseAsset], repo: &str, abis: &[String]) -> ApkRanking {
        let gate = crate::size_gate_for_app(repo, None);
        let repo = repo_name(repo);
        let mut names = HashSet::new();
        let mut duplicates = HashSet::new();
        for asset in assets {
            if !names.insert(&asset.name) {
                duplicates.insert(&asset.name);
            }
        }
        let mut ranked = Vec::new();
        let mut excluded = Vec::new();
        for (index, asset) in assets.iter().enumerate() {
            let eligible = self
                .candidate(
                    &asset.name,
                    !duplicates.contains(&asset.name) && gate.allows(asset.size_bytes),
                    &repo,
                    abis,
                )
                .map(|(tier, abi)| {
                    (
                        tier,
                        ApkCandidate {
                            index,
                            abi: abi.map(str::to_owned),
                        },
                    )
                });
            match eligible {
                Ok(item) => ranked.push(item),
                Err(reason) => excluded.push((index, reason)),
            }
        }
        ranked.sort_by_key(|(tier, item)| (*tier, &assets[item.index].name));
        excluded.sort_by_key(|(i, _)| (&assets[*i].name, &assets[*i].upstream_id));
        let recommended = ranked.first().and_then(|(tier, best)| {
            (best.abi.is_some() && ranked.get(1).is_none_or(|(second, _)| second != tier))
                .then_some(best.index)
        });
        ApkRanking {
            candidates: ranked.into_iter().map(|(_, item)| item).collect(),
            recommended,
            excluded,
        }
    }
}

/// Use only when the input contains every file in the Release.
pub fn rank_apks(assets: &[ReleaseAsset], repo: &str, abis: &[String]) -> ApkRanking {
    ApkInventory::new(assets.iter().map(|a| a.name.as_str())).rank_apks(assets, repo, abis)
}

#[cfg(test)]
mod tests;

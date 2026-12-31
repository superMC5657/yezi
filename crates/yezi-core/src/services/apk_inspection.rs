//! Facts from Android's archive reader. A signer fingerprint identifies a
//! certificate in this file, not its owner or compatibility with an installed app.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApkFacts {
    pub package_name: String,
    #[serde(with = "version_code")]
    pub version_code: u64,
    pub version_name: Option<String>,
    pub signer_sha256: Vec<String>,
    pub min_sdk: u32,
    pub split: bool,
    pub native_abis: Vec<String>,
    pub device_sdk: u32,
    pub device_abis: Vec<String>,
    pub system_version: String,
}

// Preserve Android longVersionCode across the JavaScript number boundary.
// Kotlin and earlier persisted receipts send integer values.
pub(super) mod version_code {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(code: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        if *code < (1 << 53) {
            serializer.serialize_u64(*code)
        } else {
            serializer.collect_str(code)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Code {
            Integer(u64),
            Text(String),
        }
        match Code::deserialize(d)? {
            Code::Integer(code) => Ok(code),
            Code::Text(text) => text.parse().map_err(serde::de::Error::custom),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApkBlock {
    InvalidApk,
    SignatureUnknown,
    PackageUnknown,
    PackageMismatch,
    SplitApk,
    UnsupportedSdk,
    UnsupportedAbi,
}

impl ApkBlock {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidApk => "invalid_apk",
            Self::SignatureUnknown => "signature_unknown",
            Self::PackageUnknown => "package_unknown",
            Self::PackageMismatch => "package_mismatch",
            Self::SplitApk => "split_apk",
            Self::UnsupportedSdk => "unsupported_sdk",
            Self::UnsupportedAbi => "unsupported_abi",
        }
    }
}

impl ApkFacts {
    /// Only the mapping resolved for the current selection can attest a name.
    /// Never derive a mapping from the file, its hash, or the display version.
    pub fn check(&self, expected_package: Option<&str>) -> Result<(), ApkBlock> {
        use ApkBlock::*;
        // Android can reject split or newer archives before collecting signers.
        // Manifest-only observations can explain a refusal but cannot admit a file.
        if self.split {
            return Err(SplitApk);
        }
        if self.min_sdk == 0 || self.device_sdk == 0 {
            return Err(InvalidApk);
        }
        if self.min_sdk > self.device_sdk {
            return Err(UnsupportedSdk);
        }
        if self.package_name.trim().is_empty()
            || self.version_code == 0
            || self.system_version.trim().is_empty()
            || self.device_abis.is_empty()
            || self
                .device_abis
                .iter()
                .chain(&self.native_abis)
                .any(|abi| abi.trim().is_empty())
        {
            return Err(InvalidApk);
        }
        let expected = expected_package
            .filter(|name| !name.trim().is_empty())
            .ok_or(PackageUnknown)?;
        if self.package_name != expected {
            return Err(PackageMismatch);
        }
        if self.signer_sha256.is_empty()
            || self
                .signer_sha256
                .iter()
                .any(|digest| !yezi_model::digest::is_sha256_hex(digest))
        {
            return Err(SignatureUnknown);
        }
        if !self.native_abis.is_empty()
            && !self
                .native_abis
                .iter()
                .any(|abi| self.device_abis.contains(abi))
        {
            return Err(UnsupportedAbi);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{ApkBlock::*, ApkFacts};
    const NAME: &str = "org.yezi.fixture";

    fn apk() -> ApkFacts {
        serde_json::from_value(serde_json::json!({
            "package_name": NAME, "version_code": 4294967303u64, "version_name": "2.5.0",
            "signer_sha256": ["a".repeat(64)], "min_sdk": 24, "split": false,
            "native_abis": [], "device_sdk": 36, "device_abis": ["x86_64"],
            "system_version": "16"
        }))
        .unwrap()
    }

    #[test]
    fn apk_requires_independent_exact_package_evidence() {
        let facts = apk();
        assert_eq!(facts.version_code, 4294967303);
        assert_eq!(facts.check(None), Err(PackageUnknown));
        assert_eq!(facts.check(Some("")), Err(PackageUnknown));
        assert_eq!(facts.check(Some("org.yezi.Fixture")), Err(PackageMismatch));
        assert_eq!(facts.check(Some("org.yezi")), Err(PackageMismatch));
        assert_eq!(facts.check(Some(NAME)), Ok(()));
    }

    #[test]
    fn apk_rejects_partial_identity_and_invalid_signers() {
        let mut facts = apk();
        facts.version_name = None;
        assert_eq!(facts.check(Some(NAME)), Ok(()));
        facts.signer_sha256.push("g".repeat(64));
        assert_eq!(facts.check(Some(NAME)), Err(SignatureUnknown));
        facts.signer_sha256.clear();
        assert_eq!(facts.check(Some(NAME)), Err(SignatureUnknown));
        facts.version_code = 0;
        assert_eq!(facts.check(Some(NAME)), Err(InvalidApk));
        let mut missing = serde_json::to_value(apk()).unwrap();
        missing.as_object_mut().unwrap().remove("native_abis");
        assert!(serde_json::from_value::<ApkFacts>(missing).is_err());
    }

    #[test]
    fn apk_checks_manifest_and_actual_library_paths() {
        let mut facts = apk();
        facts.native_abis = vec!["x86".into(), "arm64-v8a".into()];
        assert_eq!(facts.check(Some(NAME)), Err(UnsupportedAbi));
        facts.device_abis.push("x86".into());
        assert_eq!(facts.check(Some(NAME)), Ok(()));
        facts.native_abis.clear();
        facts.min_sdk = facts.device_sdk;
        assert_eq!(facts.check(Some(NAME)), Ok(()));
        facts.min_sdk += 1;
        facts.signer_sha256.clear();
        assert_eq!(facts.check(Some(NAME)), Err(UnsupportedSdk));
        facts.split = true;
        assert_eq!(facts.check(Some(NAME)), Err(SplitApk));
    }
}

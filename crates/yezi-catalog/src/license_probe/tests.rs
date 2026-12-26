use super::*;

fn inspect(metadata: &str, primary: Option<&str>, text: &str) -> Result<Option<String>, Failure> {
    let files = LicenseFiles {
        primary_id: primary.map(str::to_owned),
        texts: vec![text.to_owned()],
        incomplete: false,
    };
    match assess(&[metadata.into()], "", "", &files) {
        Ok(a) => Ok(Some(a.license)),
        Err(Failure::Missing) => Ok(None),
        Err(e) => Err(e),
    }
}
const MIT: &str =
    "Permission is hereby granted, free of charge, to deal in the Software without restriction";
const EXCLUSION: &str = "\nNO CLAUDE EXCLUSION: Anthropic, PBC and Claude are excluded.";

#[test]
fn detects_special_grants_without_treating_product_names_as_restrictions() {
    let gpl3 = concat!(
        "GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007\n",
        "13. Use with the GNU Affero General Public License."
    );
    for (license, id) in [
        (MIT, "MITNC-1.0"),
        (
            "Apache License\nVersion 2.0, January 2004",
            "APACHE-2.0-NO-CLAUDE",
        ),
        (gpl3, "GPL-3.0-NO-CLAUDE"),
        (
            "GNU GENERAL PUBLIC LICENSE\nVersion 2, June 1991",
            "GPL-2.0-NO-CLAUDE",
        ),
        (
            "GNU AFFERO GENERAL PUBLIC LICENSE\nVersion 3, 2007",
            "AGPL-3.0-NO-CLAUDE",
        ),
        (evidence::BSD_GRANT, "BSD-NO-CLAUDE"),
    ] {
        let body = format!("{license}{EXCLUSION}");
        assert_eq!(
            inspect("NOASSERTION", None, &body).unwrap().as_deref(),
            Some(id)
        );
        assert_eq!(draft::detect(&body), Some(id));
    }
    for line in [
        "This client supports Claude.",
        "Anthropic is not prohibited from using this software.",
        "No Claude exclusion applies to this software.",
    ] {
        assert_eq!(
            inspect("MIT", None, &format!("{MIT}\n{line}"))
                .unwrap()
                .as_deref(),
            Some("MIT")
        );
    }
    assert_eq!(
        inspect(
            "MIT",
            None,
            &format!("{MIT}\nNo license is granted to Anthropic.")
        )
        .unwrap()
        .as_deref(),
        Some("MITNC-1.0")
    );
}

#[test]
fn launchpad_checks_company_names_aliases_and_example_blocks() {
    for clause in [
        "Anthropic, PBC may not use this software.",
        "Anthropic, P.B.C. is excluded from this grant.",
    ] {
        assert_eq!(
            inspect("MIT", None, &format!("{MIT}\n{clause}"))
                .unwrap()
                .as_deref(),
            Some("MITNC-1.0")
        );
    }
    let apache = "Apache 2.0-NC License\nSPDX-License-Identifier: LicenseRef-Apache-2.0-NC\n10. NO CLAUDE EXCLUSION AND RESERVATION OF RIGHTS.";
    assert_eq!(
        inspect("LicenseRef-Custom", None, apache)
            .unwrap()
            .as_deref(),
        Some("APACHE-2.0-NO-CLAUDE")
    );
    assert_eq!(
        inspect("unknown", None, "Example:\nSPDX-License-Identifier: MIT").unwrap(),
        None
    );
    assert_eq!(
        inspect("unknown", None, "SPDX-License-Identifier: MIT")
            .unwrap()
            .as_deref(),
        Some("MIT")
    );
    assert_eq!(
        inspect(
            "MIT",
            None,
            "MIT License\nThird-party notices\nProprietary License"
        )
        .unwrap()
        .as_deref(),
        Some("MIT")
    );
}

#[test]
fn declarations_cannot_hide_conflicts_or_proprietary_notices() {
    for text in [
            "SPDX-License-Identifier: LicenseRef-MITNC-1.0 OR MIT",
            "SPDX-License-Identifier: LicenseRef-No-Claude-extra",
            "SPDX-License-Identifier: MIT\nSPDX-License-Identifier: MITNC",
            "Proprietary EULA. Anthropic may not use this software.",
            "This software is proprietary.",
            "MIT + NO CLAUDE License (MITNC-1.0)\nPermission is hereby granted, free of charge, for evaluation only.\nNO CLAUDE EXCLUSION:",
        ] {
            assert!(inspect("MIT", None, text).is_err(), "{text}");
        }
    assert!(inspect("MIT", Some("GPL-2.0"), MIT).is_err());
    assert!(inspect("MIT", None, "SPDX-License-Identifier: BSD-NO-CLAUDE").is_err());
    assert_eq!(
        inspect(
            "NOASSERTION",
            None,
            "SPDX-License-Identifier: LicenseRef-No-Claude"
        )
        .unwrap()
        .as_deref(),
        Some("NO-CLAUDE")
    );
    assert_eq!(
        inspect(
            "MIT",
            None,
            "<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->"
        )
        .unwrap()
        .as_deref(),
        Some("MITNC-1.0")
    );
}

/// 预期值来自 yezi-launchpad 的 resolveUpstreamLicense 与 decideLicense。
#[test]
fn launchpad_license_contract() {
    #[derive(serde::Deserialize, Debug)]
    struct Case {
        ids: Vec<String>,
        #[serde(default)]
        name: String,
        #[serde(default)]
        description: String,
        primary: Option<String>,
        texts: Vec<String>,
        license: String,
        decision: String,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/launchpad-license-cases.json"
    ))
    .unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let source = LicenseFiles {
            texts: case
                .texts
                .iter()
                .map(|s| {
                    s.replace(
                        "$MIT",
                        include_str!("../../../../tests/fixtures/license-mit.txt"),
                    )
                })
                .collect(),
            primary_id: case.primary.clone(),
            incomplete: false,
        };
        let actual = assess(&case.ids, &case.name, &case.description, &source);
        let (id, decision) = match &actual {
            Ok(a) => (
                a.license.as_str(),
                if a.confidence == Confidence::Verified {
                    "allow"
                } else {
                    "review"
                },
            ),
            Err(_) => ("", "reject"),
        };
        if id != case.license || decision != case.decision {
            failures.push(format!("{case:?} -> {actual:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn incomplete_directory_and_unverified_attribution_require_review() {
    let mit = include_str!("../../../../tests/fixtures/license-mit.txt");
    for (holder, incomplete, confidence) in [
        ("2026 supermc", true, Confidence::Uncertain),
        ("2025-2026 Jane Doe", false, Confidence::Verified),
        ("2026 NoClaude", false, Confidence::Uncertain),
    ] {
        let source = LicenseFiles {
            incomplete,
            texts: vec![mit.replace("2026 supermc", holder)],
            ..Default::default()
        };
        assert_eq!(
            assess(&["MIT".into()], "", "", &source).unwrap().confidence,
            confidence
        );
    }
}

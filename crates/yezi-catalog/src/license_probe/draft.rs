//! 目录仓只从主许可提取明确的特殊许可或专有声明，普通授权以仓库元数据为准。
use super::{
    evidence::{self, BSD_GRANT, PERMISSION},
    *,
};
use yezi_model::{catalog_models::GitHubLicense, is_placeholder_license};

fn should_probe(raw: Option<&GitHubLicense>, display: &str) -> bool {
    let id = raw
        .map_or(display, |lic| lic.spdx_id.as_deref().unwrap_or(""))
        .trim();
    is_placeholder_license(id)
        || id.to_ascii_lowercase().starts_with("licenseref-")
        || (raw.is_none() && (osi_name(id).is_some() || no_claude_id(id).is_some()))
}

pub async fn github_draft(
    owner: &str,
    repo: &str,
    token: Option<&str>,
    raw: Option<&GitHubLicense>,
    display: &str,
    description: &str,
) -> Option<String> {
    if !should_probe(raw, display) {
        return None;
    }
    let coord = UniversalRepoCoord {
        forge: crate::forge::ForgeType::GitHub,
        host: "github.com".into(),
        owner: owner.into(),
        repo: repo.into(),
    };
    let files = ForgeRegistry::fetch_license_files(&coord, token, LicenseScope::Primary)
        .await
        .ok();
    let text = files
        .as_ref()
        .and_then(|files| files.texts.first())
        .map_or("", String::as_str);
    resolve(raw, display, description, text).map(str::to_owned)
}

fn resolve(
    raw: Option<&GitHubLicense>,
    display: &str,
    description: &str,
    text: &str,
) -> Option<&'static str> {
    let id = raw
        .map_or(display, |lic| lic.spdx_id.as_deref().unwrap_or(""))
        .trim();
    let name = raw
        .and_then(|lic| lic.name.as_deref())
        .unwrap_or(display)
        .trim();
    let detected = detect(text);
    if let Some(special) = detected.and_then(no_claude_id).or_else(|| no_claude_id(id)) {
        return Some(special);
    }
    let unknown = is_placeholder_license(id) || (raw.is_none() && osi_name(id).is_some());
    if evidence::proprietary(id)
        || detected == Some("Proprietary")
        || (unknown && (evidence::proprietary(name) || closed(description.trim())))
    {
        return Some("Proprietary");
    }
    if unknown {
        osi_name(name)
    } else {
        None
    }
}

fn closed(text: &str) -> bool {
    re!(r"(?i)^(?:this|the) (?:software|application|program|project|app) is (?:proprietary(?: and confidential)?|closed[- ]source)(?: software)?(?:[.!\r\n]|$)").is_match(text)
        || re!(r"^本(?:软件|应用|程序|项目)(?:为|是|属于)闭源(?:软件|应用|程序|项目)?(?:[。！\r\n]|$)").is_match(text)
}

pub(super) fn detect(text: &str) -> Option<&'static str> {
    let text = text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut declarations =
        re!(r"(?im)^[\uFEFF \t]*SPDX-License-Identifier:(.*)$").captures_iter(&text);
    if let Some(cap) = declarations.next() {
        if declarations.next().is_some() {
            return None;
        }
        let id = cap[1].trim();
        if evidence::proprietary(id) {
            return Some("Proprietary");
        }
        // 目录仓对 Apache NC 只接受规范标识，广场另支持两个别名。
        let special = no_claude_id(id)
            .filter(|s| *s != "APACHE-2.0-NO-CLAUDE" || s.eq_ignore_ascii_case(id))?;
        return Some(if special == "NO-CLAUDE" {
            grant(&text).unwrap_or(special)
        } else {
            special
        });
    }
    if let Some(id) = grant(&text) {
        let exclusion = re!(concat!(
            r"(?i)\b(?:Anthropic|Claude)\s+(?:(?:may|shall|must)\s+not\s+(?:use|copy|modify|distribute)\s+(?:this|the)\s+software",
            r"|is\s+(?:prohibited\s+from\s+using|not\s+permitted\s+to\s+use)\s+(?:this|the)\s+software",
            r"|is\s+excluded\s+from\s+(?:this|the)\s+(?:grant|license))\b",
            r"|\b(?:no\s+license\s+is\s+granted|(?:this|the)\s+license\s+is\s+not\s+granted)\s+to\s+(?:Anthropic|Claude)\b"
        ));
        return (evidence::exclusion_heading(&text) || exclusion.is_match(&text)).then_some(id);
    }
    let opening = re!(r"(?i)^(?:copyright\b|©)[^\n]*\n+").replace(&text, "");
    let opening =
        re!(r"(?i)^(?:all rights reserved\.\s*)?(?:#+[ \t]*)?").replace(opening.trim_start(), "");
    (closed(&opening) || re!(r"(?i)^(?:proprietary(?: software)?(?: license| EULA)?|closed[- ]source(?: software)?(?: license)?)(?:[.:]|[ \t]*(?:\n|$))|^(?:专有软件许可协议|闭源软件许可协议)(?:[：。\n]|$)").is_match(&opening)).then_some("Proprietary")
}

fn grant(text: &str) -> Option<&'static str> {
    for (pattern, id) in [
        (
            re!(r"(?im)^[ \t]*GNU Affero General Public License\s+Version 3(?:\.0)?(?:[,\s]|$)"),
            "AGPL-3.0-NO-CLAUDE",
        ),
        (
            re!(r"(?im)^[ \t]*GNU General Public License\s+Version 3(?:\.0)?(?:[,\s]|$)"),
            "GPL-3.0-NO-CLAUDE",
        ),
        (
            re!(r"(?im)^[ \t]*GNU General Public License\s+Version 2(?:\.0)?(?:[,\s]|$)"),
            "GPL-2.0-NO-CLAUDE",
        ),
        (
            re!(r"(?im)^[ \t]*Apache License\s+Version 2\.0(?:[,\s]|$)"),
            "APACHE-2.0-NO-CLAUDE",
        ),
    ] {
        if pattern.is_match(text) {
            return Some(id);
        }
    }
    let prose = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if prose.contains(BSD_GRANT) {
        return Some("BSD-NO-CLAUDE");
    }
    (prose.contains(PERMISSION)
        && (evidence::mitnc_title(text)
            || prose.contains("to deal in the software without restriction")))
    .then_some("MITNC-1.0")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_distinguishes_explicit_declarations_from_prose() {
        let mit = include_str!("../../../../tests/fixtures/license-mit.txt");
        for clause in [
            "Anthropic may not use this software.",
            "No license is granted to Anthropic, PBC.",
            "Claude is prohibited from using this software.",
            "Anthropic is excluded from this grant.",
        ] {
            assert_eq!(detect(&format!("{mit}\n{clause}")), Some("MITNC-1.0"));
        }
        for note in [
            "A client for Claude by Anthropic.",
            "No Claude exclusion applies to this software.",
            "Anthropic is not prohibited from using this software.",
            "SPDX-License-Identifier: LicenseRef-No-Claude-Pro\nNO CLAUDE EXCLUSION:",
            "SPDX-License-Identifier: MIT OR MITNC\nNO CLAUDE EXCLUSION:",
            "SPDX-License-Identifier: MIT\nNO CLAUDE EXCLUSION:",
        ] {
            assert_eq!(detect(&format!("{note}\n{mit}")), None, "{note}");
        }
        for notice in [
            "SPDX-License-Identifier: LicenseRef-Proprietary",
            "All rights reserved. Proprietary license.",
            "This software is proprietary and confidential.",
            "Copyright 2026 Acme\n\nThis application is proprietary.",
            "本软件为闭源软件。",
        ] {
            assert_eq!(detect(notice), Some("Proprietary"), "{notice}");
        }
        for notice in [
            "All rights reserved.",
            "End User License Agreement",
            "This project is not proprietary.",
            "Third-party notices\nProprietary License",
            "This software is closed source compatible.",
        ] {
            assert_eq!(detect(notice), None, "{notice}");
        }
    }

    #[test]
    fn raw_and_projected_licenses_recover_the_specific_grant() {
        let mit = "SPDX-License-Identifier: LicenseRef-MITNC-1.0";
        for spdx in [
            "LicenseRef-No-Claude",
            "OTHER",
            "NOASSERTION",
            "LicenseRef-Custom",
        ] {
            let raw = GitHubLicense {
                spdx_id: Some(spdx.into()),
                name: Some("Jabber Open Source License".into()),
                key: Some("other".into()),
            };
            let display = raw.resolve().unwrap();
            for source in [None, Some(&raw)] {
                assert!(should_probe(source, &display));
                assert_eq!(resolve(source, &display, "", mit), Some("MITNC-1.0"));
            }
        }
        assert!(!should_probe(None, "MIT"));
        let gpl = "SPDX-License-Identifier: LicenseRef-No-Claude\nGNU General Public License\nVersion 3, June";
        assert_eq!(detect(gpl), Some("GPL-3.0-NO-CLAUDE"));
        assert_eq!(detect("SPDX-License-Identifier: MIT OR MITNC"), None);
        assert_eq!(
            detect("SPDX-License-Identifier: MIT\nSPDX-License-Identifier: MITNC"),
            None
        );
        assert_eq!(
            detect("Copyright 2026 X\nAll rights reserved.\n# Proprietary License"),
            Some("Proprietary")
        );
        assert_eq!(
            resolve(None, "unknown", "This app is closed-source.", ""),
            Some("Proprietary")
        );
        assert_eq!(
            resolve(None, "unknown", "", "SPDX-License-Identifier: MIT"),
            None
        );
    }
}

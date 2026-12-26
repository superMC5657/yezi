//! 开源协议默认许可名单、配置模型与协议名归一化纯函数。

use serde::{Deserialize, Serialize};

/// 开源协议门禁配置（默认在 `[compile_locks]` 锁定；解锁后经防呆校验回退编译期基线）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseGateConfig {
    #[serde(default = "default_license_gate_enabled")]
    pub enabled: bool,
    #[serde(default = "default_license_gate_allowed")]
    pub allowed: Vec<String>,
}

fn default_license_gate_enabled() -> bool {
    true
}

fn default_license_gate_allowed() -> Vec<String> {
    DEFAULT_LICENSE_ALLOWLIST
        .iter()
        .map(|s| s.to_string())
        .collect()
}

impl Default for LicenseGateConfig {
    fn default() -> Self {
        Self {
            enabled: default_license_gate_enabled(),
            allowed: default_license_gate_allowed(),
        }
    }
}

/// 与 yezi-catalog、yezi-launchpad 的 scripts/lib/license.mjs 共用的投稿范围。
/// 先列 OSI 标识与仅有全名的三项，再列 CC0 和需要人工复核的特殊许可。
pub const DEFAULT_LICENSE_ALLOWLIST: &[&str] = &[
    "0BSD",
    "AAL",
    "AFL-3.0",
    "AGPL-3.0",
    "APACHE-1.1",
    "APACHE-2.0",
    "APL-1.0",
    "APSL-2.0",
    "ARTISTIC-1.0",
    "ARTISTIC-1.0-PERL",
    "ARTISTIC-2.0",
    "BLUEOAK-1.0.0",
    "BSD-1-CLAUSE",
    "BSD-2-CLAUSE",
    "BSD-2-CLAUSE-PATENT",
    "BSD-3-CLAUSE",
    "BSD-3-CLAUSE-LBNL",
    "BSD-3-CLAUSE-OPEN-MPI",
    "BSL-1.0",
    "CAL-1.0",
    "CATOSL-1.1",
    "CDDL-1.0",
    "CDDL-1.1",
    "CECILL-2.1",
    "CERN-OHL-P-2.0",
    "CERN-OHL-S-2.0",
    "CERN-OHL-W-2.0",
    "CNRI-PYTHON",
    "CNRI-PYTHON-GPL-COMPATIBLE",
    "CPAL-1.0",
    "CPL-1.0",
    "CUA-OPL-1.0",
    "CURL",
    "ECL-1.0",
    "ECL-2.0",
    "ECOS-2.0",
    "EFL-1.0",
    "EFL-2.0",
    "ENTESSA",
    "EPL-1.0",
    "EPL-2.0",
    "EUDATAGRID",
    "EUPL-1.1",
    "EUPL-1.2",
    "FAIR",
    "FRAMEWORX-1.0",
    "GPL-1.0",
    "GPL-2.0",
    "GPL-3.0",
    "HPND",
    "ICU",
    "INTEL",
    "IPA",
    "IPL-1.0",
    "ISC",
    "JAM",
    "LGPL-2.0",
    "LGPL-2.1",
    "LGPL-3.0",
    "LILIQ-P-1.1",
    "LILIQ-R-1.1",
    "LILIQ-RPLUS-1.1",
    "LPL-1.0",
    "LPL-1.02",
    "LPPL-1.3C",
    "MIROS",
    "MIT",
    "MIT-0",
    "MIT-CMU",
    "MOTOSOTO",
    "MPL-1.0",
    "MPL-1.1",
    "MPL-2.0",
    "MS-PL",
    "MS-RL",
    "MULANPSL-2.0",
    "MULTICS",
    "NASA-1.3",
    "NAUMEN",
    "NCSA",
    "NGPL",
    "NIST-SOFTWARE",
    "NOKIA",
    "NPOSL-3.0",
    "NTP",
    "OCLC-2.0",
    "OFL-1.1",
    "OGTSL",
    "OLDAP-2.8",
    "OLFL-1.3",
    "OSC-1.0",
    "OSET-PL-2.1",
    "OSL-1.0",
    "OSL-2.1",
    "OSL-3.0",
    "PHP-3.0",
    "PHP-3.01",
    "POSTGRESQL",
    "PYTHON-2.0",
    "PYTHON-2.0.1",
    "QPL-1.0",
    "RPL-1.1",
    "RPL-1.5",
    "RPSL-1.0",
    "RSCPL",
    "SIMPL-2.0",
    "SISSL",
    "SLEEPYCAT",
    "SPL-1.0",
    "UCL-1.0",
    "UNICODE-3.0",
    "UNICODE-DFS-2016",
    "UNLICENSE",
    "UPL-1.0",
    "VSL-1.0",
    "W3C-20150513",
    "WATCOM-1.0",
    "WORDNET",
    "WXWINDOWS",
    "XNET",
    "ZLIB",
    "ZPL-2.0",
    "ZPL-2.1",
    "AFL-1.1",
    "AFL-1.2",
    "AFL-2.0",
    "AFL-2.1",
    "AGPL-3.0-ONLY",
    "AGPL-3.0-OR-LATER",
    "ALGLIB-DOCUMENTATION",
    "APSL-1.0",
    "APSL-1.1",
    "APSL-1.2",
    "ARTISTIC-1.0-CL8",
    "BSD-ASK-TO-ENDORSE",
    "CAL-1.0-COMBINED-WORK-EXCEPTION",
    "GPL-2.0-ONLY",
    "GPL-2.0-OR-LATER",
    "GPL-3.0-ONLY",
    "GPL-3.0-OR-LATER",
    "LGPL-2.0-ONLY",
    "LGPL-2.0-OR-LATER",
    "LGPL-2.1-ONLY",
    "LGPL-2.1-OR-LATER",
    "LGPL-3.0-ONLY",
    "LGPL-3.0-OR-LATER",
    "MIT-MODERN-VARIANT",
    "MPL-2.0-NO-COPYLEFT-EXCEPTION",
    "OFL-1.1-NO-RFN",
    "OFL-1.1-RFN",
    "OSL-2.0",
    "W3C",
    "GPL-1.0-ONLY",
    "GPL-1.0-OR-LATER",
    "Jabber Open Source License",
    "Los Alamos National Labs BSD-3 Variant",
    "MITRE Collaborative Virtual Workspace License",
    "CC0-1.0",
    "MITNC-1.0",
    "APACHE-2.0-NO-CLAUDE",
    "GPL-3.0-NO-CLAUDE",
    "GPL-2.0-NO-CLAUDE",
    "AGPL-3.0-NO-CLAUDE",
    "BSD-NO-CLAUDE",
    "NO-CLAUDE",
];

/// No-Claude 是需人工复核的特殊许可，不能按其基础协议自动通过。
pub fn no_claude_id(raw: &str) -> Option<&'static str> {
    const IDS: &[(&str, &[&str])] = &[
        ("MITNC-1.0", &["MITNC", "LicenseRef-MITNC-1.0"]),
        ("NO-CLAUDE", &["LicenseRef-No-Claude"]),
        (
            "APACHE-2.0-NO-CLAUDE",
            &["LicenseRef-Apache-2.0-NC", "Apache-2.0-NC"],
        ),
        ("GPL-2.0-NO-CLAUDE", &[]),
        ("GPL-3.0-NO-CLAUDE", &[]),
        ("AGPL-3.0-NO-CLAUDE", &[]),
        ("BSD-NO-CLAUDE", &[]),
    ];
    let raw = raw.trim();
    IDS.iter().find_map(|&(id, aliases)| {
        (id.eq_ignore_ascii_case(raw)
            || aliases.iter().any(|alias| alias.eq_ignore_ascii_case(raw)))
        .then_some(id)
    })
}

/// 没有 SPDX ID 的协议只认完整名称。
pub fn osi_name(raw: &str) -> Option<&'static str> {
    let name = raw.trim();
    if !name.contains(' ') {
        return None;
    }
    DEFAULT_LICENSE_ALLOWLIST
        .iter()
        .copied()
        .find(|id| id.eq_ignore_ascii_case(name))
}

/// 本地草稿兼容空格、下划线及 GPL 的 + 简写。完整名称与特殊协议只认明示写法。
pub fn normalize_license_token(raw: &str) -> String {
    if let Some(id) = no_claude_id(raw).or_else(|| osi_name(raw)) {
        return id.to_owned();
    }
    let mut s = raw.trim().to_ascii_uppercase();
    if s.contains([' ', '_']) {
        let folded = s.replace([' ', '_'], "-");
        if no_claude_id(&folded).is_some() {
            return s;
        }
        s = folded;
    }
    if s.ends_with('+') {
        s.pop();
        if !s.ends_with("-OR-LATER") {
            s.push_str("-OR-LATER");
        }
    }
    s
}

/// 显式收窄的名单对许可别名和人工复核项同样生效。
pub fn is_allowed_license(license: &str, allowed: &[String]) -> bool {
    let norm = normalize_license_token(license);
    if norm.is_empty() {
        return false;
    }
    // 默认名单已是规范写法，避免对清单里的每个应用反复分配整份名单。
    let special = no_claude_id(&norm);
    allowed.iter().any(|a| {
        let a = a.trim();
        a.eq_ignore_ascii_case(&norm)
            || (a.contains([' ', '_', '+']) && normalize_license_token(a) == norm)
            || (special.is_some() && no_claude_id(a) == special)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecosystem_submission_snapshot() {
        let ids: std::collections::HashSet<_> = DEFAULT_LICENSE_ALLOWLIST.iter().copied().collect();
        assert_eq!(ids.len(), DEFAULT_LICENSE_ALLOWLIST.len());
        assert_eq!(ids.len(), 154 + 3 + 1 + 7);
        assert_eq!(ids.iter().filter(|id| osi_name(id).is_some()).count(), 3);
        assert_eq!(
            ids.iter().filter(|id| no_claude_id(id).is_some()).count(),
            7
        );
        for id in ids {
            assert_eq!(normalize_license_token(&id.to_ascii_lowercase()), id);
        }
        for bad in [
            "MIT OR NO-CLAUDE",
            "MITNC-1.0-extra",
            "LicenseRef-Other",
            "Jabber_Open_Source_License",
            "BUSL-1.1",
        ] {
            assert!(!is_allowed_license(
                bad,
                &LicenseGateConfig::default().allowed
            ));
        }
    }
}

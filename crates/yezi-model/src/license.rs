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

/// 编译期默认开源协议许可名单（运行时源为嵌入的 `config/yezi.toml`）。
pub const DEFAULT_LICENSE_ALLOWLIST: &[&str] = &[
    "MIT",
    "ISC",
    "APACHE-2.0",
    "APACHE-1.1",
    "GPL-2.0",
    "GPL-2.0-ONLY",
    "GPL-2.0-OR-LATER",
    "GPL-3.0",
    "GPL-3.0-ONLY",
    "GPL-3.0-OR-LATER",
    "LGPL-2.0",
    "LGPL-2.0-ONLY",
    "LGPL-2.0-OR-LATER",
    "LGPL-2.1",
    "LGPL-2.1-ONLY",
    "LGPL-2.1-OR-LATER",
    "LGPL-3.0",
    "LGPL-3.0-ONLY",
    "LGPL-3.0-OR-LATER",
    "AGPL-3.0",
    "AGPL-3.0-ONLY",
    "AGPL-3.0-OR-LATER",
    "BSD-2-CLAUSE",
    "BSD-3-CLAUSE",
    "MPL-2.0",
    "MPL-1.1",
    "MPL-1.0",
    "MS-PL",
    "MS-RL",
    "UNLICENSE",
    "ZLIB",
    "ARTISTIC-2.0",
    "EPL-1.0",
    "EPL-2.0",
    "CDDL-1.0",
    "OSL-3.0",
    "AFL-3.0",
];

/// 协议名归一（纯函数，门禁名单比对与嵌入配置校验共用）：
/// 去空白 → 大写 → 空格/下划线折 `-` → 尾 `+` 视为或后续版本。
pub fn normalize_license_token(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_uppercase().replace([' ', '_'], "-");
    if s.ends_with('+') {
        s.pop();
        if !s.ends_with("-OR-LATER") {
            s.push_str("-OR-LATER");
        }
    }
    s
}

//! 开源协议默认许可名单与协议名归一化纯函数。

/// 编译期默认开源协议许可名单（运行时源为嵌入的 `config.toml`）。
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

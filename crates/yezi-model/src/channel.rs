//! 应用发布通道强类型枚举（`stable` / `preview`），供后端分层 Crate 与 `xtask` 共用。

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// 应用发布通道：
/// - `Stable`：正式通道（数据目录无后缀，允许注册 `yezi://` 深链协议，使用正式版自更新端点）；
/// - `Preview`：预览通道（数据目录带 `.preview` 后缀，隔离注册表/单实例/自更新，不注册 `yezi://` 协议）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    #[default]
    Stable,
    Preview,
}

impl ReleaseChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Preview => "preview",
        }
    }

    pub const fn is_stable(self) -> bool {
        matches!(self, Self::Stable)
    }

    pub const fn is_preview(self) -> bool {
        matches!(self, Self::Preview)
    }

    /// 通道对应的产品显示名 / Windows 自启动与卸载键名。
    pub const fn product_name(self) -> &'static str {
        match self {
            Self::Stable => "YeZi",
            Self::Preview => "YeZi Preview",
        }
    }

    /// 严格解析通道名（仅接受 `"stable"` / `"preview"`，忽略首尾空白与 ASCII 大小写）。
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("stable") {
            Some(Self::Stable)
        } else if trimmed.eq_ignore_ascii_case("preview") {
            Some(Self::Preview)
        } else {
            None
        }
    }

    /// 容错解析通道名：非法值安全回退为 [`ReleaseChannel::Preview`]，
    /// 避免误用正式版数据目录或抢占 `yezi://` 协议。
    pub fn parse_or_preview(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Self::Preview)
    }

    /// 按通道派生有效应用标识（`preview` 为 `<base>.preview`，`stable` 保持原标识）。
    pub fn effective_identifier(self, base_identifier: &str) -> String {
        let base = base_identifier.trim();
        let id = if base.is_empty() {
            "com.yezi.app"
        } else {
            base
        };
        match self {
            Self::Preview => format!("{id}.preview"),
            Self::Stable => id.to_string(),
        }
    }
}

impl fmt::Display for ReleaseChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReleaseChannel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
            .ok_or_else(|| format!("unsupported channel '{s}' (expected 'stable' or 'preview')"))
    }
}

impl<'de> Deserialize<'de> for ReleaseChannel {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "unsupported channel '{raw}' (expected 'stable' or 'preview')"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_serde_roundtrip() {
        assert_eq!(
            ReleaseChannel::parse("stable"),
            Some(ReleaseChannel::Stable)
        );
        assert_eq!(
            ReleaseChannel::parse(" PREVIEW "),
            Some(ReleaseChannel::Preview)
        );
        assert_eq!(ReleaseChannel::parse("canary"), None);
        assert_eq!(
            ReleaseChannel::parse_or_preview("canary"),
            ReleaseChannel::Preview
        );

        assert_eq!(
            serde_json::to_string(&ReleaseChannel::Stable).unwrap(),
            "\"stable\""
        );
        assert_eq!(
            serde_json::to_string(&ReleaseChannel::Preview).unwrap(),
            "\"preview\""
        );
        assert_eq!(
            serde_json::from_str::<ReleaseChannel>("\"PREVIEW\"").unwrap(),
            ReleaseChannel::Preview
        );
        assert!(serde_json::from_str::<ReleaseChannel>("\"canary\"").is_err());

        assert_eq!(
            ReleaseChannel::Stable.effective_identifier("com.yezi.app"),
            "com.yezi.app"
        );
        assert_eq!(
            ReleaseChannel::Preview.effective_identifier("com.yezi.app"),
            "com.yezi.app.preview"
        );
        assert_eq!(ReleaseChannel::Stable.product_name(), "YeZi");
        assert_eq!(ReleaseChannel::Preview.product_name(), "YeZi Preview");
    }
}

//! 双语国际化引擎（编译期嵌入 `zh-CN.json` / `en-US.json`，支持点分键查询、`{{var}}` 插值与复数后缀）。

use gpui::{App, Global, SharedString};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;
use yezi_core::models::{AppCore, AppSummary};

const ZH_CN_RAW: &str = include_str!("../../../assets/locales/zh-CN.json");
const EN_US_RAW: &str = include_str!("../../../assets/locales/en-US.json");

static CATALOG: LazyLock<I18nCatalog> = LazyLock::new(|| {
    I18nCatalog::from_json_strs(ZH_CN_RAW, EN_US_RAW)
        .expect("embedded locale JSONs must parse without error")
});

/// 支持的界面语言（注册为 GPUI `Global` 以支持运行期热切换）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Locale {
    #[default]
    ZhCn,
    EnUs,
}

impl Global for Locale {}

impl Locale {
    /// 返回标准 BCP-47 设置字符串（`"zh-CN"` 或 `"en-US"`）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 宽容解析设置或语言标签；未识别时返回 `None`。
    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
        if norm == "zh-cn" || norm == "zh" || norm.starts_with("zh-") {
            Some(Self::ZhCn)
        } else if norm == "en-us" || norm == "en" || norm.starts_with("en-") {
            Some(Self::EnUs)
        } else {
            None
        }
    }

    /// 从配置项解析语言，缺失或未知值回退默认中文 `ZhCn`。
    pub fn from_setting(raw: &str) -> Self {
        Self::parse(raw).unwrap_or_default()
    }

    /// 返回切换后的另一种界面语言。
    pub const fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }

    /// 在 GPUI 全局上下文初始化语言设置。
    pub fn init(cx: &mut App, locale: Self) {
        cx.set_global(locale);
    }

    /// 读取当前全局语言（未初始化时回退 `Locale::ZhCn`）。
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// 更新当前全局语言。
    pub fn set(cx: &mut App, locale: Self) {
        cx.set_global(locale);
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Locale> for &'static str {
    fn from(locale: Locale) -> Self {
        locale.as_str()
    }
}

/// 解析 [`Locale`] 失败错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseLocaleError(pub String);

impl fmt::Display for ParseLocaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported locale: {:?}", self.0)
    }
}

impl std::error::Error for ParseLocaleError {}

impl FromStr for Locale {
    type Err = ParseLocaleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or_else(|| ParseLocaleError(s.to_string()))
    }
}

impl TryFrom<&str> for Locale {
    type Error = ParseLocaleError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::from_str(value)
    }
}

struct I18nCatalog {
    zh_cn: HashMap<String, SharedString>,
    en_us: HashMap<String, SharedString>,
}

impl I18nCatalog {
    fn from_json_strs(zh_raw: &str, en_raw: &str) -> Result<Self, String> {
        let zh_cn = parse_and_flatten(zh_raw, "zh-CN")?;
        let en_us = parse_and_flatten(en_raw, "en-US")?;
        Ok(Self { zh_cn, en_us })
    }

    fn map_for(&self, locale: Locale) -> &HashMap<String, SharedString> {
        match locale {
            Locale::ZhCn => &self.zh_cn,
            Locale::EnUs => &self.en_us,
        }
    }

    fn lookup(&self, locale: Locale, key: &str) -> Option<&SharedString> {
        if let Some(val) = self.map_for(locale).get(key) {
            return Some(val);
        }
        if locale != Locale::EnUs {
            if let Some(en_val) = self.en_us.get(key) {
                warn_missing_key(locale, key, "falling back to en-US");
                return Some(en_val);
            }
        }
        None
    }

    fn t<'a>(&'a self, locale: Locale, key: &'a str) -> &'a str {
        if let Some(val) = self.lookup(locale, key) {
            return val;
        }
        warn_missing_key(locale, key, "falling back to raw key");
        key
    }

    fn t_static(&self, locale: Locale, key: &'static str) -> SharedString {
        if let Some(val) = self.lookup(locale, key) {
            return val.clone();
        }
        warn_missing_key(locale, key, "falling back to raw key");
        SharedString::new_static(key)
    }

    fn t_args(&self, locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
        let template = if let Some(val) = self.lookup(locale, key).map(SharedString::as_str) {
            val
        } else if let Some(plural_key) = resolve_plural_key(key, args) {
            if let Some(val) = self.lookup(locale, &plural_key).map(SharedString::as_str) {
                val
            } else {
                warn_missing_key(locale, key, "falling back to raw key");
                key
            }
        } else {
            warn_missing_key(locale, key, "falling back to raw key");
            key
        };

        interpolate(template, args)
    }
}

fn warn_missing_key(locale: Locale, key: &str, action: &str) {
    #[cfg(debug_assertions)]
    log::warn!(
        target: "ui",
        "missing translation key `{key}` for locale {}; {action}",
        locale.as_str()
    );
    #[cfg(not(debug_assertions))]
    let _ = (locale, key, action);
}

fn resolve_plural_key(key: &str, args: &[(&str, &str)]) -> Option<String> {
    let (_, count_raw) = args.iter().find(|(k, _)| *k == "count")?;
    let trimmed = count_raw.trim();
    let is_one = trimmed == "1" || trimmed.parse::<i64>().is_ok_and(|n| n == 1);
    let suffix = if is_one { "_one" } else { "_other" };
    Some(format!("{key}{suffix}"))
}

fn interpolate(template: &str, args: &[(&str, &str)]) -> String {
    if args.is_empty() || !template.contains("{{") {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let placeholder = after_open[..end].trim();
            if let Some((_, val)) = args.iter().find(|(k, _)| *k == placeholder) {
                out.push_str(val);
            } else {
                out.push_str(&rest[start..start + 2 + end + 2]);
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// `serde_json` 流式种子：把嵌套 locale 对象扁平化为点分键表；叶子只允许字符串，键重复时报错。
struct FlattenSeed<'a> {
    prefix: String,
    out: &'a mut HashMap<String, SharedString>,
}

impl<'de> serde::de::DeserializeSeed<'de> for FlattenSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for FlattenSeed<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "string or object at key `{}`", self.prefix)
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<(), E> {
        if self.prefix.is_empty() {
            return Err(E::custom("root must be a JSON object"));
        }
        if self
            .out
            .insert(self.prefix.clone(), SharedString::new(v))
            .is_some()
        {
            return Err(E::custom(format!("duplicate key `{}`", self.prefix)));
        }
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            let full_key = if self.prefix.is_empty() {
                key
            } else {
                format!("{}.{key}", self.prefix)
            };
            map.next_value_seed(FlattenSeed {
                prefix: full_key,
                out: &mut *self.out,
            })?;
        }
        Ok(())
    }
}

fn parse_and_flatten(raw: &str, label: &str) -> Result<HashMap<String, SharedString>, String> {
    use serde::de::DeserializeSeed;

    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut out = HashMap::new();
    let mut de = serde_json::Deserializer::from_str(trimmed);
    FlattenSeed {
        prefix: String::new(),
        out: &mut out,
    }
    .deserialize(&mut de)
    .and_then(|()| de.end())
    .map_err(|e| format!("{label} JSON error: {e}"))?;
    Ok(out)
}

/// 按给定语言查询静态翻译文案；缺失时先回退英文再回退原 `key`。
pub fn t(locale: Locale, key: &str) -> &str {
    CATALOG.t(locale, key)
}

/// Reuse the parsed shared value (or the static missing key) without allocating per render.
pub fn t_static(locale: Locale, key: &'static str) -> SharedString {
    CATALOG.t_static(locale, key)
}

/// 按给定语言查询翻译文案并替换 `{{var}}` 占位符（支持 i18next `_one` / `_other` 复数后缀）。
pub fn t_args(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    CATALOG.t_args(locale, key, args)
}

/// 根据当前语言获取应用描述（英文环境优先非空 `description_en`，回退 `description`）。
pub fn get_app_description(summary: &AppSummary, locale: Locale) -> &str {
    get_core_description(&summary.core, locale)
}

/// [`AppCore`] 维度的双语简介选择（供 `AppSummary` 与 `AppDetail` 共用）。
pub fn get_core_description(core: &AppCore, locale: Locale) -> &str {
    if locale == Locale::EnUs {
        if let Some(desc_en) = core.description_en.as_deref() {
            if !desc_en.trim().is_empty() {
                return desc_en;
            }
        }
    }
    &core.description
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::collections::{BTreeMap, BTreeSet};

    fn dummy_summary(description: &str, description_en: Option<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: "acme/tool".to_string(),
                name: "Tool".to_string(),
                description_en: description_en.map(str::to_string),
                owner: "acme".to_string(),
                repo: "tool".to_string(),
                icon: String::new(),
                icon_bg: "#232327".to_string(),
                description: description.to_string(),
                stars: 10,
                forks: 2,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    fn find_parenthesized_interpolations(text: &str) -> Vec<&str> {
        let mut vars = Vec::new();
        for (idx, ch) in text.char_indices() {
            if ch != '(' && ch != '（' {
                continue;
            }
            let after_paren = &text[idx + ch.len_utf8()..];
            let trimmed = after_paren.trim_start();
            let Some(after_open) = trimmed.strip_prefix("{{") else {
                continue;
            };
            let Some(end_brace) = after_open.find("}}") else {
                continue;
            };
            let var_name = after_open[..end_brace].trim();
            if var_name.is_empty()
                || !var_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let after_close = after_open[end_brace + 2..].trim_start();
            if after_close.starts_with(')') || after_close.starts_with('）') {
                vars.push(var_name);
            }
        }
        vars
    }

    #[test]
    fn locales_parse_and_have_exact_key_parity() {
        let zh = parse_and_flatten(ZH_CN_RAW, "zh-CN").expect("zh-CN.json must parse");
        let en = parse_and_flatten(EN_US_RAW, "en-US").expect("en-US.json must parse");

        assert!(!zh.is_empty());
        let zh_keys: BTreeSet<&str> = zh.keys().map(String::as_str).collect();
        let en_keys: BTreeSet<&str> = en.keys().map(String::as_str).collect();

        let zh_only: Vec<&str> = zh_keys.difference(&en_keys).copied().collect();
        let en_only: Vec<&str> = en_keys.difference(&zh_keys).copied().collect();

        assert!(zh_only.is_empty(), "keys only in zh-CN.json: {zh_only:?}");
        assert!(en_only.is_empty(), "keys only in en-US.json: {en_only:?}");
    }

    #[test]
    fn locales_have_no_parenthesized_count_placeholders() {
        // 守护 docs/guides/count-display.md「禁止括号计数」。
        let non_count_whitelist: BTreeSet<&str> = ["arch"].into_iter().collect();

        for (lang, raw) in [("zh-CN", ZH_CN_RAW), ("en-US", EN_US_RAW)] {
            let flat: BTreeMap<String, SharedString> = parse_and_flatten(raw, lang)
                .expect("locale parses")
                .into_iter()
                .collect();
            let mut offenders = Vec::new();
            for (k, v) in flat {
                for var_name in find_parenthesized_interpolations(&v) {
                    if !non_count_whitelist.contains(var_name) {
                        offenders.push(format!("{k} = {v}"));
                    }
                }
            }
            assert!(
                offenders.is_empty(),
                "{lang} contains parenthesized count copy forbidden by docs/guides/count-display.md: {offenders:?}"
            );
        }
    }

    #[test]
    fn t_and_t_args_translate_and_interpolate_correctly() {
        assert_eq!(t(Locale::ZhCn, "common.save"), "保存");
        assert_eq!(t(Locale::EnUs, "common.save"), "Save");
        assert_eq!(t(Locale::ZhCn, "nav.groups.discovery"), "发现");
        assert_eq!(t(Locale::EnUs, "nav.items.home"), "Featured");

        assert_eq!(
            t_args(Locale::ZhCn, "trends.stars_gained_today", &[("count", "5")]),
            "今日 +5"
        );
        assert_eq!(
            t_args(Locale::EnUs, "trends.stars_gained_today", &[("count", "5")]),
            "+5 today"
        );

        // 单趟替换不得被参数值里的 `{{...}}` 二次展开。
        let rendered = t_args(
            Locale::EnUs,
            "settings.persist_failed",
            &[("error", "{{unexpected}}")],
        );
        assert_eq!(rendered, "Failed to save setting, reverted: {{unexpected}}");
    }

    #[test]
    fn missing_key_falls_back_to_english_then_key_and_supports_plural_suffixes() {
        let synthetic = I18nCatalog::from_json_strs(
            r#"{"only_en": {}, "items_one": "{{count}} 项", "items_other": "{{count}} 项"}"#,
            r#"{"only_en": "English Fallback", "items_one": "{{count}} item", "items_other": "{{count}} items"}"#,
        )
        .unwrap();

        let only_en = "only_en";
        let missing_key = "does.not.exist";
        let items_key = "items";
        assert_eq!(synthetic.t(Locale::ZhCn, only_en), "English Fallback");
        assert_eq!(synthetic.t(Locale::ZhCn, missing_key), missing_key);
        assert_eq!(synthetic.t(Locale::EnUs, missing_key), missing_key);

        assert_eq!(
            synthetic.t_args(Locale::EnUs, items_key, &[("count", "1")]),
            "1 item"
        );
        assert_eq!(
            synthetic.t_args(Locale::EnUs, items_key, &[("count", "3")]),
            "3 items"
        );

        let runtime_missing = ["non_existent", "runtime_key"].join(".");
        for locale in [Locale::ZhCn, Locale::EnUs] {
            let result = t(locale, &runtime_missing);
            assert_eq!(result, runtime_missing);
            assert_eq!(result.as_ptr(), runtime_missing.as_ptr());
        }
    }

    #[test]
    fn static_translation_reuses_long_text_and_the_missing_literal() {
        for locale in [Locale::ZhCn, Locale::EnUs] {
            assert_eq!(
                t_static(locale, "common.save").as_str(),
                t(locale, "common.save")
            );
        }
        let key = "settings.persist_failed";
        let first = t_static(Locale::EnUs, key);
        let second = t_static(Locale::EnUs, key);
        assert_eq!(first.as_str(), t(Locale::EnUs, key));
        assert!(first.len() > 24);
        assert_eq!(first.as_ptr(), second.as_ptr());
        let missing = "fixture.intentionally.missing.static.key";
        assert_eq!(t_static(Locale::EnUs, missing).as_ptr(), missing.as_ptr());

        let fallback = I18nCatalog::from_json_strs(
            "{}",
            r#"{"key": "An English-only translation long enough to share"}"#,
        )
        .unwrap();
        assert_eq!(
            fallback.t_static(Locale::ZhCn, "key").as_ptr(),
            fallback.t(Locale::EnUs, "key").as_ptr()
        );
    }

    #[test]
    fn json_parser_decodes_unicode_escapes_and_rejects_invalid_structures() {
        let parsed =
            parse_and_flatten(r#"{"a": {"b": "hi \u4E2D\u6587 \uD83C\uDF31"}}"#, "test").unwrap();
        assert_eq!(
            parsed.get("a.b").map(SharedString::as_str),
            Some("hi 中文 🌱")
        );

        assert!(parse_and_flatten(r#"{"a": [1, 2]}"#, "test").is_err());
        assert!(parse_and_flatten(r#"{"a": 123}"#, "test").is_err());
        assert!(parse_and_flatten(r#"{"a": "x", "a": "y"}"#, "test").is_err());
        assert!(parse_and_flatten(r#"{} trailing"#, "test").is_err());
    }

    #[test]
    fn get_app_description_prefers_english_when_locale_is_en_us() {
        let bilingual = dummy_summary("中文简介", Some("English summary"));
        assert_eq!(get_app_description(&bilingual, Locale::ZhCn), "中文简介");
        assert_eq!(
            get_app_description(&bilingual, Locale::EnUs),
            "English summary"
        );

        let blank_en = dummy_summary("中文简介", Some("   "));
        assert_eq!(get_app_description(&blank_en, Locale::EnUs), "中文简介");

        let no_en = dummy_summary("中文简介", None);
        assert_eq!(get_app_description(&no_en, Locale::EnUs), "中文简介");
    }

    #[test]
    fn locale_conversions_roundtrip() {
        assert_eq!(Locale::ZhCn.as_str(), "zh-CN");
        assert_eq!(Locale::EnUs.as_str(), "en-US");
        assert_eq!(Locale::from_str("zh-CN").unwrap(), Locale::ZhCn);
        assert_eq!(Locale::from_str("en-US").unwrap(), Locale::EnUs);
        assert_eq!(Locale::from_str("en").unwrap(), Locale::EnUs);
        assert_eq!(Locale::from_setting("unknown"), Locale::ZhCn);
        assert_eq!(Locale::ZhCn.toggle(), Locale::EnUs);
        assert_eq!(Locale::EnUs.toggle(), Locale::ZhCn);
        assert!(Locale::try_from("fr-FR").is_err());
    }

    #[gpui::test]
    fn locale_registers_as_gpui_global(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert_eq!(Locale::current(cx), Locale::ZhCn);
            Locale::init(cx, Locale::EnUs);
            assert_eq!(Locale::current(cx), Locale::EnUs);
            Locale::set(cx, Locale::ZhCn);
            assert_eq!(Locale::current(cx), Locale::ZhCn);
        });
    }

    /// 剥离 Rust 源码中的 `//` 与 `/* */` 注释（保留字符串字面量内部文本）。
    fn strip_rust_comments(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let bytes = src.as_bytes();
        let mut i = 0;
        let mut in_string = false;
        let mut escaped = false;
        let mut block_depth = 0usize;

        while i < bytes.len() {
            if block_depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    block_depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    block_depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                continue;
            }

            if in_string {
                let ch = src[i..].chars().next().unwrap();
                out.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                i += ch.len_utf8();
                continue;
            }

            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth = 1;
                i += 2;
                continue;
            }

            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            if ch == '"' {
                in_string = true;
            }
            i += ch.len_utf8();
        }
        out
    }

    /// 提取源码中所有 `t(expr, "key")` / `t_args(expr, "key", ...)` 字面量键。
    fn extract_i18n_call_keys(src: &str) -> Vec<String> {
        let stripped = strip_rust_comments(src);
        let bytes = stripped.as_bytes();
        let mut keys = Vec::new();
        let mut i = 0;
        let mut in_string = false;
        let mut escaped = false;

        while i < bytes.len() {
            if in_string {
                let ch = stripped[i..].chars().next().unwrap();
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                i += ch.len_utf8();
                continue;
            }
            if bytes[i] == b'"' {
                in_string = true;
                i += 1;
                continue;
            }

            let prev = i.checked_sub(1).and_then(|p| bytes.get(p).copied());
            let boundary_ok =
                prev.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_' && b != b'.');
            let matched_len = if boundary_ok && stripped[i..].starts_with("t_args") {
                Some(6)
            } else if boundary_ok && stripped[i..].starts_with("t_static") {
                Some("t_static".len())
            } else if boundary_ok && stripped[i..].starts_with('t') {
                Some(1)
            } else {
                None
            };

            if let Some(name_len) = matched_len {
                let after_name = &bytes[i + name_len..];
                let after_ws = after_name
                    .iter()
                    .position(|b| !b.is_ascii_whitespace())
                    .unwrap_or(after_name.len());
                let paren_pos = i + name_len + after_ws;
                if bytes.get(paren_pos) == Some(&b'(') {
                    if let Some(key) = parse_second_arg_string_literal(&stripped, paren_pos + 1) {
                        keys.push(key);
                    }
                    i = paren_pos + 1;
                    continue;
                }
            }

            let ch = stripped[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
        keys
    }

    fn parse_second_arg_string_literal(src: &str, mut pos: usize) -> Option<String> {
        let bytes = src.as_bytes();
        let mut depth = 0usize;
        let mut in_str = false;
        let mut esc = false;

        while pos < bytes.len() {
            let b = bytes[pos];
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
                pos += 1;
                continue;
            }
            match b {
                b'"' => {
                    in_str = true;
                    pos += 1;
                }
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    pos += 1;
                }
                b')' | b']' | b'}' => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                    pos += 1;
                }
                b',' if depth == 0 => {
                    pos += 1;
                    while bytes.get(pos).is_some_and(u8::is_ascii_whitespace) {
                        pos += 1;
                    }
                    if bytes.get(pos) != Some(&b'"') {
                        return None;
                    }
                    pos += 1;
                    let start = pos;
                    while pos < bytes.len() {
                        match bytes[pos] {
                            b'\\' => pos += 2,
                            b'"' => return Some(src[start..pos].to_string()),
                            _ => pos += 1,
                        }
                    }
                    return None;
                }
                _ => pos += 1,
            }
        }
        None
    }

    fn placeholders(mut text: &str) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        while let Some((_, after)) = text.split_once("{{") {
            let Some((name, rest)) = after.split_once("}}") else {
                panic!("unclosed translation placeholder: {after:?}");
            };
            assert!(!name.trim().is_empty(), "empty translation placeholder");
            names.insert(name.trim());
            text = rest;
        }
        names
    }

    #[test]
    fn shared_catalog_has_matching_placeholders_and_no_retired_leaves() {
        for (key, en) in &CATALOG.en_us {
            let zh = CATALOG.zh_cn.get(key).expect("matching zh-CN key");
            assert_eq!(placeholders(en), placeholders(zh), "{key}");
        }
        for (key, names) in [
            (
                "collection.preview.batch_install_partial",
                &["failed", "skipped", "success"][..],
            ),
            ("client_update.manual_install_deb", &["path"][..]),
            ("client_update.relaunch_failed", &["error"][..]),
            ("settings.quota_remaining", &["limit", "remaining"][..]),
        ] {
            assert_eq!(
                placeholders(&CATALOG.en_us[key]),
                names.iter().copied().collect(),
                "{key}"
            );
        }

        let old = include_str!("../../../tests/fixtures/retired-locale-keys.txt");
        for key in old.lines() {
            assert!(
                !CATALOG.zh_cn.contains_key(key),
                "retired key returned: {key}"
            );
            assert!(
                !CATALOG.en_us.contains_key(key),
                "retired key returned: {key}"
            );
        }
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(!manifest.join("locales").exists());
        assert!(!manifest.join("../tauri/src/locales").exists());
    }

    #[test]
    fn static_translation_call_keys_are_also_scanned() {
        assert_eq!(
            extract_i18n_call_keys(
                r#"t_static(locale, "nav.items.home"); t_args(locale, "settings.persist_failed", args)"#
            ),
            ["nav.items.home", "settings.persist_failed"],
        );
    }

    #[test]
    fn shared_dynamic_plural_reasons_keep_their_interpolation() {
        for (locale, expected) in [
            (
                Locale::ZhCn,
                "合集安装：成功 2 款，失败 3 款，跳过或取消 5 款",
            ),
            (
                Locale::EnUs,
                "Collection install: 2 succeeded · 3 failed · 5 skipped or cancelled",
            ),
        ] {
            let runtime_key = ["collection", "preview", "batch_install_partial"].join(".");
            let result = t_args(
                locale,
                &runtime_key,
                &[("success", "2"), ("failed", "3"), ("skipped", "5")],
            );
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn source_i18n_keys_exist_in_both_locales() {
        let mut missing = Vec::new();
        for file in crate::utils::source_scan::crate_source_files() {
            let content = file.content;
            for key in extract_i18n_call_keys(&content) {
                if !CATALOG.zh_cn.contains_key(&key) || !CATALOG.en_us.contains_key(&key) {
                    missing.push(format!("{}: `{key}`", file.rel_path));
                }
            }
        }

        assert!(
            missing.is_empty(),
            "found literal i18n keys missing from locales JSON: {missing:?}"
        );
    }
}

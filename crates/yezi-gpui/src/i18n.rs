//! 双语国际化引擎（编译期嵌入 `zh-CN.json` / `en-US.json`，支持点分键查询、`{{var}}` 插值与复数后缀）。

use gpui::{App, Global};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;
use yezi_core::models::{AppCore, AppSummary};

const ZH_CN_RAW: &str = include_str!("../locales/zh-CN.json");
const EN_US_RAW: &str = include_str!("../locales/en-US.json");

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
    zh_cn: HashMap<String, String>,
    en_us: HashMap<String, String>,
}

impl I18nCatalog {
    fn from_json_strs(zh_raw: &str, en_raw: &str) -> Result<Self, String> {
        let zh_cn = parse_and_flatten(zh_raw, "zh-CN")?;
        let en_us = parse_and_flatten(en_raw, "en-US")?;
        Ok(Self { zh_cn, en_us })
    }

    fn map_for(&self, locale: Locale) -> &HashMap<String, String> {
        match locale {
            Locale::ZhCn => &self.zh_cn,
            Locale::EnUs => &self.en_us,
        }
    }

    fn lookup(&self, locale: Locale, key: &str) -> Option<&str> {
        if let Some(val) = self.map_for(locale).get(key) {
            return Some(val.as_str());
        }
        if locale != Locale::EnUs {
            if let Some(en_val) = self.en_us.get(key) {
                warn_missing_key(locale, key, "falling back to en-US");
                return Some(en_val.as_str());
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

    fn t_args(&self, locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
        let template = if let Some(val) = self.lookup(locale, key) {
            val
        } else if let Some(plural_key) = resolve_plural_key(key, args) {
            if let Some(val) = self.lookup(locale, &plural_key) {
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
        target: "i18n",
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

/// 零外部依赖的嵌套 JSON 对象解析器，直接扁平化为点分字符串表。
struct LocaleJsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    label: &'a str,
}

impl<'a> LocaleJsonParser<'a> {
    fn new(src: &'a str, label: &'a str) -> Self {
        let trimmed = src.strip_prefix('\u{feff}').unwrap_or(src);
        Self {
            src: trimmed,
            bytes: trimmed.as_bytes(),
            pos: 0,
            label,
        }
    }

    fn err(&self, msg: &str) -> String {
        format!("{} JSON error at byte {}: {msg}", self.label, self.pos)
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), String> {
        match self.peek() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            Some(b) => Err(self.err(&format!(
                "expected '{}', found '{}'",
                expected as char, b as char
            ))),
            None => Err(self.err(&format!("expected '{}', found EOF", expected as char))),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let end = self.pos + 4;
        if end > self.bytes.len() {
            return Err(self.err("unterminated \\uXXXX escape"));
        }
        let hex = &self.src[self.pos..end];
        let code = u16::from_str_radix(hex, 16)
            .map_err(|_| self.err(&format!("invalid hex in \\u escape: {hex}")))?;
        self.pos = end;
        Ok(code)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self
                    .bytes
                    .get(self.pos)
                    .copied()
                    .ok_or_else(|| self.err("unterminated escape"))?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err(self.err("unpaired high surrogate"));
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(self.err("invalid low surrogate"));
                            }
                            let combined = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            let ch = char::from_u32(combined)
                                .ok_or_else(|| self.err("invalid Unicode scalar"))?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| self.err("invalid Unicode scalar"))?;
                            out.push(ch);
                        }
                    }
                    other => {
                        return Err(self.err(&format!("invalid escape \\{}", other as char)));
                    }
                }
            } else if b < 0x20 {
                return Err(self.err("unescaped control character in string"));
            } else {
                let ch = self.src[self.pos..].chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err(self.err("unterminated string"))
    }

    fn parse_object_into(
        &mut self,
        prefix: &str,
        out: &mut HashMap<String, String>,
    ) -> Result<(), String> {
        self.expect_byte(b'{')?;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }

        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            let full_key = if prefix.is_empty() {
                key
            } else {
                format!("{prefix}.{key}")
            };

            self.skip_ws();
            self.expect_byte(b':')?;
            self.skip_ws();

            match self.peek() {
                Some(b'{') => self.parse_object_into(&full_key, out)?,
                Some(b'"') => {
                    let val = self.parse_string()?;
                    if out.insert(full_key.clone(), val).is_some() {
                        return Err(self.err(&format!("duplicate key `{full_key}`")));
                    }
                }
                Some(other) => {
                    return Err(self.err(&format!(
                        "key `{full_key}` must be string or object, found '{}'",
                        other as char
                    )));
                }
                None => return Err(self.err("unexpected EOF in object value")),
            }

            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(other) => {
                    return Err(
                        self.err(&format!("expected ',' or '}}', found '{}'", other as char))
                    );
                }
                None => return Err(self.err("unterminated JSON object")),
            }
        }
    }
}

fn parse_and_flatten(raw: &str, label: &str) -> Result<HashMap<String, String>, String> {
    let mut parser = LocaleJsonParser::new(raw, label);
    parser.skip_ws();
    let mut out = HashMap::new();
    parser.parse_object_into("", &mut out)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(parser.err("trailing tokens after root JSON object"));
    }
    Ok(out)
}

/// 按给定语言查询静态翻译文案；缺失时先回退英文再回退原 `key`。
pub fn t(locale: Locale, key: &str) -> &str {
    CATALOG.t(locale, key)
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
    use std::fs;
    use std::path::{Path, PathBuf};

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
        // 移植自 gpui-baseline:src/components/countDisplay.test.ts（docs/count-display.md）。
        let non_count_whitelist: BTreeSet<&str> = ["arch"].into_iter().collect();

        for (lang, raw) in [("zh-CN", ZH_CN_RAW), ("en-US", EN_US_RAW)] {
            let flat: BTreeMap<String, String> = parse_and_flatten(raw, lang)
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
                "{lang} contains parenthesized count copy forbidden by docs/count-display.md: {offenders:?}"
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

        let runtime_missing = "non_existent.runtime_key";
        assert_eq!(t(Locale::ZhCn, runtime_missing), runtime_missing);
        assert_eq!(t(Locale::EnUs, runtime_missing), runtime_missing);
    }

    #[test]
    fn json_parser_decodes_unicode_escapes_and_rejects_invalid_structures() {
        let parsed =
            parse_and_flatten(r#"{"a": {"b": "hi \u4E2D\u6587 \uD83C\uDF31"}}"#, "test").unwrap();
        assert_eq!(parsed.get("a.b").map(String::as_str), Some("hi 中文 🌱"));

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

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = fs::read_dir(dir).expect("read src dir");
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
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

    #[test]
    fn source_i18n_keys_exist_in_both_locales() {
        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        assert!(!files.is_empty());

        let mut missing = Vec::new();
        for file in files {
            let content = fs::read_to_string(&file).expect("read source file");
            for key in extract_i18n_call_keys(&content) {
                if !CATALOG.zh_cn.contains_key(&key) || !CATALOG.en_us.contains_key(&key) {
                    missing.push(format!("{}: `{key}`", file.display()));
                }
            }
        }

        assert!(
            missing.is_empty(),
            "found literal i18n keys missing from locales JSON: {missing:?}"
        );
    }
}

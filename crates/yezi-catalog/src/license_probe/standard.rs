//! 与 yezi-launchpad/scripts/lib/license-fingerprint.mjs 共用标准正文快照。
use std::{collections::HashMap, sync::LazyLock};

type Matches = &'static [&'static str];
type Index = HashMap<usize, HashMap<&'static str, Vec<&'static str>>>;

static INDEX: LazyLock<Index> = LazyLock::new(|| {
    let snapshot: std::collections::BTreeMap<&str, &str> =
        serde_json::from_str(include_str!("../../../../assets/data/license-texts.json")).unwrap();
    let mut index = Index::new();
    for (id, key) in snapshot {
        let (length, digest) = key.split_once(':').unwrap();
        index
            .entry(length.parse().unwrap())
            .or_default()
            .entry(digest)
            .or_default()
            .push(id);
    }
    index
});

fn canonical(line: &str) -> String {
    let template = re!(r"(?i)^copyright (?:\(c\) )?<year> <(?:owner|copyright holders?)>\.?$");
    let attribution = re!(concat!(
        r"(?i)^(?:copyright(?: \(c\)| ©)?|©) [0-9]{4}(?:-[0-9]{4})? ",
        r"[\p{L}0-9_.@-]+(?: [\p{L}0-9_.@-]+){0,3}$"
    ));
    let restriction = re!(concat!(
        r"(?i)anthropic|claude|mitnc|闭源|专有|仅限|",
        r"\b(?:license|only|except|no|not|non|use|rights|excluded|prohibited|reserved)\b"
    ));
    if template.is_match(line) || (attribution.is_match(line) && !restriction.is_match(line)) {
        return "copyright <holder>".into();
    }
    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn lookup(text: &str, units: usize) -> Option<Matches> {
    INDEX
        .get(&units)?
        .get(crate::sha256_digest_hex(text.as_bytes()).as_str())
        .map(Vec::as_slice)
}

/// 仅在整行边界分离完整标准授权，附加条款和声明仍须单独审查。
pub(super) fn separate<'a>(lines: &'a [&'a str]) -> (Matches, &'a [&'a str]) {
    let mut text = String::new();
    let mut ranges = Vec::new();
    let mut units = 0;
    for (i, line) in lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
    {
        if !text.is_empty() {
            text.push(' ');
            units += 1;
        }
        let start = (text.len(), units);
        let value = canonical(line);
        // 上游 JavaScript 的字符串长度以 UTF-16 代码单元计。
        units += value.encode_utf16().count();
        text.push_str(&value);
        ranges.push((i, start, (text.len(), units)));
    }
    for (i, (start, offset), (end, length)) in ranges {
        if let Some(ids) = lookup(&text[start..], units - offset) {
            return (ids, &lines[..i]);
        }
        if let Some(ids) = lookup(&text[..end], length) {
            return (ids, &lines[i + 1..]);
        }
    }
    (&[], lines)
}

#[test]
fn snapshot_covers_all_standard_ids() {
    use yezi_model::license::{no_claude_id, DEFAULT_LICENSE_ALLOWLIST};
    let ids: std::collections::BTreeSet<_> = INDEX
        .values()
        .flat_map(|m| m.values().flatten().copied())
        .collect();
    let expected = DEFAULT_LICENSE_ALLOWLIST
        .iter()
        .copied()
        .filter(|id| !id.contains(' ') && no_claude_id(id).is_none())
        .collect();
    assert_eq!(ids, expected);
}

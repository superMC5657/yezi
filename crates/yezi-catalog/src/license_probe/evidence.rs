use super::{base, comparable, standard, upstream_id, Failure};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct File {
    pub id: Option<&'static str>,
    pub exact: &'static [&'static str],
    pub hints: BTreeSet<String>,
    pub grant: bool,
    pub excluded: bool,
    pub standalone: bool,
    pub verified: bool,
}

impl File {
    pub fn compatible(&self, id: &str) -> bool {
        (self.exact.is_empty() || self.exact.contains(&comparable(id)))
            && self
                .hints
                .iter()
                .all(|h| h == base(id) || h == comparable(id))
    }
}

pub(super) fn proprietary(id: &str) -> bool {
    re!(r"(?i)^(?:LicenseRef-)?(?:Proprietary|Closed[- ]Source)(?:[- ](?:Software[- ])?License)?$")
        .is_match(id)
}

/// 对全体用户拒绝授权时中止；仅约束特定对象时记录排除条款。
pub(super) fn restrictions(text: &str) -> Result<bool, Failure> {
    let text = re!(r"(?i)\bAnthropic,?[ \t]+P\.?B\.?C\b\.?").replace_all(text, "Anthropic");
    let text = re!(r"(?im)^all rights reserved\.[ \t]*").replace_all(&text, "");
    let header = re!(concat!(
        r"(?im)^(?:(?:copyright\b|©)[^\n]*|",
        r"(?:MIT|Apache|GNU|BSD|Mozilla|PostgreSQL)\b[^\n]*license)\n"
    ));
    let text = header.replace_all(&text, "$0\n");
    let mut excluded = exclusion_heading(&text);
    let text = re!(r"(?i)\n(this |the |no license |本|仅限)").replace_all(&text, "\n\n$1");
    for part in re!(r"[.!?;。！；]|\n\s*\n").split(&text) {
        let sentence = part
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let s = sentence.as_str();
        if s.is_empty() {
            continue;
        }
        if re!(r"^(?:(?:this|the) (?:software|application|program|project|app|tool|code) is |this is |this )(?:proprietary|closed[- ]source|not for commercial use)\b").is_match(s)
            || re!(r"^(?:proprietary|closed[- ]source)(?: software)?(?: license| eula)?(?:$|:| and confidential)").is_match(s)
            || re!(r"^(?:本(?:软件|应用|程序|项目)(?:为|是|属于)(?:闭源|专有软件)|(?:闭源|专有)软件许可协议|仅限(?:非商业|试用|内部))").is_match(s)
            || re!(r"^no (?:licen[cs]e|rights?|permission) (?:is|are) granted(?: to (?:anyone|anybody|the public))?$").is_match(s)
            || re!(r"^(?:(?:use|redistribution|distribution|commercial use) (?:is |are )?(?:prohibited|forbidden|not (?:allowed|permitted))|(?:this|the) (?:software|code) (?:may|must|shall) not be redistributed)\b").is_match(s)
            || re!(r"\b(?:evaluation|trial|non[- ]?commercial|internal) (?:use |purposes? )?only\b").find_iter(s)
                .any(|m| s[..m.start()].split_whitespace().next_back() != Some("not"))
            || re!(r"\b(?:solely|only) for (?:internal|non[- ]?commercial|evaluation|trial)\b").is_match(s) {
            return Err(Failure::Closed);
        }
        excluded |= re!(r"\b(?:anthropic|claude)\b").is_match(s)
            && re!(r"\b(?:prohibited|forbidden|excluded|(?:may|must|shall|does|is) not|no (?:licen[cs]e|rights?|permission))\b").is_match(s)
            && re!(r"\b(?:use|using|copy|modify|distribute|grant|granted|licen[cs]e|rights?|software|code)\b").is_match(s)
            && !re!(r"\b(?:not (?:excluded|prohibited|forbidden)|no claude exclusion applies)\b").is_match(s);
    }
    Ok(excluded)
}

pub(super) fn exclusion_heading(text: &str) -> bool {
    re!(r"(?im)^[ \t]*(?:[0-9]+\.[ \t]*)?NO[ -]CLAUDE EXCLUSION(?: AND RESERVATION OF RIGHTS)?(?:[.:]| for Anthropic\b|[ \t]*$)").is_match(text)
}

pub(super) fn mitnc_title(text: &str) -> bool {
    re!(r"(?im)^[ \t]*MIT[ \t]*\+[ \t]*NO[ -]CLAUDE License(?: \(MITNC-1\.0\))?[ \t]*$")
        .is_match(text)
}
pub(super) const BSD_GRANT: &str =
    "redistribution and use in source and binary forms, with or without modification, are permitted";
pub(super) const PERMISSION: &str = "permission is hereby granted, free of charge";

fn body_hints(body: &str, file: &mut File) {
    let hints = &mut file.hints;
    // GPL 第 13 节会引用 AGPL，版本号必须紧邻主标题。
    let gnu = re!(concat!(
        r"(?im)^GNU (Affero |Lesser |Library )?General Public License\s+",
        r"Version ([0-9])(?:\.([0-9]))?(?:[,\s]|$)"
    ));
    for cap in gnu.captures_iter(body) {
        let prefix = cap.get(1).map_or("", |k| {
            if k.as_str().starts_with(['A', 'a']) {
                "A"
            } else {
                "L"
            }
        });
        let minor = cap.get(3).map_or("0", |m| m.as_str());
        hints.insert(format!("{prefix}GPL-{}.{minor}", &cap[2]));
    }
    for cap in re!(r"(?im)^Apache License\s+Version ([0-9]\.[0-9])(?:[,\s]|$)").captures_iter(body)
    {
        hints.insert(format!("APACHE-{}", &cap[1]));
    }
    for cap in re!(r"(?im)^Mozilla Public License\s+(?:Version |v\.? ?)([0-9]\.[0-9])\b")
        .captures_iter(body)
    {
        hints.insert(format!("MPL-{}", &cap[1]));
    }
    for cap in re!(r"(?im)^BSD ([123])-Clause License$").captures_iter(body) {
        hints.insert(format!("BSD-{}-CLAUSE", &cap[1]));
    }
    if re!(r"(?im)^CC0 1\.0 Universal$").is_match(body) {
        hints.insert("CC0-1.0".into());
    }
    let prose = body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if prose.contains(BSD_GRANT) {
        hints.insert("BSD".into());
    }
    let mit = prose.contains(PERMISSION)
        && (mitnc_title(body)
            || re!(r"to deal in the (?:software|work) without restriction").is_match(&prose));
    file.grant = !file.exact.is_empty() || mit || !hints.is_empty();
    if mit || re!(r"(?im)^MIT License$").is_match(body) {
        hints.insert("MIT".into());
    }
}

fn unwrap_line(line: &str) -> &str {
    let stripped = re!(r"^(?:#{1,6}|//+|\*)[ \t]+")
        .find(line)
        .map_or(line, |m| &line[m.end()..]);
    for (open, close) in [
        ("<!--", "-->"),
        ("/*", "*/"),
        ("**", "**"),
        ("\x60", "\x60"),
    ] {
        if let Some(inner) = stripped
            .strip_prefix(open)
            .and_then(|v| v.strip_suffix(close))
        {
            return inner.trim();
        }
    }
    stripped
}

fn declarations<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let mut fence: Option<&str> = None;
    let mut example = false;
    let mut result = Vec::new();
    for &line in lines {
        if let Some(marker) = re!(r"^(?:\x60{3,}|~{3,})").find(line).map(|m| m.as_str()) {
            match fence {
                None => fence = Some(marker),
                Some(open) if marker.starts_with(open) => fence = None,
                _ => {}
            }
            example = false;
        } else if fence.is_none() && !line.is_empty() {
            if !example {
                result.push(line);
            }
            example = re!(r"(?i)^(?:(?:example|sample)(?: only)?[ :]|示例[：:])").is_match(line);
        }
    }
    result
}

pub(super) fn inspect(text: &str) -> Result<File, Failure> {
    if text.contains('\0') || re!(r"(?i)^<(?:!doctype\s+html|html\b)").is_match(text) {
        return Err(Failure::Invalid);
    }
    let lines: Vec<_> = re!(r"\r\n?|[\n\u0085\u2028\u2029]")
        .split(text)
        .map(str::trim)
        .collect();
    let (exact, rest) = standard::separate(&lines);
    let lines: Vec<_> = rest.iter().map(|s| unwrap_line(s)).collect();
    let spdx = re!(r"(?im)^SPDX-License-Identifier[ \t]*:(.*)$");
    // 示例或代码围栏不授予权限，但其中的限制仍需检查。
    let excluded = restrictions(&spdx.replace_all(&lines.join("\n"), ""))?;
    let sample = declarations(&lines).join("\n");
    let mut matches = spdx.captures_iter(&sample);
    let declaration = matches.next();
    if matches.next().is_some() {
        return Err(Failure::Conflict);
    }
    let id = declaration
        .as_ref()
        .map(|m| {
            upstream_id(m[1].trim())
                .filter(|s| !s.contains(' '))
                .ok_or(Failure::Conflict)
        })
        .transpose()?;
    let extra = rest.join("\n");
    let standalone = declaration.is_some_and(|m| extra.trim() == &m[0]);
    let mut file = File {
        exact,
        excluded,
        id,
        standalone,
        verified: standalone || (!exact.is_empty() && extra.trim().is_empty()),
        ..Default::default()
    };
    body_hints(spdx.replace_all(&sample, "").trim(), &mut file);
    Ok(file)
}

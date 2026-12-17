//! A Desktop Entry command is an argv, not a shell program. Unsupported Exec
//! features require opening the native desktop entry; never drop required args.
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) struct Entry {
    pub exe: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub name: String,
    pub desktop_file: Option<String>,
    pub try_exec: Option<String>,
}
impl Entry {
    /// Only immutable launch inputs matter; a display-name/localization change
    /// does not invalidate the selector unless it changes the actual argv.
    pub(super) fn selector(&self, logical_path: &str) -> String {
        use sha2::{Digest, Sha256};
        let bytes = serde_json::to_vec(&(logical_path, &self.args, &self.env))
            .expect("strings and their maps always serialize");
        format!("{:x}", Sha256::digest(bytes))
    }
}

fn words(s: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' => {
                let next = it.next()?;
                if !matches!(next, '"' | '\\' | '$' | '`' | ' ') {
                    return None;
                }
                word.push(next);
                started = true;
            }
            ' ' | '\t' if !quoted => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c if c.is_control() => return None,
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        out.push(word);
    }
    Some(out)
}
pub(super) fn parse(file: &str, text: &str) -> Option<Entry> {
    let parsed = yezi_scanner::linux::parse_desktop_entry_content(file, text)?;
    let mut main = false;
    let mut exec = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
        } else if main {
            if let Some(value) = line.strip_prefix("Exec=") {
                if exec.replace(value).is_some() {
                    return None;
                }
            }
        }
    }
    let tokens = words(exec?)?;
    let mut it = tokens.into_iter();
    let mut exe = it.next()?;
    let mut env = BTreeMap::new();
    if exe == "env" || exe == "/usr/bin/env" {
        loop {
            exe = it.next()?;
            let Some((k, v)) = exe.split_once('=') else {
                break;
            };
            if !matches!(
                k,
                "GDK_BACKEND" | "QT_QPA_PLATFORM" | "ELECTRON_OZONE_PLATFORM_HINT" | "LANG"
            ) {
                return None;
            }
            env.insert(k.to_owned(), v.to_owned());
        }
    }
    if exe.is_empty()
        || exe.starts_with('-')
        || exe.contains('%')
        || (exe.contains('/') && !exe.starts_with('/'))
    {
        return None;
    }
    let mut args = Vec::new();
    for v in it {
        match v.as_str() {
            "%f" | "%F" | "%u" | "%U" => (),
            "%c" => args.push(parsed.name.clone()),
            "%k" => args.push(file.to_owned()),
            "%i" => {
                if let Some(icon) = &parsed.icon {
                    args.extend(["--icon".into(), icon.clone()]);
                }
            }
            _ => {
                let mut s = String::new();
                let mut chars = v.chars();
                while let Some(c) = chars.next() {
                    if c == '%' && chars.next() != Some('%') {
                        return None;
                    }
                    s.push(c);
                }
                args.push(s);
            }
        }
    }
    Some(Entry {
        desktop_file: std::path::Path::new(file)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned),
        exe,
        args,
        env,
        name: parsed.name,
        try_exec: parsed.try_exec,
    })
}
#[test]
fn fields_and_quoted_arguments_remain_distinct() {
    let e=parse("/usr/share/applications/demo.desktop","[Desktop Entry]\nType=Application\nName=Example Editor\nExec=env QT_QPA_PLATFORM=xcb editor --mode \"two words\" %U %c 100%%").unwrap();
    assert_eq!(e.args, ["--mode", "two words", "Example Editor", "100%"]);
    assert_eq!(e.exe, "editor");
    assert_eq!(e.env["QT_QPA_PLATFORM"], "xcb");
}

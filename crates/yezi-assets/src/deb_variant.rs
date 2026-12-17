//! Filename evidence ranks candidate builds; it never substitutes for control
//! fields extracted from the downloaded archive.
#[derive(Debug, PartialEq, Eq, Default)]
pub struct DebVariant {
    pub family: String,
    pub distribution: Option<(&'static str, String)>,
    pub channel: Option<&'static str>,
}

fn distro(token: &str) -> Option<(&'static str, String)> {
    for (family, code, version) in [
        ("ubuntu", "focal", "20.04"),
        ("ubuntu", "jammy", "22.04"),
        ("ubuntu", "noble", "24.04"),
        ("debian", "bullseye", "11"),
        ("debian", "bookworm", "12"),
        ("debian", "trixie", "13"),
    ] {
        if token == code {
            return Some((family, version.into()));
        }
    }
    for family in ["ubuntu", "debian"] {
        if let Some(tail) = token.strip_prefix(family) {
            if tail.chars().all(|c| c.is_ascii_digit() || c == '.') {
                return Some((family, tail.trim_matches('.').into()));
            }
        }
    }
    None
}

impl DebVariant {
    pub fn parse(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let stem = lower.strip_suffix(".deb").unwrap_or(&lower);
        let words: Vec<_> = stem
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
            .filter(|s| !s.is_empty())
            .collect();
        let mut v = Self::default();
        let mut family_open = true;
        for (i, word) in words.iter().copied().enumerate() {
            if let Some((family, mut version)) = distro(word) {
                if version.is_empty() {
                    if let Some(next) = words.get(i + 1).filter(|n| {
                        n.as_bytes().first().is_some_and(u8::is_ascii_digit)
                            && n.len() <= 5
                            && n.chars().all(|c| c.is_ascii_digit() || c == '.')
                    }) {
                        version = (**next).to_owned();
                    }
                }
                v.distribution = Some((family, version));
                family_open = false;
                continue;
            }
            if let Some(ch) = [
                "stable", "nightly", "canary", "beta", "alpha", "dev", "preview",
            ]
            .into_iter()
            .find(|c| *c == word)
            {
                v.channel = Some(ch);
                family_open = false;
                continue;
            }
            if word
                .trim_start_matches('v')
                .starts_with(|c: char| c.is_ascii_digit())
                || matches!(
                    word,
                    "amd64" | "x86" | "x64" | "arm64" | "aarch64" | "linux" | "all"
                )
            {
                family_open = false;
            }
            if family_open {
                if !v.family.is_empty() {
                    v.family.push('-')
                }
                v.family.push_str(word);
            }
        }
        v
    }
    pub fn distribution_score(&self, wanted: Option<(&str, &str)>) -> Option<u8> {
        match (wanted, self.distribution.as_ref()) {
            (_, None) => Some(1),
            (None, Some(_)) => Some(0),
            (Some((expected, version)), Some((family, v))) if *family == expected => {
                if version.is_empty() || v.is_empty() {
                    Some(2)
                } else if version == v {
                    Some(3)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

#[test]
fn distro_versions_and_channels_are_not_app_versions() {
    let old = DebVariant::parse("WezTerm-20240203-110809-5046fc22-Ubuntu22.04.deb");
    assert_eq!(old.family, "wezterm");
    assert_eq!(old.distribution, Some(("ubuntu", "22.04".into())));
    assert_eq!(
        DebVariant::parse("wezterm_2.0_jammy_amd64.deb")
            .distribution_score(Some(("ubuntu", "22.04"))),
        Some(3)
    );
    assert_eq!(
        DebVariant::parse("wezterm_2.0_debian-12_amd64.deb")
            .distribution_score(Some(("ubuntu", "22.04"))),
        None
    );
    assert_eq!(
        DebVariant::parse("My-Editor-canary_3.1_all.deb").channel,
        Some("canary")
    );
}

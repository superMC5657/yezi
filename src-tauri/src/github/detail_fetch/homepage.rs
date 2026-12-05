/// 显式 `http(s)://` 前缀（ASCII 大小写不敏感）归一为小写协议头，其余原样保留；
/// 非 `http(s)://` 开头返回 `None`。
pub(crate) fn lowercase_http_scheme(trimmed: &str) -> Option<String> {
    for scheme in ["https://", "http://"] {
        if let Some(prefix) = trimmed.get(..scheme.len()) {
            if prefix.eq_ignore_ascii_case(scheme) {
                return Some(format!("{}{}", scheme, &trimmed[scheme.len()..]));
            }
        }
    }
    None
}

/// 合法网络主机：剥尾点后非空、不以 `.` 开头，且为含 `.` 的域名/IPv4、`localhost` 或 `[...]` IPv6。
/// 拒绝 `https://none` 这类单段占位主机。
fn is_network_host(host: &str) -> bool {
    let h = host.trim_end_matches('.');
    !h.is_empty()
        && !h.starts_with('.')
        && (h.contains('.') || h.eq_ignore_ascii_case("localhost") || h.starts_with('['))
}

/// 清洗并规范化主页 URL，拒绝占位词、非 `http(s)` 协议与内嵌凭据。
pub(crate) fn normalize_http_homepage(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    let candidate = match lowercase_http_scheme(trimmed) {
        Some(c) => c,
        None => {
            let host_end = trimmed.find(['/', '?', '#']).unwrap_or(trimmed.len());
            let host = &trimmed[..host_end];
            // `scheme:`（javascript:/mailto:/ftp:///data:）与 `git@host:` 在首个 `/` 前必含 `:` 或 `@`
            if host.contains(':') || host.contains('@') {
                return None;
            }
            if !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
                return None;
            }
            format!("https://{}", trimmed)
        }
    };
    let parsed = reqwest::Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !parsed.host_str().is_some_and(is_network_host)
    {
        return None;
    }
    Some(candidate)
}

/// 可比较主机：小写、去尾点、剥单一前导 `www.`，非默认端口拼 `:port`
///（`Url` 已把 `http:80` / `https:443` 抹平为 `None`）。
fn comparable_host(u: &reqwest::Url) -> Option<String> {
    let host = u.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    Some(match u.port() {
        Some(port) => format!("{}:{}", host, port),
        None => host,
    })
}

/// 可比较仓库路径段：百分号解码、丢空段（折叠 `//` 与尾 `/`）、末段剥 `.git`、小写。
fn comparable_repo_segments<'a>(segments: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = segments
        .filter(|s| !s.is_empty())
        .map(|s| {
            urlencoding::decode(s)
                .map(|d| d.into_owned())
                .unwrap_or_else(|_| s.to_string())
                .to_lowercase()
        })
        .collect();
    if let Some(last) = out.last_mut() {
        if let Some(stripped) = last.strip_suffix(".git") {
            *last = stripped.to_string();
        }
    }
    out
}

/// 判断主页 URL 是否指向当前仓库自身页面。
pub(crate) fn is_same_repo_homepage(
    homepage_url: &str,
    forge_host: &str,
    owner: &str,
    repo: &str,
) -> bool {
    let Ok(hp) = reqwest::Url::parse(homepage_url.trim()) else {
        return false;
    };
    let forge = forge_host.trim();
    let forge = lowercase_http_scheme(forge)
        .map(|s| {
            s.split_once("://")
                .map(|(_, rest)| rest.to_string())
                .unwrap_or(s)
        })
        .unwrap_or_else(|| forge.to_string());
    let forge = forge.trim_end_matches('/');
    let forge = if forge.is_empty() {
        "github.com"
    } else {
        forge
    };
    let Ok(repo_url) = reqwest::Url::parse(&format!("https://{}/", forge)) else {
        return false;
    };
    let (Some(hp_host), Some(repo_host)) = (comparable_host(&hp), comparable_host(&repo_url))
    else {
        return false;
    };
    if hp_host != repo_host {
        return false;
    }
    let repo_path = format!("{}/{}", owner.trim(), repo.trim());
    let want = comparable_repo_segments(repo_path.split('/'));
    if want.len() < 2 {
        return false;
    }
    let got = comparable_repo_segments(hp.path_segments().into_iter().flatten());
    got == want
}

/// 主页决议：收录库与远端各自清洗；收录库优先（合法且非仓库自链时恒取收录库，
/// 仅当收录库缺失/无效，或收录库仅为仓库自链而远端带独立官网时取远端）。
pub(crate) fn resolve_homepage(
    remote: Option<&str>,
    curated: Option<&str>,
    forge_host: &str,
    owner: &str,
    repo: &str,
) -> Option<String> {
    let remote = remote.and_then(normalize_http_homepage);
    let curated = curated.and_then(normalize_http_homepage);
    match (curated, remote) {
        (Some(c), Some(r))
            if is_same_repo_homepage(&c, forge_host, owner, repo)
                && !is_same_repo_homepage(&r, forge_host, owner, repo) =>
        {
            Some(r)
        }
        (c, r) => c.or(r),
    }
}

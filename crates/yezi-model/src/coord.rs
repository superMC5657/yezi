//! Canonical App Id 解析与归一化。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeType {
    GitHub,
    Codeberg,
    Gitea,
    GitLab,
}

impl ForgeType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Codeberg => "codeberg",
            Self::Gitea => "gitea",
            Self::GitLab => "gitlab",
        }
    }

    pub fn default_host(&self) -> &'static str {
        match self {
            Self::GitHub => "github.com",
            Self::Codeberg => "codeberg.org",
            Self::Gitea => "gitea.com",
            Self::GitLab => "gitlab.com",
        }
    }

    /// 宿主精确或白名单子域匹配（大小写不敏感）：`github.com` 命中
    /// `api.github.com` / `github.com:443`，不命中 `xx-github.com` / `github.com.evil.com`
    /// 以及携带 `@` userinfo 或非法主机字符的伪造串。
    pub fn matches_host(&self, host: &str) -> bool {
        let Some(host) = parse_valid_hostname(host) else {
            return false;
        };
        let domain = self.default_host();
        host == domain || host.ends_with(&format!(".{domain}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniversalRepoCoord {
    pub forge: ForgeType,
    pub host: String,
    pub owner: String,
    pub repo: String,
}

// 数据仓按主机名中的 gitlab 识别实例。intranet 还兼容已有的内网短标识。
fn gitlab_instance(hostname: &str) -> bool {
    hostname == "intranet" || hostname.contains("gitlab")
}

fn gitlab_host_prefix(first: &str) -> bool {
    first.contains(['.', ':'])
        || first.eq_ignore_ascii_case("gitlab")
        || first.eq_ignore_ascii_case("intranet")
}

impl UniversalRepoCoord {
    /// 无法从名字推断平台的单标签 GitLab 使用显式尾点。请求 API 时仍使用原主机。
    pub fn project_url(&self) -> String {
        let marker = if self.forge == ForgeType::GitLab
            && !self.host.contains(['.', ':'])
            && !gitlab_instance(&self.host.to_ascii_lowercase())
        {
            "."
        } else {
            ""
        };
        format!("https://{}{marker}/{}/{}", self.host, self.owner, self.repo)
    }

    pub fn to_app_id(&self) -> String {
        let ambiguous_group = self.forge == ForgeType::GitLab
            && self
                .owner
                .split_once('/')
                .is_some_and(|(first, _)| gitlab_host_prefix(first));
        if self.forge == ForgeType::GitHub && self.host == "github.com" {
            format!("{}/{}", self.owner, self.repo)
        } else if self.host == self.forge.default_host() && !ambiguous_group {
            format!("{}:{}/{}", self.forge.as_str(), self.owner, self.repo)
        } else if self.forge == ForgeType::GitLab && !gitlab_host_prefix(&self.host) {
            // 已知坐标中的任意单标签主机用尾点显式标记，避免与公开子组共用键。
            format!("gitlab:{}./{}/{}", self.host, self.owner, self.repo)
        } else {
            format!(
                "{}:{}/{}/{}",
                self.forge.as_str(),
                self.host,
                self.owner,
                self.repo
            )
        }
    }
}

/// 将入站应用标识归一化为 canonical 形态，无法解析返回 `None`。
pub fn canonical_app_id(input: &str) -> Option<String> {
    if input.chars().any(char::is_control) {
        return None;
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    RepositoryUrlParser::parse(trimmed).map(|coord| coord.to_app_id().to_lowercase())
}

/// 由 `(owner, repo)` 生成 canonical 应用标识，不可解析时回退小写拼接。
pub fn canonical_app_id_from_parts(owner: &str, repo: &str) -> String {
    let raw = format!("{}/{}", owner.trim(), repo.trim());
    canonical_app_id(&raw).unwrap_or_else(|| raw.to_lowercase())
}

/// 容错归一化入站键，不可解析时回退 `trim().to_lowercase()`。
pub fn canonical_lookup_id(raw: &str) -> String {
    let trimmed = raw.trim();
    canonical_app_id(trimmed).unwrap_or_else(|| trimmed.to_lowercase())
}

/// Identify a repository-scoped conditional-cache key. Account, search, raw-content
/// and unrecognised API paths have no repository association.
pub fn repo_id_from_api_endpoint(endpoint: &str) -> Option<String> {
    let (scheme, rest) = endpoint.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") || endpoint.chars().any(char::is_control) {
        return None;
    }
    let path = rest.split(['?', '#']).next()?;
    let (authority, path) = path.split_once('/')?;
    if !valid_host_segment(authority) {
        return None;
    }
    let host = normalize_url_host(authority, true);
    let (forge, host, owner, repo) = if host == "api.github.com" {
        let (prefix, path) = path.split_once('/')?;
        if !prefix.eq_ignore_ascii_case("repos") {
            return None;
        }
        let mut parts = path.split('/');
        (
            ForgeType::GitHub,
            "github.com",
            urlencoding::decode(parts.next()?).ok()?,
            urlencoding::decode(parts.next()?).ok()?,
        )
    } else if let Some(path) = path.strip_prefix("api/v1/repos/") {
        let mut parts = path.split('/');
        let forge = if ForgeType::Codeberg.matches_host(&host) {
            ForgeType::Codeberg
        } else {
            ForgeType::Gitea
        };
        (
            forge,
            host.as_str(),
            urlencoding::decode(parts.next()?).ok()?,
            urlencoding::decode(parts.next()?).ok()?,
        )
    } else {
        let project = path.strip_prefix("api/v4/projects/")?.split('/').next()?;
        let decoded = urlencoding::decode(project).ok()?;
        let (owner, repo) = decoded.rsplit_once('/')?;
        return checked_coord(ForgeType::GitLab, &host, owner, repo)
            .and_then(|coord| canonical_app_id(&coord.to_app_id()));
    };
    checked_coord(forge, host, &owner, &repo).and_then(|coord| canonical_app_id(&coord.to_app_id()))
}

pub struct RepositoryUrlParser;

/// 校验主机名（可选 `:port` 与单个尾部 FQDN 点），拒绝 `@` userinfo、控制/空白字符、
/// 路径/查询分隔符、非法端口及不合规域名标签；返回小写无端口无尾点的主机名。
fn parse_valid_hostname(raw: &str) -> Option<String> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains(['@', '/', '\\', '?', '#'])
        || trimmed.chars().any(char::is_whitespace)
    {
        return None;
    }
    let host_part = match trimmed.split_once(':') {
        Some((h, port)) => {
            if port.is_empty()
                || !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u16>().ok().filter(|&p| p > 0).is_none()
            {
                return None;
            }
            h
        }
        None => trimmed,
    };
    // 仅剥除单个 FQDN 尾点，避免 `github.com..` 被静默放行。
    let host = host_part.strip_suffix('.').unwrap_or(host_part);
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
    }
    Some(host.to_ascii_lowercase())
}

/// host 段校验（注入面收口）：拒绝空值、首尾空白、`@` userinfo、控制字符、
/// 路径/查询分隔符及非法主机名/端口，放行自建实例的合法 `:port`。
fn valid_host_segment(s: &str) -> bool {
    !s.is_empty() && s == s.trim() && parse_valid_hostname(s).is_some()
}

/// owner/repo 段校验：拒绝空值、`.`/`..` 路径穿越段、控制/空白字符以及 URL 注入分隔符。
pub fn is_valid_repo_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.contains(['?', '#', '/', '\\', ':', '@', '%'])
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn repo_name(segment: &str) -> &str {
    let raw = segment.trim().split(['?', '#']).next().unwrap_or_default();
    raw.split_at_checked(raw.len().saturating_sub(4))
        .filter(|(_, suffix)| suffix.eq_ignore_ascii_case(".git"))
        .map_or(raw, |(name, _)| name)
}

/// 解析出口唯一构造点：四条解析分支经此校验收敛，脏段一律 `None`。
fn checked_coord(
    forge: ForgeType,
    host: &str,
    owner: &str,
    repo: &str,
) -> Option<UniversalRepoCoord> {
    let valid_owner = if forge == ForgeType::GitLab {
        !repo.starts_with('.')
            && owner
                .split('/')
                .all(|group| !group.starts_with('.') && is_valid_repo_segment(group))
    } else {
        is_valid_repo_segment(owner)
    };
    if !valid_host_segment(host) || !valid_owner || !is_valid_repo_segment(repo) {
        return None;
    }
    Some(UniversalRepoCoord {
        forge,
        host: host.to_ascii_lowercase(),
        owner: owner.to_string(),
        repo: repo.to_string(),
    })
}

fn gitlab_project(host: &str, path: &str) -> Option<UniversalRepoCoord> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let (owner, repo) = path.rsplit_once('/')?;
    checked_coord(ForgeType::GitLab, host, owner, repo_name(repo))
}

/// Web URL 的 host 归一：小写、去单个尾部 FQDN 点、去默认端口（https 443 / http 80）。
/// 非标端口保留，自建实例 API 仍需带端口访问；canonical 键因此与无端口写法同值。
fn normalize_url_host(raw: &str, is_https: bool) -> String {
    let host = raw.trim().to_lowercase();
    let default_port = if is_https { "443" } else { "80" };
    let host = match host.rsplit_once(':') {
        Some((head, port)) if port == default_port => head.to_string(),
        _ => host,
    };
    if let Some(stripped) = host.strip_suffix('.') {
        if !stripped.ends_with('.') {
            return stripped.to_string();
        }
    }
    host
}

impl RepositoryUrlParser {
    pub fn parse(input: &str) -> Option<UniversalRepoCoord> {
        if input.chars().any(char::is_control) {
            return None;
        }
        let s = input.trim();
        if s.is_empty() {
            return None;
        }

        // 1. 解析完整的 Web URL (例如 https://codeberg.org/FreeTube/FreeTube)
        if let Some(rest) = s
            .strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
        {
            let mut parts = rest.split('/').filter(|p| !p.is_empty());
            if let (Some(host), Some(owner), Some(repo)) =
                (parts.next(), parts.next(), parts.next())
            {
                let explicit_gitlab = host
                    .strip_suffix('.')
                    .is_some_and(|name| !name.contains(['.', ':']));
                let host = normalize_url_host(host, s.starts_with("https://"));
                let forge = if ForgeType::GitHub.matches_host(&host) {
                    ForgeType::GitHub
                } else if ForgeType::Codeberg.matches_host(&host) {
                    ForgeType::Codeberg
                } else if explicit_gitlab || gitlab_instance(&parse_valid_hostname(&host)?) {
                    let (_, path) = rest.split_once('/')?;
                    let path = path.split(['?', '#']).next()?;
                    return gitlab_project(&host, path.split("/-/").next()?);
                } else {
                    // 自建域名默认遵循 Gitea / Forgejo REST API 体系
                    ForgeType::Gitea
                };

                return checked_coord(forge, &host, owner.trim(), repo_name(repo));
            }
        }

        // 2. 解析前缀短语法 (例如 codeberg:FreeTube/FreeTube 或 gitea:git.example.com/owner/repo)
        if let Some((prefix, rest)) = s.split_once(':') {
            let forge_opt = match prefix.to_lowercase().as_str() {
                "codeberg" | "cb" => Some(ForgeType::Codeberg),
                "github" | "gh" => Some(ForgeType::GitHub),
                "gitea" | "gt" => Some(ForgeType::Gitea),
                "gitlab" | "gl" => Some(ForgeType::GitLab),
                _ => None,
            };

            if let Some(forge) = forge_opt {
                if forge == ForgeType::GitLab {
                    let (first, tail) = rest.split_once('/')?;
                    return if gitlab_host_prefix(first) && tail.trim_end_matches('/').contains('/')
                    {
                        let host = first
                            .strip_suffix('.')
                            .filter(|h| !h.contains(['.', ':']))
                            .unwrap_or(first);
                        gitlab_project(host, tail)
                    } else {
                        gitlab_project(forge.default_host(), rest)
                    };
                }
                let mut parts = rest.split('/').filter(|p| !p.is_empty());
                let first = parts.next()?.trim();
                let second = parts.next()?;
                return match (parts.next(), parts.next()) {
                    (None, _) => {
                        checked_coord(forge, forge.default_host(), first, repo_name(second))
                    }
                    (Some(repo), None) => {
                        checked_coord(forge, first, second.trim(), repo_name(repo))
                    }
                    _ => None,
                };
            }
        }

        // 3. 经典 owner/repo 形式（默认作为 GitHub 仓库处理）
        if s.contains('/') && !s.contains([' ', ':']) {
            let mut parts = s.split('/').filter(|p| !p.is_empty());
            let owner = parts.next()?.trim();
            let repo = repo_name(parts.next()?);
            if parts.next().is_none() {
                return checked_coord(ForgeType::GitHub, "github.com", owner, repo);
            }
        }

        None
    }
}

/// 图标查询使用的最小仓库坐标对，大小写归一化经 [`RepoRef::lowercased`] 完成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub owner: String,
    pub repo: String,
}

impl RepoRef {
    pub fn new(owner: &str, repo: &str) -> Self {
        Self {
            owner: owner.trim().to_string(),
            repo: repo.trim().to_string(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.owner.is_empty() || self.repo.is_empty()
    }

    /// 唯一的大小写归一落点：`repo_lookup_keys` 内不手写 `to_lowercase`。
    pub fn lowercased(&self) -> Self {
        Self {
            owner: self.owner.to_lowercase(),
            repo: self.repo.to_lowercase(),
        }
    }
}

/// `app_id` 维度候选键（顺序即查询顺序，去重）：原值 → `canonical_app_id` → 小写。
pub fn app_id_lookup_keys(app_id: &str) -> Vec<String> {
    let clean_id = app_id.trim();
    if clean_id.is_empty() {
        return Vec::new();
    }
    let mut keys = vec![clean_id.to_string()];
    if let Some(canon) = canonical_app_id(clean_id) {
        if !keys.contains(&canon) {
            keys.push(canon);
        }
    }
    let lower = clean_id.to_lowercase();
    if !keys.contains(&lower) {
        keys.push(lower);
    }
    keys
}

/// `owner/repo` 维度候选键（顺序即查询顺序，去重）：解析器推导原值 → 其小写。
/// 解析器推导为唯一真相源（上游已有 `canonical_app_id` 守卫）。
pub fn repo_lookup_keys(app_id: &str, fallback: &RepoRef) -> Vec<RepoRef> {
    let clean_id = app_id.trim();
    let eff = match RepositoryUrlParser::parse(clean_id) {
        Some(coord) if !coord.owner.is_empty() && !coord.repo.is_empty() => {
            RepoRef::new(&coord.owner, &coord.repo)
        }
        _ => fallback.clone(),
    };
    let mut keys = Vec::new();
    let push_unique = |r: RepoRef, keys: &mut Vec<RepoRef>| {
        if !r.is_empty() && !keys.contains(&r) {
            keys.push(r);
        }
    };
    push_unique(eff.clone(), &mut keys);
    push_unique(eff.lowercased(), &mut keys);
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_app_id_from_parts_is_total_and_canonical() {
        // 常规坐标：解析分支。
        assert_eq!(
            canonical_app_id_from_parts("rustdesk", "rustdesk"),
            "rustdesk/rustdesk"
        );
        assert_eq!(
            canonical_app_id_from_parts("SuperMC5657", "YeZi"),
            "supermc5657/yezi"
        );
        // 前后空白被归一（DB/事件键全同）。
        assert_eq!(canonical_app_id_from_parts("  O  ", "  R  "), "o/r");
        // 不可解析回退小写拼接（total 永不失败）。
        assert_eq!(canonical_app_id_from_parts("", ""), "/");
        assert_eq!(canonical_app_id_from_parts("o", "r r"), "o/r r");
    }

    #[test]
    fn test_canonical_app_id_and_parts_identical() {
        let joined = canonical_app_id_from_parts("SuperMC5657", "YeZi");
        assert_eq!(
            canonical_app_id("SuperMC5657/YeZi").as_deref(),
            Some(joined.as_str())
        );
    }

    #[test]
    fn test_canonical_lookup_id_parse_or_lowercase_fallback() {
        assert_eq!(
            canonical_lookup_id("RustDesk/RustDesk"),
            "rustdesk/rustdesk"
        );
        assert_eq!(
            canonical_lookup_id("https://github.com/RustDesk/RustDesk"),
            "rustdesk/rustdesk"
        );
        assert_eq!(
            canonical_lookup_id("codeberg:FreeTubeApp/FreeTube"),
            "codeberg:freetubeapp/freetube"
        );
        // 不可解析回退小写（深链解析层不断路由；执行层 `require_app_id` 再拒绝）。
        assert_eq!(canonical_lookup_id("rustdesk"), "rustdesk");
        assert_eq!(canonical_lookup_id("  "), "");
    }

    #[test]
    fn test_f07_rejects_userinfo_invalid_hosts_and_dot_control_segments() {
        // matches_host 拒绝 @ userinfo、空标签、非法字符与异常端口
        for bad_host in [
            "evil@.github.com",
            "user:pass@github.com",
            ".github.com",
            "github.com..",
            "bad host.github.com",
            "foo/bar.github.com",
            "foo\\bar.github.com",
            "github.com:0",
            "github.com:abc",
            "github.com:443:80",
            "github.com\n",
            "github.com\x00",
        ] {
            assert!(
                !ForgeType::GitHub.matches_host(bad_host),
                "matches_host must reject {bad_host:?}"
            );
        }

        // RepositoryUrlParser / canonical_app_id 拒绝 @ userinfo 主机、`.`/`..` 与控制字符段
        for bad_input in [
            "gitea:attacker@internal:8080/o/r",
            "https://evil@.github.com/o/r",
            "https://user:pass@github.com/o/r",
            "https://github.com../o/r",
            "../..",
            "./foo",
            "foo/.",
            "foo/..",
            "https://github.com/../user",
            "https://github.com/o/..",
            "github:../emails",
            "codeberg:./repo",
            "o\x00/r",
            "o/r\x07",
            "o/r\n",
            "o@x/r",
            "o/r%2f",
        ] {
            assert!(
                RepositoryUrlParser::parse(bad_input).is_none(),
                "parse must reject {bad_input:?}"
            );
            assert!(
                canonical_app_id(bad_input).is_none(),
                "canonical_app_id must reject {bad_input:?}"
            );
        }

        // 含合法点号与下划线的仓库名仍正常通过
        assert_eq!(
            canonical_app_id("mozilla/pdf.js").as_deref(),
            Some("mozilla/pdf.js")
        );
        assert_eq!(
            canonical_app_id("my_org/my_repo.v2").as_deref(),
            Some("my_org/my_repo.v2")
        );
    }
}

use super::models::TrendRepoItem;
use crate::github::readme_document::unescape_basic_html_entities;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

static ARTICLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<article\b[^>]*class="[^"]*Box-row[^"]*"[^>]*>(.*?)</article>"#)
        .expect("valid article regex")
});
static HREF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*\bhref="(/[^"]+)"[^>]*>"#).expect("valid href regex")
});
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("valid tag regex"));
static GAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([\d,]+)\s+stars?\s+(today|this\s+week|this\s+month)")
        .expect("valid gain regex")
});
static STARGAZERS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)href="[^"]*/stargazers"[^>]*>(.*?)</a>"#).expect("valid stargazers regex")
});
static FORKS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)href="[^"]*/forks"[^>]*>(.*?)</a>"#).expect("valid forks regex")
});
static DESC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").expect("valid desc regex"));
static LANGUAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)itemprop="programmingLanguage"[^>]*>(.*?)</span>"#)
        .expect("valid language regex")
});
static COMPACT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^([\d.]+)\s*([km]?)$").expect("valid compact regex"));

fn is_valid_seg(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn is_reserved_route(first_lower: &str) -> bool {
    matches!(
        first_lower,
        "sponsors"
            | "topics"
            | "settings"
            | "marketplace"
            | "explore"
            | "collections"
            | "events"
            | "notifications"
    )
}

fn strip_html_tags(html: &str) -> String {
    let without_tags = TAG_RE.replace_all(html, " ");
    without_tags
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 解析紧凑数字：`"1,234"` / `"12.3k"` / `"1.2M"` / `"56"`；非法返回 `None`。
pub fn parse_compact_number(raw: &str) -> Option<u64> {
    let t = raw.trim().replace(',', "");
    let cap = COMPACT_RE.captures(&t)?;
    let n: f64 = cap.get(1)?.as_str().parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let mult = match cap.get(2).map(|m| m.as_str()).unwrap_or("") {
        "k" | "K" => 1_000.0,
        "m" | "M" => 1_000_000.0,
        _ => 1.0,
    };
    let val = (n * mult).round();
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    Some(val as u64)
}

/// 解析 GitHub `owner/repo` 坐标并经 `canonical_app_id` 归一化为小写 `owner/repo`，拒绝多 Forge 前缀与非法标识。
pub(crate) fn canonical_github_trend_coord(raw: &str) -> Option<(String, String, String)> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.contains(':') {
        return None;
    }
    let (raw_owner, raw_repo) = trimmed.split_once('/')?;
    let candidate = format!("{}/{}", raw_owner.trim(), raw_repo.trim());
    let id = crate::forge::canonical_app_id(&candidate)?;
    if id.contains(':') {
        return None;
    }
    let (owner, repo) = id.split_once('/')?;
    Some((id.clone(), owner.to_string(), repo.to_string()))
}

fn map_trending_article(article_html: &str) -> Option<TrendRepoItem> {
    let mut owner = String::new();
    let mut repo = String::new();
    for cap in HREF_RE.captures_iter(article_html) {
        let raw_href = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let path = raw_href
            .split('?')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("");
        let segs: Vec<&str> = path
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if segs.len() == 2 && is_valid_seg(segs[0]) && is_valid_seg(segs[1]) {
            if is_reserved_route(&segs[0].to_ascii_lowercase()) {
                continue;
            }
            owner = segs[0].to_string();
            repo = segs[1].to_string();
            break;
        }
    }
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    let full_name = format!("{}/{}", owner, repo);
    let (id, _, _) = canonical_github_trend_coord(&full_name)?;
    let text = strip_html_tags(article_html);
    let stars_gained = GAIN_RE
        .captures(&text)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().replace(',', "").parse::<u64>().ok());
    let stars = STARGAZERS_RE
        .captures(article_html)
        .and_then(|c| c.get(1))
        .and_then(|m| parse_compact_number(&strip_html_tags(m.as_str())))
        .unwrap_or(0);
    let forks = FORKS_RE
        .captures(article_html)
        .and_then(|c| c.get(1))
        .and_then(|m| parse_compact_number(&strip_html_tags(m.as_str())));
    let description = DESC_RE
        .captures(article_html)
        .and_then(|c| c.get(1))
        .map(|m| unescape_basic_html_entities(&strip_html_tags(m.as_str())))
        .filter(|s| !s.is_empty());

    Some(TrendRepoItem {
        id,
        name: full_name.clone(),
        owner,
        repo,
        stars,
        stars_gained,
        forks,
        description,
        url: Some(format!("https://github.com/{}", full_name)),
        language: LANGUAGE_RE
            .captures(article_html)
            .and_then(|c| c.get(1))
            .map(|m| strip_html_tags(m.as_str()))
            .filter(|s| !s.is_empty()),
    })
}

/// 解析 GitHub Trending 页面全部 `article.Box-row` 并按小写 canonical `id` 去重。
pub fn parse_trending_html(html: &str) -> Vec<TrendRepoItem> {
    let mut repos = Vec::new();
    let mut seen = HashSet::new();
    for cap in ARTICLE_RE.captures_iter(html) {
        let Some(inner) = cap.get(1) else {
            continue;
        };
        let Some(item) = map_trending_article(inner.as_str()) else {
            continue;
        };
        if seen.insert(item.id.clone()) {
            repos.push(item);
        }
    }
    repos
}

fn value_as_u64(v: Option<&serde_json::Value>) -> Option<u64> {
    let v = v?;
    match v {
        serde_json::Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Some(u)
            } else {
                let f = n.as_f64()?;
                if f.is_finite() && f >= 0.0 {
                    Some(f.round() as u64)
                } else {
                    None
                }
            }
        }
        serde_json::Value::String(s) => {
            let cleaned = s.trim().replace(',', "");
            if cleaned.is_empty() {
                return None;
            }
            if let Ok(u) = cleaned.parse::<u64>() {
                Some(u)
            } else if let Ok(f) = cleaned.parse::<f64>() {
                if f.is_finite() && f >= 0.0 {
                    Some(f.round() as u64)
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn value_as_nonempty_string(v: Option<&serde_json::Value>) -> Option<String> {
    let v = v?;
    let s = match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => return None,
        other => other.to_string(),
    };
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

pub fn parse_doforce_json(text: &str) -> Result<Vec<TrendRepoItem>, String> {
    let val: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("trends: invalid doforce json: {}", e))?;
    let items = if let Some(arr) = val.as_array() {
        arr
    } else if let Some(arr) = val
        .get("items")
        .or_else(|| val.get("data"))
        .or_else(|| val.get("repos"))
        .and_then(|v| v.as_array())
    {
        arr
    } else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for item in items {
        let raw_repo = item
            .get("repo")
            .or_else(|| item.get("full_name"))
            .or_else(|| item.get("fullName"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .trim_start_matches('/');
        let Some((id, _, _)) = canonical_github_trend_coord(raw_repo) else {
            continue;
        };
        let Some((raw_owner, raw_name)) = raw_repo.split_once('/') else {
            continue;
        };
        let owner = raw_owner.trim();
        let repo = raw_name.trim();
        let display_name = format!("{}/{}", owner, repo);
        let stars = value_as_u64(item.get("stars")).unwrap_or(0);
        let stars_gained = value_as_u64(item.get("change"));
        let forks = value_as_u64(item.get("forks"));
        let description =
            value_as_nonempty_string(item.get("desc").or_else(|| item.get("description")));
        out.push(TrendRepoItem {
            id,
            name: display_name.clone(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            stars,
            stars_gained,
            forks,
            description,
            url: Some(format!("https://github.com/{}", display_name)),
            language: value_as_nonempty_string(item.get("lang").or_else(|| item.get("language"))),
        });
    }
    Ok(out)
}

pub fn parse_github_search_json(text: &str) -> Result<Vec<TrendRepoItem>, String> {
    let val: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("trends: invalid search json: {}", e))?;
    let Some(items) = val.get("items").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    Ok(github_search_rows(items.iter()))
}

pub(super) fn github_search_rows<'a>(
    items: impl IntoIterator<Item = &'a serde_json::Value>,
) -> Vec<TrendRepoItem> {
    let mut out = Vec::new();
    for item in items {
        if item.get("private").and_then(|v| v.as_bool()) == Some(true)
            || item.get("visibility").and_then(|v| v.as_str()) == Some("private")
        {
            continue;
        }
        let full_name = item
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let Some((id, _, _)) = canonical_github_trend_coord(full_name) else {
            continue;
        };
        let Some((raw_owner, raw_repo)) = full_name.split_once('/') else {
            continue;
        };
        let owner = raw_owner.trim();
        let repo = raw_repo.trim();
        let stars = value_as_u64(item.get("stargazers_count")).unwrap_or(0);
        let forks = value_as_u64(item.get("forks_count"));
        let description = value_as_nonempty_string(item.get("description"));
        let url = value_as_nonempty_string(item.get("html_url"))
            .unwrap_or_else(|| format!("https://github.com/{}", full_name));
        out.push(TrendRepoItem {
            id,
            name: full_name.to_string(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            stars,
            stars_gained: None,
            forks,
            description,
            url: Some(url),
            language: value_as_nonempty_string(item.get("language")),
        });
    }
    out
}

/// 按 `stars_gained` 降序（`None` 沉底，tie 按 `id` 升序）。
pub fn sort_rising(repos: &mut [TrendRepoItem]) {
    repos.sort_by(|a, b| match (a.stars_gained, b.stars_gained) {
        (None, None) => a.id.cmp(&b.id),
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(ag), Some(bg)) => bg.cmp(&ag).then_with(|| a.id.cmp(&b.id)),
    });
}

/// healthy 榜代理分：`forks.unwrap_or(0) + stars_gained.unwrap_or(0)`。
pub fn healthy_score(repo: &TrendRepoItem) -> u64 {
    repo.forks
        .unwrap_or(0)
        .saturating_add(repo.stars_gained.unwrap_or(0))
}

/// 按 healthy 代理分降序（tie 按 `id` 升序）。
pub fn sort_healthy(repos: &mut [TrendRepoItem]) {
    repos.sort_by(|a, b| {
        healthy_score(b)
            .cmp(&healthy_score(a))
            .then_with(|| a.id.cmp(&b.id))
    });
}

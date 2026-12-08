//! 开发者主页纯领域模型（对标 `gpui-baseline:src/components/DeveloperProfileModal/developerProfileModel.ts`）。

use crate::i18n::{t, t_args, Locale};
use gpui::Hsla;
use std::collections::HashMap;
use yezi_core::models::{DeveloperRepoItem, GitHubAccountType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeveloperRepoSort {
    #[default]
    Updated,
    Stars,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LanguageSegment {
    pub language: Option<String>,
    pub count: usize,
    pub percent: usize,
    pub color: Option<Hsla>,
    pub is_other: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PartitionedRepos {
    pub cataloged: Vec<DeveloperRepoItem>,
    pub others: Vec<DeveloperRepoItem>,
}

#[derive(Debug, Clone, Default)]
pub struct OtherReposFilterOptions {
    pub sort_by: DeveloperRepoSort,
    pub query: String,
    pub language_filter: Option<String>,
    pub include_forks: bool,
    /// 排除已归档（`is_archived`）仓库。
    pub exclude_archived: bool,
}

/// D4 允许的低饱和 GitHub 语言色映射（与 `developerProfileModel.ts` 一致）。
pub fn language_color(language: Option<&str>) -> Option<Hsla> {
    let key = language?.trim().to_ascii_lowercase();
    let hex: u32 = match key.as_str() {
        "rust" => 0xce6b43,
        "typescript" => 0x3178c6,
        "javascript" => 0xd6ba32,
        "go" => 0x00add8,
        "python" => 0x4b8bbe,
        "c" => 0x778899,
        "c++" => 0xc05c7e,
        "c#" => 0x4b9b4b,
        "java" => 0xb07219,
        "kotlin" => 0x8b6cd9,
        "swift" => 0xe06444,
        "dart" => 0x2bb0b0,
        "shell" | "bash" => 0x6fa85b,
        "powershell" => 0x4674b8,
        "vue" => 0x41b883,
        "svelte" => 0xde5733,
        "html" => 0xc85a3c,
        "css" => 0x66539e,
        "ruby" => 0xa83c3c,
        "php" => 0x6874a8,
        "zig" => 0xd49a3a,
        "lua" => 0x4a5aa8,
        "nix" => 0x6c8ec4,
        "elixir" => 0x7f5ca8,
        "haskell" => 0x6f5ca0,
        _ => return None,
    };
    Some(gpui::rgb(hex).into())
}

/// 拆分仓库为「已收录应用（按 Star 降序、名称升序）」与「其他公开仓库」。
pub fn partition_developer_repos(repos: &[DeveloperRepoItem]) -> PartitionedRepos {
    let mut cataloged = Vec::new();
    let mut others = Vec::new();
    for repo in repos {
        if repo.in_catalog {
            cataloged.push(repo.clone());
        } else {
            others.push(repo.clone());
        }
    }
    cataloged.sort_by(|a, b| b.stars.cmp(&a.stars).then_with(|| a.name.cmp(&b.name)));
    PartitionedRepos { cataloged, others }
}

/// 极简 ISO-8601 UTC 时间戳解析为 epoch 天数/秒数（不引入额外依赖）。
pub fn parse_iso_epoch_secs(iso: Option<&str>) -> i64 {
    let Some(raw) = iso.map(str::trim).filter(|s| s.len() >= 10) else {
        return 0;
    };
    let Ok(year) = raw[0..4].parse::<i64>() else {
        return 0;
    };
    let Ok(month) = raw[5..7].parse::<i64>() else {
        return 0;
    };
    let Ok(day) = raw[8..10].parse::<i64>() else {
        return 0;
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return 0;
    }
    let (h, m, s) = if raw.len() >= 19 {
        (
            raw[11..13].parse::<i64>().unwrap_or(0),
            raw[14..16].parse::<i64>().unwrap_or(0),
            raw[17..19].parse::<i64>().unwrap_or(0),
        )
    } else {
        (0, 0, 0)
    };
    let days = days_from_civil(year, month, day);
    days * 86_400 + h * 3600 + m * 60 + s
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 按关键词、语言、Fork 开关与排序方式筛选其他公开仓库。
pub fn filter_and_sort_other_repos(
    others: &[DeveloperRepoItem],
    opts: &OtherReposFilterOptions,
) -> Vec<DeveloperRepoItem> {
    let needle = opts.query.trim().to_ascii_lowercase();
    let lang_filter = opts
        .language_filter
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut filtered: Vec<DeveloperRepoItem> = others
        .iter()
        .filter(|repo| {
            if !opts.include_forks && repo.is_fork {
                return false;
            }
            if opts.exclude_archived && repo.is_archived {
                return false;
            }
            if let Some(lf) = &lang_filter {
                let matches_lang = repo
                    .language
                    .as_deref()
                    .is_some_and(|l| l.trim().eq_ignore_ascii_case(lf));
                if !matches_lang {
                    return false;
                }
            }
            if needle.is_empty() {
                return true;
            }
            repo.name.to_ascii_lowercase().contains(&needle)
                || repo
                    .description
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&needle)
                || repo
                    .language
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&needle)
        })
        .cloned()
        .collect();

    filtered.sort_by(|a, b| match opts.sort_by {
        DeveloperRepoSort::Stars => b
            .stars
            .cmp(&a.stars)
            .then_with(|| {
                parse_iso_epoch_secs(b.pushed_at.as_deref())
                    .cmp(&parse_iso_epoch_secs(a.pushed_at.as_deref()))
            })
            .then_with(|| a.name.cmp(&b.name)),
        DeveloperRepoSort::Updated => parse_iso_epoch_secs(b.pushed_at.as_deref())
            .cmp(&parse_iso_epoch_secs(a.pushed_at.as_deref()))
            .then_with(|| b.stars.cmp(&a.stars))
            .then_with(|| a.name.cmp(&b.name)),
    });
    filtered
}

/// 计算非 Fork 仓库语言占比（最多取 `max_segments` 段，其余折叠为 "Other"）。
pub fn compute_language_breakdown(
    repos: &[DeveloperRepoItem],
    max_segments: usize,
) -> Vec<LanguageSegment> {
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    let mut total = 0usize;

    for repo in repos {
        if repo.is_fork {
            continue;
        }
        let Some(raw) = repo
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let key = raw.to_ascii_lowercase();
        counts
            .entry(key)
            .and_modify(|e| e.1 += 1)
            .or_insert_with(|| (raw.to_string(), 1));
        total += 1;
    }

    if total == 0 {
        return Vec::new();
    }

    let mut sorted: Vec<(String, usize)> = counts.into_values().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let head_len = max_segments.min(sorted.len());
    let tail_count: usize = sorted.iter().skip(head_len).map(|(_, c)| *c).sum();

    let mut segments: Vec<LanguageSegment> = sorted
        .into_iter()
        .take(head_len)
        .map(|(lang, count)| {
            let pct = ((count as f64 / total as f64) * 100.0).round() as usize;
            let color = language_color(Some(&lang));
            LanguageSegment {
                language: Some(lang),
                count,
                percent: pct,
                color,
                is_other: false,
            }
        })
        .collect();

    if tail_count > 0 {
        let pct = (((tail_count as f64 / total as f64) * 100.0).round() as usize).max(1);
        segments.push(LanguageSegment {
            language: None,
            count: tail_count,
            percent: pct,
            color: None,
            is_other: true,
        });
    }

    segments
}

/// 统计非 Fork 仓库累计 Star 数。
pub fn compute_total_stars(repos: &[DeveloperRepoItem]) -> u64 {
    repos.iter().filter(|r| !r.is_fork).map(|r| r.stars).sum()
}

/// 格式化仓库最近推送时间相对文案。
pub fn format_relative_push_time(
    pushed_at: Option<&str>,
    locale: Locale,
    now_epoch_secs: i64,
) -> Option<String> {
    let ts = parse_iso_epoch_secs(pushed_at);
    if ts <= 0 {
        return None;
    }
    let days = ((now_epoch_secs - ts) / 86_400).max(0);
    if days == 0 {
        return Some(t(locale, "developer_profile.pushed_today").to_string());
    }
    if days < 30 {
        let s = days.to_string();
        return Some(t_args(
            locale,
            "developer_profile.pushed_days_ago",
            &[("count", &s)],
        ));
    }
    if days < 365 {
        let months = (days / 30).max(1).to_string();
        return Some(t_args(
            locale,
            "developer_profile.pushed_months_ago",
            &[("count", &months)],
        ));
    }
    let years = (days / 365).max(1).to_string();
    Some(t_args(
        locale,
        "developer_profile.pushed_years_ago",
        &[("count", &years)],
    ))
}

/// 判定该账户角色是否允许 GitHub 关注（仅 `Bot`/`Mannequin`/`Enterprise` 隐藏关注按钮）。
pub const fn is_followable_account_type(account_type: GitHubAccountType) -> bool {
    !matches!(
        account_type,
        GitHubAccountType::Bot | GitHubAccountType::Mannequin | GitHubAccountType::Enterprise
    )
}

/// 返回非个人账户的角色徽标 i18n 键。
pub const fn account_role_i18n_key(account_type: GitHubAccountType) -> Option<&'static str> {
    match account_type {
        GitHubAccountType::Organization => Some("developer_profile.role_organization"),
        GitHubAccountType::Bot => Some("developer_profile.role_bot"),
        GitHubAccountType::Mannequin => Some("developer_profile.role_mannequin"),
        GitHubAccountType::Enterprise => Some("developer_profile.role_enterprise"),
        GitHubAccountType::User | GitHubAccountType::Unknown => None,
    }
}

/// 判定公开仓库列表是否达到截断上限（`repos_truncated == true` 或 `public_repos > repos.len()`）。
pub fn is_repos_list_truncated(
    repos_truncated: bool,
    public_repos: u64,
    fetched_len: usize,
) -> bool {
    repos_truncated || public_repos > fetched_len as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_repo(name: &str) -> DeveloperRepoItem {
        DeveloperRepoItem {
            id: format!("alice/{name}"),
            name: name.to_string(),
            full_name: format!("alice/{name}"),
            description: Some("desc".to_string()),
            html_url: format!("https://github.com/alice/{name}"),
            stars: 0,
            forks: 0,
            language: Some("Rust".to_string()),
            has_releases: false,
            in_catalog: false,
            latest_release_tag: None,
            is_fork: false,
            is_archived: false,
            pushed_at: Some("2026-12-01T00:00:00Z".to_string()),
            license: None,
            icon: None,
            icon_bg: None,
            description_en: None,
            platforms: Vec::new(),
            is_verified: false,
            source: None,
        }
    }

    #[test]
    fn partition_developer_repos_sorts_cataloged_by_stars_desc_then_name() {
        let mut r_other = make_repo("other");
        r_other.stars = 500;
        let mut r_zeta = make_repo("Zeta");
        r_zeta.in_catalog = true;
        r_zeta.stars = 10;
        let mut r_alpha = make_repo("Alpha");
        r_alpha.in_catalog = true;
        r_alpha.stars = 10;
        let mut r_top = make_repo("Top");
        r_top.in_catalog = true;
        r_top.stars = 99;

        let part = partition_developer_repos(&[r_other, r_zeta, r_alpha, r_top]);
        let cat_names: Vec<&str> = part.cataloged.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(cat_names, vec!["Top", "Alpha", "Zeta"]);
        assert_eq!(part.others.len(), 1);
        assert_eq!(part.others[0].name, "other");
    }

    #[test]
    fn filter_and_sort_other_repos_handles_forks_query_language_and_sort() {
        let mut forked = make_repo("forked-lib");
        forked.is_fork = true;
        forked.stars = 999;
        forked.pushed_at = Some("2026-12-04T00:00:00Z".to_string());

        let mut newer = make_repo("newer");
        newer.stars = 2;
        newer.pushed_at = Some("2026-12-03T00:00:00Z".to_string());
        newer.language = Some("Go".to_string());

        let mut starred = make_repo("starred");
        starred.stars = 120;
        starred.pushed_at = Some("2026-11-01T00:00:00Z".to_string());
        starred.description = Some("fast CLI".to_string());

        let repos = vec![forked, newer, starred];
        let default_updated = filter_and_sort_other_repos(
            &repos,
            &OtherReposFilterOptions {
                sort_by: DeveloperRepoSort::Updated,
                query: String::new(),
                language_filter: None,
                include_forks: false,
                exclude_archived: false,
            },
        );
        assert_eq!(
            default_updated
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            vec!["newer", "starred"]
        );

        let with_forks = filter_and_sort_other_repos(
            &repos,
            &OtherReposFilterOptions {
                sort_by: DeveloperRepoSort::Stars,
                query: String::new(),
                language_filter: None,
                include_forks: true,
                exclude_archived: false,
            },
        );
        assert_eq!(
            with_forks
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            vec!["forked-lib", "starred", "newer"]
        );

        let by_lang = filter_and_sort_other_repos(
            &repos,
            &OtherReposFilterOptions {
                sort_by: DeveloperRepoSort::Updated,
                query: String::new(),
                language_filter: Some("go".to_string()),
                include_forks: false,
                exclude_archived: false,
            },
        );
        assert_eq!(by_lang.len(), 1);
        assert_eq!(by_lang[0].name, "newer");

        let mut archived_repos = repos.clone();
        archived_repos[2].is_archived = true;
        let no_archived = filter_and_sort_other_repos(
            &archived_repos,
            &OtherReposFilterOptions {
                sort_by: DeveloperRepoSort::Updated,
                query: String::new(),
                language_filter: None,
                include_forks: false,
                exclude_archived: true,
            },
        );
        assert_eq!(
            no_archived
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            vec!["newer"]
        );
    }

    #[test]
    fn compute_language_breakdown_caps_segments_and_excludes_forks() {
        let langs = ["Rust", "Rust", "Go", "TypeScript", "Python", "Zig", "Lua"];
        let mut repos: Vec<DeveloperRepoItem> = langs
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let mut r = make_repo(&format!("r{i}"));
                r.language = Some((*l).to_string());
                r
            })
            .collect();
        let mut forked = make_repo("forked");
        forked.is_fork = true;
        forked.language = Some("Java".to_string());
        repos.push(forked);

        let segs = compute_language_breakdown(&repos, 5);
        assert_eq!(segs.len(), 6);
        assert_eq!(segs[0].language.as_deref(), Some("Rust"));
        assert_eq!(segs[0].count, 2);
        assert_eq!(segs[0].percent, 29);
        assert!(segs[5].is_other);
        assert_eq!(segs[5].count, 1);
        assert!(language_color(Some("Rust")).is_some());
        assert!(language_color(Some("UnknownLangXYZ")).is_none());
    }

    #[test]
    fn account_type_followability_and_truncation_detection() {
        assert!(is_followable_account_type(GitHubAccountType::User));
        assert!(is_followable_account_type(GitHubAccountType::Organization));
        assert!(is_followable_account_type(GitHubAccountType::Unknown));
        assert!(!is_followable_account_type(GitHubAccountType::Bot));
        assert!(!is_followable_account_type(GitHubAccountType::Mannequin));
        assert!(!is_followable_account_type(GitHubAccountType::Enterprise));

        assert!(is_repos_list_truncated(true, 10, 10));
        assert!(is_repos_list_truncated(false, 45, 30));
        assert!(!is_repos_list_truncated(false, 12, 12));
    }
}

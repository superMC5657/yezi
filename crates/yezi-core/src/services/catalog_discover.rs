//! 发现页的本地列表。目录、分类与最新共用一套筛选、排序、平台计数和分页。

use super::catalog_browse::{platform_keys, selected_platforms, visible_apps, PLATFORMS};
use super::catalog_feed::{category_page_window, in_latest_window, LatestWindow};
use super::CatalogFacade;
use crate::forge::canonical_lookup_id;
use crate::models::AppSummary;
use crate::AppResult;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
};

/// 分类总览里每类展示的代表应用数。
const CATEGORY_TOP: usize = 3;

/// 最新页的时间档，与桌面三档入库窗口和最近更新一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverWindow {
    Days7,
    Days30,
    Days90,
    Released,
}

impl From<DiscoverWindow> for LatestWindow {
    fn from(window: DiscoverWindow) -> Self {
        match window {
            DiscoverWindow::Days7 => Self::Days7,
            DiscoverWindow::Days30 => Self::Days30,
            DiscoverWindow::Days90 => Self::DAYS_90,
            DiscoverWindow::Released => Self::RecentReleases,
        }
    }
}

/// 列表排序。`Default` 沿用目录顺序或搜索相关度，时间档内等同日期倒序。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverSort {
    #[default]
    Default,
    Date,
    Stars,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct DiscoverQuery {
    pub query: String,
    pub category: String,
    /// 显式空集合不匹配任何条目。
    pub platforms: Vec<String>,
    pub window: Option<DiscoverWindow>,
    pub sort: DiscoverSort,
    pub ascending: bool,
    pub page: u32,
    /// 列表展示后补查到的平台，与目录自带的平台同样参与筛选和计数。
    pub found: Vec<FoundPlatforms>,
}

/// 目录没有给出平台的条目经补查得到的结论。空列表表示确认没有安装包。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct FoundPlatforms {
    pub id: String,
    pub platforms: Vec<String>,
}

/// 每个平台筛选项下的条目数。跨平台应用计入它支持的每个平台。
pub type PlatformCounts = BTreeMap<&'static str, usize>;

#[derive(Debug, serde::Serialize)]
pub struct DiscoverPage {
    pub items: Vec<AppSummary>,
    pub total: usize,
    pub has_more: bool,
    /// 平台筛选前的总数与分布，切换平台时保持不变。
    pub matched: usize,
    pub platform_counts: PlatformCounts,
    /// 平台尚未查明的条目数。它们不计入任何平台，选中任意平台时都会列出。
    pub unconfirmed: usize,
    /// 平台为空但已确认没有安装包的条目。
    pub confirmed_other: HashSet<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct CategoryGroup {
    pub category: String,
    pub count: usize,
    pub top: Vec<AppSummary>,
}

#[derive(Debug, serde::Serialize)]
pub struct CategoryOverview {
    pub groups: Vec<CategoryGroup>,
    pub total: usize,
    pub matched: usize,
    pub platform_counts: PlatformCounts,
}

struct Narrowed {
    apps: Vec<AppSummary>,
    /// 筛选前的总数、分布与平台未知的条目数。
    matched: usize,
    counts: PlatformCounts,
    unconfirmed: usize,
    confirmed_other: HashSet<String>,
}

/// 补上已查到的平台，统计分布后再按选中平台过滤。没有平台信息表示尚未查明，不归入 other。
fn narrow_platforms(
    apps: Vec<AppSummary>,
    platforms: &[String],
    found: &[FoundPlatforms],
) -> Narrowed {
    let wanted = selected_platforms(platforms);
    let found: HashMap<_, _> = found
        .iter()
        .map(|fact| (canonical_lookup_id(&fact.id), &fact.platforms))
        .collect();
    let mut confirmed_other = HashSet::new();
    let mut counts: PlatformCounts = PLATFORMS.into_iter().map(|key| (key, 0)).collect();
    let mut unconfirmed = 0;
    let matched = apps.len();
    let apps = apps
        .into_iter()
        .filter_map(|mut app| {
            if app.core.platforms.is_empty() {
                let Some(platforms) = found.get(&canonical_lookup_id(&app.core.id)) else {
                    unconfirmed += 1;
                    return (!wanted.is_empty()).then_some(app);
                };
                app.core.platforms = platforms.to_vec();
                if platforms.is_empty() {
                    confirmed_other.insert(app.core.id.clone());
                }
            }
            let mut keep = false;
            for key in platform_keys(&app.core.platforms) {
                *counts.entry(key).or_default() += 1;
                keep |= wanted.contains(&key);
            }
            keep.then_some(app)
        })
        .collect();
    Narrowed {
        apps,
        matched,
        counts,
        unconfirmed,
        confirmed_other,
    }
}

/// 已知日期按方向比较，未知日期始终垫底。
fn by_date(a: Option<&str>, b: Option<&str>, ascending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if ascending => a.cmp(b),
        (Some(a), Some(b)) => b.cmp(a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// 同日先看星数，同星先看日期，最后以规范 ID 保证并列顺序稳定。
pub(super) fn sort_apps(
    apps: &mut [AppSummary],
    window: Option<LatestWindow>,
    sort: DiscoverSort,
    ascending: bool,
) {
    let sort = match (sort, window) {
        (DiscoverSort::Default, None) => return,
        (DiscoverSort::Default, Some(_)) => DiscoverSort::Date,
        (sort, _) => sort,
    };
    let dates = window.unwrap_or(LatestWindow::RecentReleases);
    apps.sort_by(|a, b| {
        let (day_a, day_b) = (dates.summary_date(a), dates.summary_date(b));
        let stars = b.core.stars.cmp(&a.core.stars);
        let order = if sort == DiscoverSort::Stars {
            let stars = if ascending { stars.reverse() } else { stars };
            stars.then_with(|| by_date(day_a, day_b, false))
        } else {
            by_date(day_a, day_b, ascending).then(stars)
        };
        order.then_with(|| a.core.id.cmp(&b.core.id))
    });
}

impl CatalogFacade {
    /// 从同一次目录查询取前 `page` 页。详情回写可能改变排序，跨页拼接会重复或漏掉条目。
    pub fn discover(&self, query: &DiscoverQuery) -> AppResult<DiscoverPage> {
        let category = (!query.category.trim().is_empty()).then_some(query.category.as_str());
        let mut apps = visible_apps(&self.state, &query.query, category, None)?;
        let window = query.window.map(LatestWindow::from);
        if let Some(window) = window {
            let (min, max) = window.into_bounds();
            apps.retain(|app| in_latest_window(window.summary_date(app), min, max));
        }
        let Narrowed {
            apps: mut items,
            matched,
            counts: platform_counts,
            unconfirmed,
            confirmed_other,
        } = narrow_platforms(apps, &query.platforms, &query.found);
        sort_apps(&mut items, window, query.sort, query.ascending);
        let (offset, limit) = category_page_window(
            &crate::config::get_project_config().limits,
            Some(query.page),
            None,
        );
        let total = items.len();
        items.truncate(offset.saturating_add(limit));
        Ok(DiscoverPage {
            has_more: items.len() < total,
            items,
            total,
            matched,
            platform_counts,
            unconfirmed,
            confirmed_other,
        })
    }

    /// 按分类汇总数量与星数最高的代表应用，数量与进入分类后的列表一致。
    pub fn category_overview(
        &self,
        platforms: &[String],
        found: &[FoundPlatforms],
    ) -> AppResult<CategoryOverview> {
        let apps = visible_apps(&self.state, "", None, None)?;
        let Narrowed {
            mut apps,
            matched,
            counts: platform_counts,
            ..
        } = narrow_platforms(apps, platforms, found);
        sort_apps(&mut apps, None, DiscoverSort::Stars, false);
        let total = apps.len();
        let mut groups = BTreeMap::<String, CategoryGroup>::new();
        for app in apps {
            let category = app.core.category.trim().to_lowercase();
            let group = groups
                .entry(category.clone())
                .or_insert_with(|| CategoryGroup {
                    category,
                    count: 0,
                    top: Vec::new(),
                });
            group.count += 1;
            if group.top.len() < CATEGORY_TOP {
                group.top.push(app);
            }
        }
        Ok(CategoryOverview {
            groups: groups.into_values().collect(),
            total,
            matched,
            platform_counts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::github::{CatalogItem, CatalogService};
    use crate::services::tests::sample_item;
    use crate::AppState;

    fn fixture(items: Vec<CatalogItem>) -> CatalogFacade {
        CatalogFacade {
            state: AppState::test_with(
                Database::open_in_memory().unwrap(),
                CatalogService::with_items(items),
            )
            .into(),
        }
    }

    fn day(ago: u64) -> String {
        let days = crate::date_utils::today_days() - ago as i64;
        crate::date_utils::format_epoch_secs_ymd(days * 86_400)
    }

    fn item(repo: &str, platforms: &[&str], stars: u64) -> CatalogItem {
        let mut app = sample_item(&format!("org/{repo}"));
        app.stars = stars;
        app.platforms = platforms.iter().map(|p| p.to_string()).collect();
        app
    }

    fn added(repo: &str, ago: u64, stars: u64) -> CatalogItem {
        CatalogItem {
            added_at: Some(day(ago)),
            ..item(repo, &["android"], stars)
        }
    }

    fn all() -> Vec<String> {
        PLATFORMS.map(String::from).into()
    }

    fn ids(page: &DiscoverPage) -> Vec<&str> {
        let ids = page.items.iter().map(|app| app.core.id.as_str());
        ids.map(|id| id.trim_start_matches("org/")).collect()
    }

    #[test]
    fn windows_match_the_desktop_feed_across_day_boundaries_ties_and_local_items() {
        let facade = fixture(vec![
            added("today", 0, 1),
            added("week", 7, 5),
            added("eight", 8, 4),
            added("month", 30, 3),
            added("next", 31, 2),
            added("quarter", 90, 9),
            added("old", 91, 9),
            added("tie-b", 3, 6),
            added("tie-a", 3, 6),
            added("tie-top", 3, 8),
            item("undated", &["android"], 99),
        ]);
        facade
            .state
            .catalog
            .set_collected_items(vec![added("local", 1, 1)]);
        for (window, expected) in [
            (
                DiscoverWindow::Days7,
                &["today", "local", "tie-top", "tie-a", "tie-b", "week"][..],
            ),
            (DiscoverWindow::Days30, &["eight", "month"]),
            (DiscoverWindow::Days90, &["next", "quarter"]),
            (DiscoverWindow::Released, &[]),
        ] {
            let page = facade
                .discover(&DiscoverQuery {
                    platforms: all(),
                    window: Some(window),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(ids(&page), expected, "{window:?}");
            let desktop = facade
                .get_latest_catalog_apps(window.into(), None, None, None, None)
                .unwrap();
            let desktop: Vec<_> = desktop.items.iter().map(|a| &a.core.id).collect();
            let mobile: Vec<_> = page.items.iter().map(|a| &a.core.id).collect();
            assert_eq!(mobile, desktop, "{window:?}");
        }
    }

    #[test]
    fn sort_directions_keep_unknown_dates_last_and_ties_stable() {
        let released = |repo, ago: Option<u64>, stars| CatalogItem {
            released_at: ago.map(day),
            ..item(repo, &["android"], stars)
        };
        let facade = fixture(vec![
            released("unknown", None, 50),
            released("old", Some(40), 7),
            released("new-b", Some(2), 7),
            released("new-a", Some(2), 7),
            released("top", Some(5), 50),
        ]);
        let list = |sort, ascending| {
            let page = facade.discover(&DiscoverQuery {
                platforms: all(),
                sort,
                ascending,
                ..Default::default()
            });
            ids(&page.unwrap()).join(" ")
        };
        assert_eq!(
            list(DiscoverSort::Date, false),
            "new-a new-b top old unknown"
        );
        assert_eq!(
            list(DiscoverSort::Date, true),
            "old top new-a new-b unknown"
        );
        assert_eq!(
            list(DiscoverSort::Stars, false),
            "top unknown new-a new-b old"
        );
        assert_eq!(
            list(DiscoverSort::Stars, true),
            "new-a new-b old top unknown"
        );
        assert_eq!(
            list(DiscoverSort::Default, false),
            "unknown top old new-b new-a"
        );
    }

    #[test]
    fn platform_counts_cover_the_whole_page_source_and_ignore_the_selection() {
        let mut media = item("media", &["android"], 3);
        media.category = "media".into();
        let facade = fixture(vec![
            item("both", &["Android", "windows"], 2),
            item("pc", &["windows"], 1),
            item("bare", &[], 1),
            media,
        ]);
        let hide = |id| facade.state.db().unwrap().set_hidden_status(id, true);
        let page = |category: &str, platforms: Vec<String>| {
            facade
                .discover(&DiscoverQuery {
                    category: category.into(),
                    platforms,
                    ..Default::default()
                })
                .unwrap()
        };
        let android = page("", vec!["android".into()]);
        let none = page("", vec![]);
        // 平台未知的条目在任何平台下都列出，也不计入 other。
        assert_eq!(ids(&android), ["media", "both", "bare"]);
        assert_eq!(ids(&page("", vec!["ios".into()])), ["bare"]);
        assert_eq!((none.total, none.matched), (0, 4));
        for result in [&android, &none] {
            assert_eq!(result.platform_counts["android"], 2);
            assert_eq!(result.platform_counts["windows"], 2);
            assert_eq!(result.platform_counts["other"], 0);
            assert_eq!(result.unconfirmed, 1);
            assert_eq!(result.platform_counts["ios"], 0);
        }
        assert_eq!(page("media", all()).platform_counts["windows"], 0);

        let overview = facade.category_overview(&["android".into()], &[]).unwrap();
        let shown: Vec<_> = overview
            .groups
            .iter()
            .map(|group| (group.category.as_str(), group.count, group.top.len()))
            .collect();
        assert_eq!(shown, [("dev", 2, 2), ("media", 1, 1)]);
        assert_eq!((overview.total, overview.matched), (3, 4));
        for group in &overview.groups {
            let list = page(&group.category, vec!["android".into()]);
            assert_eq!(list.total, group.count);
        }
        hide("org/media").unwrap();
        let overview = facade.category_overview(&all(), &[]).unwrap();
        assert_eq!(overview.total, 3);
        assert!(facade
            .category_overview(&[], &[])
            .unwrap()
            .groups
            .is_empty());
    }

    /// 补查到的平台改变列表、总数、各平台计数和分类数，几处始终一致。
    #[test]
    fn platforms_found_later_count_like_those_of_the_catalog() {
        let facade = fixture(vec![
            item("phone", &["android"], 9),
            item("became-pc", &[], 3),
            item("became-phone", &[], 2),
            item("source-only", &[], 1),
            item("open", &[], 1),
        ]);
        let fact = |repo: &str, platforms: &[&str]| FoundPlatforms {
            id: format!("Org/{repo}"),
            platforms: platforms.iter().map(|p| p.to_string()).collect(),
        };
        let found = vec![
            fact("became-pc", &["windows"]),
            fact("became-phone", &["android"]),
            fact("source-only", &[]),
            // 目录已有平台时以目录为准。
            fact("phone", &["ios"]),
        ];
        let page = |platform: &str| {
            let query = DiscoverQuery {
                platforms: vec![platform.into()],
                found: found.clone(),
                ..Default::default()
            };
            facade.discover(&query).unwrap()
        };
        let android = page("android");
        assert_eq!(ids(&android), ["phone", "became-phone", "open"]);
        assert_eq!(
            (android.total, android.matched, android.unconfirmed),
            (3, 5, 1)
        );
        for (platform, count) in [("android", 2), ("windows", 1), ("ios", 0), ("other", 1)] {
            assert_eq!(android.platform_counts[platform], count, "{platform}");
            let overview = facade.category_overview(&[platform.into()], &found);
            let total = page(platform).total;
            // 平台未确认的一项在每个平台下都列出。
            assert_eq!((overview.unwrap().total, total), (count + 1, count + 1));
        }
        let other = page("other");
        assert_eq!(ids(&other), ["source-only", "open"]);
        assert!(other.confirmed_other.contains("org/source-only"));
        assert!(!other.confirmed_other.contains("org/open"));
    }

    #[test]
    fn repository_links_and_coordinates_find_the_cataloged_app_offline() {
        let facade = fixture(vec![
            item("tool", &["android"], 1),
            item("rest", &["android"], 2),
        ]);
        for query in ["org/tool", "https://github.com/Org/Tool/releases"] {
            let page = facade
                .discover(&DiscoverQuery {
                    query: query.into(),
                    platforms: all(),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(ids(&page), ["tool"], "{query}");
            // 桌面端的本地搜索使用同一条匹配规则。
            let found = visible_apps(&facade.state, query, None, None).unwrap();
            let found: Vec<_> = found.iter().map(|app| app.core.repo.as_str()).collect();
            assert_eq!(found, ["tool"], "{query}");
        }
    }

    #[test]
    fn prefix_reorders_loaded_pages_after_detail_changes_stars() {
        let (_, limit) =
            category_page_window(&crate::config::get_project_config().limits, None, None);
        let count = limit * 2 + 1;
        let facade = fixture(
            (0..count)
                .map(|i| item(&format!("app{i}"), &["android"], (count + 1 - i) as u64))
                .collect(),
        );
        let prefix = |page| {
            facade
                .discover(&DiscoverQuery {
                    query: "feed".into(),
                    category: "dev".into(),
                    platforms: vec!["android".into()],
                    page,
                    ..Default::default()
                })
                .unwrap()
        };
        let first = prefix(1);
        assert_eq!(first.items.len(), limit);
        assert_eq!(first.items[0].core.id, "org/app0");
        assert!(first.has_more);

        let mut core = first.items[0].core.clone();
        core.stars = 1;
        let detail = crate::models::AppDetail {
            core,
            release_target: None,
            release: None,
            changelog: String::new(),
            readme_markdown: String::new(),
            readme_variants: None,
            releases: Vec::new(),
            cached_at: None,
            is_stale: None,
            is_private: false,
        };
        facade
            .state
            .catalog
            .update_catalog_item_from_detail(&detail);
        let second = prefix(2);
        assert_eq!(second.total, count);
        assert!(second.has_more);
        let expected: Vec<_> = (1..count).map(|i| format!("app{i}")).collect();
        assert_eq!(ids(&second), expected);
        let last = prefix(3);
        assert_eq!(last.items.len(), count);
        assert_eq!(last.items.last().unwrap().core.id, "org/app0");
        assert!(!last.has_more);
    }
}

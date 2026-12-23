use crate::models::AppSummary;
use crate::AppState;

/// 目录卡片摘要（复用 `AppSummary` 形状，前端按 `AppSummary` 解析）。
pub type CatalogItemSummary = AppSummary;

/// 分类页 / 最新入库页分页载荷。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FeedPage {
    pub items: Vec<CatalogItemSummary>,
    pub total: usize,
    pub has_more: bool,
    /// 平台预过滤前该分类/时间窗的全部非隐藏规范 ID（仅分类页与最新入库页回传）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_ids: Option<Vec<String>>,
}

/// 「最近更新」的窗口天数：最新 Release 发布于此天数内的应用入列。
pub const RECENT_RELEASE_DAYS: u32 = 7;

/// 最新页的列表范围：前四种按收录日期 `added_at`，`RecentReleases` 按 Release 发布日期 `released_at`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LatestWindow {
    #[default]
    All,
    Days7,
    Days30,
    Range {
        min_days: Option<u32>,
        max_days: Option<u32>,
    },
    RecentReleases,
}

impl LatestWindow {
    pub const fn into_bounds(self) -> (Option<u32>, Option<u32>) {
        match self {
            Self::All => (None, None),
            Self::Days7 => (Some(0), Some(7)),
            Self::Days30 => (Some(7), Some(30)),
            Self::Range { min_days, max_days } => (min_days, max_days),
            Self::RecentReleases => (Some(0), Some(RECENT_RELEASE_DAYS)),
        }
    }

    /// 该范围用于筛选与排序的日期。
    fn date_of<'a>(
        self,
        added_at: &'a Option<String>,
        released_at: &'a Option<String>,
    ) -> Option<&'a str> {
        match self {
            Self::RecentReleases => released_at.as_deref(),
            _ => added_at.as_deref(),
        }
    }

    fn summary_date(self, app: &AppSummary) -> Option<&str> {
        self.date_of(&app.core.added_at, &app.core.released_at)
    }
}

/// 类别页分页（合并远端目录与本地收录，支持按 `allowed_ids` 预过滤）。
pub fn get_category_apps(
    state: &AppState,
    category: String,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
) -> crate::AppResult<FeedPage> {
    let cat_clean = category.trim().to_lowercase();
    let hidden_ids: std::collections::HashSet<String> = super::hidden_rule_ids(state)?;

    let filtered: Vec<AppSummary> = state.catalog.merged_summaries_filtered(|item| {
        crate::github::catalog_service::category_matches(item, &cat_clean)
            && !hidden_ids.contains(&item.id)
    });

    let (offset, limit) =
        category_page_window(&crate::config::get_project_config().limits, page, per_page);
    Ok(paginate_with_allowed_ids(
        filtered,
        allowed_ids.as_deref(),
        limit,
        offset,
    ))
}

/// 最新页应用分页（按范围对应的日期 `DESC → stars DESC → id ASC` 排序，支持 `allowed_ids` 预过滤）。
pub fn get_latest_catalog_apps(
    state: &AppState,
    window: LatestWindow,
    page: Option<u32>,
    per_page: Option<u32>,
    allowed_ids: Option<Vec<String>>,
    ranked_ids: Option<Vec<String>>,
) -> crate::AppResult<FeedPage> {
    let hidden_ids: std::collections::HashSet<String> = super::hidden_rule_ids(state)?;
    let (min_days, effective_max) = window.into_bounds();
    let in_window: Vec<AppSummary> = state.catalog.merged_summaries_filtered(|item| {
        !hidden_ids.contains(&item.id)
            && in_latest_window(
                window.date_of(&item.added_at, &item.released_at),
                min_days,
                effective_max,
            )
    });
    let mut ranked = sort_latest_apps(in_window, window);
    // 续页沿用首屏的排序快照，展示字段仍取当前目录。客户端传回的 ID 不参与成员选择。
    if let Some(ids) = ranked_ids.filter(|_| page.unwrap_or(1) > 1) {
        let order: std::collections::HashMap<_, _> = ids
            .iter()
            .enumerate()
            .map(|(pos, id)| (id.as_str(), pos))
            .collect();
        ranked.sort_by_key(|row| {
            order
                .get(row.core.id.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
    }
    let (offset, limit) =
        category_page_window(&crate::config::get_project_config().limits, page, per_page);
    Ok(paginate_with_allowed_ids(
        ranked,
        allowed_ids.as_deref(),
        limit,
        offset,
    ))
}

/// 按 `allowed_ids` 预过滤后分页；`matched_ids` 保留过滤前全部匹配 ID 供前端统计分布。
pub fn paginate_with_allowed_ids(
    matched: Vec<AppSummary>,
    allowed_ids: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> FeedPage {
    let matched_ids: Vec<String> = matched.iter().map(|a| a.core.id.clone()).collect();
    let filtered = filter_by_allowed_ids(matched, allowed_ids);
    let (items, total, has_more) = paginate_feed(&filtered, limit, offset);
    FeedPage {
        items,
        total,
        has_more,
        matched_ids: Some(matched_ids),
    }
}

/// 纯函数：分页切片（分类页 / 最新入库页分页复用，边界守好）。
/// 返回 (page_items, total, has_more)，has_more = (offset+limit) < total（saturating）。
pub fn paginate_feed<T: Clone>(items: &[T], limit: usize, offset: usize) -> (Vec<T>, usize, bool) {
    let total = items.len();
    if offset >= total {
        return (Vec::new(), total, false);
    }
    let end = offset.saturating_add(limit).min(total);
    let page = items[offset..end].to_vec();
    let has_more = offset.saturating_add(limit) < total;
    (page, total, has_more)
}

/// `None` 原样返回；`Some(ids)` 保留 ID 在允许集（小写 trim、跳过空串）内的项并保持原序。
fn filter_by_allowed_ids(
    items: Vec<AppSummary>,
    allowed_ids: Option<&[String]>,
) -> Vec<AppSummary> {
    let Some(ids) = allowed_ids else {
        return items;
    };
    let allowed: std::collections::HashSet<String> = ids
        .iter()
        .map(|id| id.trim().to_lowercase())
        .filter(|id| !id.is_empty())
        .collect();
    items
        .into_iter()
        .filter(|a| allowed.contains(&a.core.id.to_lowercase()))
        .collect()
}

/// 时间窗判定：`max_days=None` 不限窗口；否则须有日期且落在
/// `[min_days(缺省 0), max_days]` 天前区间内。
fn in_latest_window(date: Option<&str>, min_days: Option<u32>, max_days: Option<u32>) -> bool {
    let Some(max_d) = max_days else {
        return true;
    };
    let min_d = min_days.unwrap_or(0);
    date.map(|d| crate::date_utils::is_within_day_range(d, min_d, max_d))
        .unwrap_or(false)
}

/// 最新页排序：范围对应的日期 `DESC`（无日期垫底）→ `stars DESC` → `id ASC`。
fn sort_latest_apps(mut apps: Vec<AppSummary>, window: LatestWindow) -> Vec<AppSummary> {
    apps.sort_by(|a, b| {
        match (window.summary_date(a), window.summary_date(b)) {
            (Some(ad), Some(bd)) => {
                let ord = bd.cmp(ad);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return std::cmp::Ordering::Less,
            (None, Some(_)) => return std::cmp::Ordering::Greater,
            (None, None) => {}
        }
        let ord = b.core.stars.cmp(&a.core.stars);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
        a.core.id.cmp(&b.core.id)
    });
    apps
}

/// 类别页分页窗口归一（纯函数，可单测）：`page` 下限 1，
/// `per_page` 复用搜索钳制；返回 `(offset, limit)`。
fn category_page_window(
    limits: &crate::config::LimitsConfig,
    page: Option<u32>,
    per_page: Option<u32>,
) -> (usize, usize) {
    let limit = limits.clamp_online_search_per_page(per_page);
    let eff_page = crate::config::LimitsConfig::normalize_online_search_page(page);
    (
        (eff_page as usize).saturating_sub(1).saturating_mul(limit),
        limit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::models::CatalogItem;

    /// 与 `get_latest_catalog_apps` 相同的窗口过滤 + 排序（按收录日期）。
    fn rank_and_filter_latest_apps(
        mut apps: Vec<AppSummary>,
        min_days: Option<u32>,
        max_days: Option<u32>,
    ) -> Vec<AppSummary> {
        apps.retain(|a| in_latest_window(a.core.added_at.as_deref(), min_days, max_days));
        sort_latest_apps(apps, LatestWindow::All)
    }

    fn windowed(
        total: usize,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> (Vec<usize>, usize, bool) {
        let items: Vec<usize> = (0..total).collect();
        let (offset, limit) =
            category_page_window(&crate::config::LimitsConfig::default(), page, per_page);
        paginate_feed(&items, limit, offset)
    }

    #[test]
    fn category_first_page_defaults_to_20() {
        // 默认 None/None=第 1 页 20 条（与发现页/在线搜索对齐）。
        let (items, total, has_more) = windowed(52, None, None);
        assert_eq!(items.len(), 20);
        assert_eq!(items[0], 0);
        assert_eq!(total, 52);
        assert!(has_more);
    }

    #[test]
    fn category_second_page_appends_without_overlap() {
        // 第二页去重续接：[20..40)，仍有下一页。
        let (p1, _, _) = windowed(52, Some(1), None);
        let (p2, total, has_more) = windowed(52, Some(2), None);
        assert_eq!(p2.len(), 20);
        assert_eq!(p2[0], 20);
        assert!(p1.iter().all(|i| !p2.contains(i)));
        assert_eq!(total, 52);
        assert!(has_more);
    }

    #[test]
    fn category_last_page_clears_has_more() {
        // 52 条尾页 12 条且 has_more=false；越界页空且 false。
        let (last, total, has_more) = windowed(52, Some(3), None);
        assert_eq!(last.len(), 12);
        assert_eq!(total, 52);
        assert!(!has_more);
        let (over, _, over_more) = windowed(52, Some(99), None);
        assert!(over.is_empty());
        assert!(!over_more);
    }

    #[test]
    fn category_per_page_clamps_like_search() {
        // 钳制复用搜索同族：500→50，0→1。
        let (offset, limit) =
            category_page_window(&crate::config::LimitsConfig::default(), Some(1), Some(500));
        assert_eq!((offset, limit), (0, 50));
        let (offset, limit) =
            category_page_window(&crate::config::LimitsConfig::default(), Some(2), Some(0));
        assert_eq!((offset, limit), (1, 1));
    }

    fn feed_item(id: &str, owner: &str, repo: &str) -> CatalogItem {
        CatalogItem {
            id: id.to_string(),
            name: "Feed App".to_string(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            description_en: None,
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: Vec::new(),
            default_version: "v1.0.0".to_string(),
            added_at: None,
            released_at: None,
            license: "MIT".to_string(),
            stars: 0,
            forks: 0,
            is_verified: false,
            homepage: None,
            identifiers: std::collections::HashMap::new(),
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: Vec::new(),
        }
    }

    #[test]
    fn feed_merge_includes_local_collected() {
        // 发现页合并含本地收录：远端 1 + 收录 1 = 2，远端优先去重，来源已盖章。
        let catalog =
            crate::github::CatalogService::with_items(vec![feed_item("o/remote", "o", "remote")]);
        // 空收录退化为纯远端。
        let remote_only = catalog.merged_summaries();
        assert_eq!(remote_only.len(), 1);
        assert_eq!(remote_only[0].core.source.as_deref(), Some("remote"));
        assert_eq!(remote_only[0].core.is_cataloged, Some(true));

        catalog.set_collected_items(vec![feed_item("o/local", "o", "local")]);
        let merged = catalog.merged_summaries();
        assert_eq!(merged.len(), 2);
        let local = merged
            .iter()
            .find(|s| s.core.id == "o/local")
            .expect("local row");
        assert_eq!(local.core.source.as_deref(), Some("local"));
        assert_eq!(local.core.status.as_deref(), Some("collected"));
        assert_eq!(local.core.is_cataloged, Some(true));
    }

    #[test]
    fn latest_continuation_keeps_the_first_pages_order_when_stars_cross_the_boundary() {
        let mut items: Vec<_> = (0..21)
            .map(|i| {
                let mut item = feed_item(&format!("o/r{i}"), "o", &format!("r{i}"));
                item.stars = 100 - i;
                item
            })
            .collect();
        let catalog = crate::github::CatalogService::with_items(items.clone());
        let state =
            crate::AppState::test_with(crate::db::Database::open_in_memory().unwrap(), catalog);
        let page = |p, order| {
            get_latest_catalog_apps(&state, LatestWindow::All, Some(p), Some(20), None, order)
                .unwrap()
        };
        let first = page(1, None);
        items[19].stars = 0;
        state.catalog.update_items(items);
        let next = page(2, first.matched_ids);
        assert_eq!(next.items[0].core.id, "o/r20");
        assert!(!next.has_more);
        assert_eq!(page(2, None).items[0].core.id, "o/r19");
    }

    #[test]
    fn test_rank_and_filter_latest_apps_ordering() {
        let mut app1 = feed_item("o/app1", "o", "app1").to_summary();
        app1.core.added_at = Some("2026-09-10".to_string());
        app1.core.stars = 1000;

        let mut app2 = feed_item("o/app2", "o", "app2").to_summary();
        app2.core.added_at = Some("2026-10-16".to_string());
        app2.core.stars = 50;

        let mut app3 = feed_item("o/app3", "o", "app3").to_summary();
        app3.core.added_at = Some("2026-10-16".to_string());
        app3.core.stars = 200; // 同一天，Star 更高

        let mut app_nodate = feed_item("o/nodate", "o", "nodate").to_summary();
        app_nodate.core.added_at = None;
        app_nodate.core.stars = 99999;

        let list = vec![app1, app2, app3, app_nodate];
        let ranked = rank_and_filter_latest_apps(list, None, None);

        // 预期顺序: app3 (2026-10-16, 200) -> app2 (2026-10-16, 50) -> app1 (2026-09-10, 1000) -> app_nodate (None)
        assert_eq!(ranked[0].core.id, "o/app3");
        assert_eq!(ranked[1].core.id, "o/app2");
        assert_eq!(ranked[2].core.id, "o/app1");
        assert_eq!(ranked[3].core.id, "o/nodate");
    }

    #[test]
    fn test_rank_and_filter_latest_apps_since_days() {
        let today_days = crate::date_utils::today_days();
        let today_str = crate::date_utils::format_epoch_secs_ymd(today_days * 86400);
        let five_days_ago_str = crate::date_utils::format_epoch_secs_ymd((today_days - 5) * 86400);
        let twenty_days_ago_str =
            crate::date_utils::format_epoch_secs_ymd((today_days - 20) * 86400);

        let mut app_today = feed_item("o/today", "o", "today").to_summary();
        app_today.core.added_at = Some(today_str);

        let mut app_5d = feed_item("o/5d", "o", "5d").to_summary();
        app_5d.core.added_at = Some(five_days_ago_str);

        let mut app_20d = feed_item("o/20d", "o", "20d").to_summary();
        app_20d.core.added_at = Some(twenty_days_ago_str);

        let list = vec![app_today, app_5d, app_20d];

        // 7天窗口 (0~7)：包含 today 和 5d，排除 20d
        let filtered_7d = rank_and_filter_latest_apps(list.clone(), Some(0), Some(7));
        assert_eq!(filtered_7d.len(), 2);
        assert_eq!(filtered_7d[0].core.id, "o/today");
        assert_eq!(filtered_7d[1].core.id, "o/5d");

        // 30天窗口 (7~30)：排除 today 和 5d，仅包含 20d
        let filtered_30d = rank_and_filter_latest_apps(list.clone(), Some(7), Some(30));
        assert_eq!(filtered_30d.len(), 1);
        assert_eq!(filtered_30d[0].core.id, "o/20d");

        // 单入参窗口 `since_days` (None, Some(30))：包含全部 3 款
        let filtered_compat = rank_and_filter_latest_apps(list, None, Some(30));
        assert_eq!(filtered_compat.len(), 3);
    }

    fn thirty_matched() -> Vec<AppSummary> {
        (0..30)
            .map(|i| {
                let id = format!("o/app{i:02}");
                feed_item(&id, "o", &format!("app{i:02}")).to_summary()
            })
            .collect()
    }

    #[test]
    fn allowed_ids_none_keeps_full_platform_paging() {
        let page = paginate_with_allowed_ids(thirty_matched(), None, 20, 0);
        assert_eq!(page.items.len(), 20);
        assert_eq!(page.total, 30);
        assert!(page.has_more);
        assert_eq!(page.matched_ids.as_ref().map(Vec::len), Some(page.total));
    }

    #[test]
    fn allowed_ids_prefilter_fills_first_page_and_keeps_matched_ids() {
        // 5 条命中散落在原第 1~2 页（含大小写与空白差异）。
        let allowed: Vec<String> = ["o/app01", "O/APP07", " o/app19 ", "o/app22", "o/app29", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let page = paginate_with_allowed_ids(thirty_matched(), Some(&allowed), 20, 0);
        let ids: Vec<&str> = page.items.iter().map(|a| a.core.id.as_str()).collect();
        assert_eq!(ids, ["o/app01", "o/app07", "o/app19", "o/app22", "o/app29"]);
        assert_eq!(page.total, 5);
        assert!(!page.has_more);
        let matched = page.matched_ids.expect("matched_ids");
        assert_eq!(matched.len(), 30);
        assert_eq!(matched[0], "o/app00");
    }

    #[test]
    fn allowed_ids_empty_selection_yields_empty_page() {
        let page = paginate_with_allowed_ids(thirty_matched(), Some(&[]), 20, 0);
        assert!(page.items.is_empty());
        assert_eq!(page.total, 0);
        assert!(!page.has_more);
        assert_eq!(page.matched_ids.map(|m| m.len()), Some(30));
    }

    #[test]
    fn recent_releases_rank_by_release_date_and_ignore_added_at() {
        let day = |ago: i64| {
            Some(crate::date_utils::format_epoch_secs_ymd(
                (crate::date_utils::today_days() - ago) * 86_400,
            ))
        };
        let app = |id: &str, added: i64, released: Option<i64>, stars: u64| {
            let mut app = feed_item(id, "a", "app").to_summary();
            app.core.added_at = day(added);
            app.core.released_at = released.and_then(day);
            app.core.stars = stars;
            app
        };
        let window = LatestWindow::RecentReleases;
        let (min, max) = window.into_bounds();
        let mut apps = vec![
            app("a/old-listing", 300, Some(0), 1),
            app("a/edge", 1, Some(RECENT_RELEASE_DAYS as i64), 9),
            app("a/popular", 200, Some(2), 50),
            app("a/niche", 200, Some(2), 5),
            app("a/stale", 0, Some(RECENT_RELEASE_DAYS as i64 + 1), 99),
            app("a/undated", 0, None, 99),
        ];
        apps.retain(|a| in_latest_window(window.summary_date(a), min, max));
        let ids: Vec<String> = sort_latest_apps(apps, window)
            .into_iter()
            .map(|a| a.core.id)
            .collect();
        assert_eq!(ids, ["a/old-listing", "a/popular", "a/niche", "a/edge"]);
    }
}

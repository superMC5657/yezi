//! 本地目录查询。分类页沿用清单顺序，关键词搜索沿用目录相关度。

use super::catalog_feed::{category_page_window, paginate_feed, FeedPage, LatestWindow};
use super::CatalogFacade;
use crate::github::{catalog_service::category_matches, CatalogItem};
use crate::models::AppSummary;
use crate::{AppResult, AppState};

const PLATFORMS: [&str; 6] = ["windows", "macos", "linux", "ios", "android", "other"];

#[derive(Debug, serde::Serialize)]
pub struct BrowseHome {
    pub featured: Vec<AppSummary>,
    pub recent: Vec<AppSummary>,
    /// 没有推荐可展示，首栏改用本地目录。
    pub fallback: bool,
}

/// None 表示由调用方提供 allowed_ids 或不限制平台。显式空集合不匹配任何条目。
pub(super) fn visible_apps(
    state: &AppState,
    query: &str,
    category: Option<&str>,
    platforms: Option<&[String]>,
) -> AppResult<Vec<AppSummary>> {
    let hidden = super::hidden_rule_ids(state)?;
    let category = category.map(|key| key.trim().to_lowercase());
    let selected = platforms.map(|keys| {
        PLATFORMS
            .into_iter()
            .filter(|p| keys.iter().any(|key| key.trim().eq_ignore_ascii_case(p)))
            .collect::<Vec<_>>()
    });
    let include = |item: &CatalogItem| {
        !hidden.contains(&item.id)
            && category
                .as_ref()
                .is_none_or(|key| category_matches(item, key))
            && selected.as_ref().is_none_or(|wanted| {
                if item.platforms.is_empty() {
                    wanted.contains(&"other")
                } else {
                    item.platforms
                        .iter()
                        .any(|p| wanted.iter().any(|key| p.trim().eq_ignore_ascii_case(key)))
                }
            })
    };
    Ok(if query.trim().is_empty() && category.is_some() {
        state.catalog.merged_summaries_filtered(include)
    } else {
        state.catalog.search_local_catalog_filtered(query, include)
    })
}

impl CatalogFacade {
    fn browse_matches(
        &self,
        query: &str,
        category: &str,
        platforms: &[String],
    ) -> AppResult<Vec<AppSummary>> {
        let category = (!category.trim().is_empty()).then_some(category);
        visible_apps(&self.state, query, category, Some(platforms))
    }

    /// 按平台和可选分类交叉过滤后分页，返回总数始终对应当前条件。
    pub fn browse_apps(
        &self,
        query: &str,
        category: &str,
        platforms: &[String],
        page: u32,
        per_page: impl Into<Option<u32>>,
    ) -> AppResult<FeedPage> {
        let matched = self.browse_matches(query, category, platforms)?;
        let (offset, limit) = category_page_window(
            &crate::config::get_project_config().limits,
            Some(page),
            per_page.into(),
        );
        let (items, total, has_more) = paginate_feed(&matched, limit, offset);
        Ok(FeedPage {
            items,
            total,
            has_more,
            matched_ids: None,
        })
    }

    /// 从同一次目录查询取前 page 页。详情回写可能改变排序，跨页拼接会重复或漏掉条目。
    pub fn browse_prefix(
        &self,
        query: &str,
        category: &str,
        platforms: &[String],
        page: u32,
    ) -> AppResult<FeedPage> {
        let mut items = self.browse_matches(query, category, platforms)?;
        let (offset, limit) = category_page_window(
            &crate::config::get_project_config().limits,
            Some(page),
            None,
        );
        let total = items.len();
        items.truncate(offset.saturating_add(limit));
        Ok(FeedPage {
            has_more: items.len() < total,
            items,
            total,
            matched_ids: None,
        })
    }

    /// 同一平台范围同时约束精选候选与最近更新，收藏过的应用仍可出现在本地目录。
    pub fn browse_home(&self, visit_seed: u64, platforms: &[String]) -> AppResult<BrowseHome> {
        let mut catalog = visible_apps(&self.state, "", None, Some(platforms))?;
        let allowed: Vec<_> = catalog.iter().map(|app| app.core.id.clone()).collect();
        let page = self.get_featured_page(visit_seed, Some(allowed.clone()))?;
        let recent = self.get_latest_catalog_apps(
            LatestWindow::RecentReleases,
            None,
            None,
            Some(allowed),
            None,
        )?;
        let fallback = page.hero.is_empty();
        let featured = if fallback {
            let (_, limit) =
                category_page_window(&crate::config::get_project_config().limits, None, None);
            catalog.truncate(limit);
            catalog
        } else {
            page.hero.into_iter().map(|pick| pick.app).collect()
        };
        Ok(BrowseHome {
            featured,
            recent: recent.items,
            fallback,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::github::CatalogService;
    use crate::services::tests::sample_item;

    fn fixture(items: Vec<CatalogItem>) -> CatalogFacade {
        CatalogFacade {
            state: AppState::test_with(
                Database::open_in_memory().unwrap(),
                CatalogService::with_items(items),
            )
            .into(),
        }
    }

    fn item(repo: &str, platform: &str, stars: u64) -> CatalogItem {
        let mut app = sample_item(&format!("org/{repo}"));
        app.stars = stars;
        app.platforms.push(platform.into());
        app
    }

    fn ids(items: &[AppSummary]) -> Vec<&str> {
        items.iter().map(|app| app.core.id.as_str()).collect()
    }

    #[tokio::test]
    async fn platform_and_category_intersect_before_paging_without_changing_desktop_search() {
        let mut items: Vec<_> = (0..20)
            .map(|n| item(&format!("pc{n}"), "windows", 100 + n))
            .collect();
        let mut media = item("player", "android", 80);
        media.category = "media".into();
        media.category_name = "影音".into();
        items.extend([
            media,
            item("hidden", "android", 50),
            item("first", "android", 1),
            item("second", "Android", 2),
        ]);
        let facade = fixture(items);
        facade
            .state
            .db()
            .unwrap()
            .set_hidden_status("org/hidden", true)
            .unwrap();
        facade
            .state
            .catalog
            .set_collected_items(vec![item("local", "android", 3)]);
        let desktop = facade.search_apps("feed", Some(20), None).await.unwrap();
        assert_eq!(desktop.len(), 20);
        assert!(desktop.iter().all(|app| app.core.platforms == ["windows"]));
        let all = PLATFORMS.map(String::from);
        let page = facade.browse_apps("feed", "", &all, 1, 20).unwrap();
        assert_eq!(page.total, 24);
        assert_eq!(ids(&page.items), ids(&desktop));
        let android = ["android".into()];
        let first = facade.browse_apps("feed", " DEV ", &android, 1, 2).unwrap();
        assert_eq!(ids(&first.items), ["org/local", "org/second"]);
        assert_eq!(first.items[0].core.source.as_deref(), Some("local"));
        assert_eq!(first.total, 3);
        assert!(first.has_more);
        let next = facade
            .browse_apps("feed", "开发工具", &android, 2, 2)
            .unwrap();
        assert_eq!(ids(&next.items), ["org/first"]);
        assert_eq!(next.total, 3);
        assert!(!next.has_more);
        let desktop_cat = facade
            .get_category_apps(
                "dev",
                Some(1),
                Some(20),
                Some(vec![
                    "org/first".into(),
                    "org/second".into(),
                    "org/local".into(),
                ]),
            )
            .unwrap();
        let category = facade.browse_apps("", "dev", &android, 1, 20).unwrap();
        assert_eq!(ids(&category.items), ids(&desktop_cat.items));
        assert_eq!(
            ids(&category.items),
            ["org/first", "org/second", "org/local"]
        );
    }

    #[test]
    fn prefix_reorders_loaded_pages_after_detail_changes_stars() {
        let (_, limit) =
            category_page_window(&crate::config::get_project_config().limits, None, None);
        let count = limit * 2 + 1;
        let facade = fixture(
            (0..count)
                .map(|i| item(&format!("app{i}"), "android", (count + 1 - i) as u64))
                .collect(),
        );
        let android = ["android".into()];
        let prefix = |page| facade.browse_prefix("feed", "dev", &android, page).unwrap();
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
        assert_eq!(
            ids(&second.items),
            (1..count)
                .map(|i| format!("org/app{i}"))
                .collect::<Vec<_>>()
        );
        let last = prefix(3);
        assert_eq!(last.items.len(), count);
        assert_eq!(last.items.last().unwrap().core.id, "org/app0");
        assert!(!last.has_more);
    }

    #[test]
    fn platform_union_matches_each_app_once_and_discards_unknown_filter_keys() {
        let mut shared = item("shared", "Android", 12);
        shared.platforms.push("windows".into());
        let facade = fixture(vec![
            shared,
            item("phone", "android", 9),
            item("desktop", "windows", 7),
            item("other", "linux", 6),
        ]);
        let union = ["WINDOWS", "android", "ANDROID", "amigaos"].map(String::from);
        let result = facade.browse_apps("", "", &union, 1, 20).unwrap();
        assert_eq!(
            ids(&result.items),
            ["org/shared", "org/phone", "org/desktop"]
        );
        assert_eq!(result.total, 3);
        let invalid = facade
            .browse_apps("", "", &["amigaos".into()], 1, 20)
            .unwrap();
        assert!(invalid.items.is_empty());
    }

    #[test]
    fn empty_other_no_match_and_query_failure_are_distinct() {
        let mut pc = item("desktop", "windows", 42);
        pc.category = "office".into();
        let mut unknown = sample_item("org/unknown");
        unknown.name = "Office helper".into();
        let facade = fixture(vec![unknown, pc]);
        let other = ["other".into()];
        let page = |query, platforms: &[String]| facade.browse_apps(query, "", platforms, 1, 20);
        assert_eq!(page("", &[]).unwrap().total, 0);
        assert_eq!(page("", &PLATFORMS.map(String::from)).unwrap().total, 2);
        assert_eq!(ids(&page("", &other).unwrap().items), ["org/unknown"]);
        assert_eq!(page("missing", &other).unwrap().total, 0);
        // 整类被过滤时不能回退为按名称包含 office 搜索。
        assert_eq!(page("office", &other).unwrap().total, 0);
        facade
            .state
            .db()
            .unwrap()
            .exec_write("DROP TABLE update_rules", [])
            .unwrap();
        assert!(page("", &other).is_err());
        assert!(facade.browse_home(7, &other).is_err());
    }

    #[test]
    fn home_uses_filtered_featured_and_recent_releases_then_falls_back_to_local_catalog() {
        let today =
            crate::date_utils::format_epoch_secs_ymd(crate::date_utils::today_days() * 86400);
        let mut desktop = item("pc", "windows", 100);
        desktop.released_at = Some(today.clone());
        let mut phone = item("phone", "android", 1);
        phone.released_at = Some(today);
        let facade = fixture(vec![desktop, phone]);
        let android = ["android".into()];
        let page = facade.browse_home(7, &android).unwrap();
        assert!(!page.fallback);
        assert_eq!(ids(&page.featured), ["org/phone"]);
        assert_eq!(ids(&page.recent), ["org/phone"]);
        facade
            .state
            .db()
            .unwrap()
            .add_favorite("org/phone", true)
            .unwrap();
        let page = facade.browse_home(7, &android).unwrap();
        assert!(page.fallback);
        assert_eq!(ids(&page.featured), ["org/phone"]);
        assert_eq!(ids(&page.recent), ["org/phone"]);
        let page = facade.browse_home(7, &[]).unwrap();
        assert!(page.featured.is_empty() && page.recent.is_empty());
    }
}

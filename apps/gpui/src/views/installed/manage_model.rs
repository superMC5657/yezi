//! 「我的应用」纯领域模型与筛选/统计/排序推导。

use crate::stores::selectors::is_node_pm_app;
use crate::stores::{CatalogStore, DownloadTaskItem};
use std::collections::HashMap;
#[cfg(test)]
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
pub use yezi_core::models::installed_view::{
    compute_installed_stats, format_bytes, format_install_method_label, select_updatable_installed,
    InstalledRuleStats,
};
#[cfg(test)]
use yezi_core::models::UpdateItem;
use yezi_core::models::{AppSummary, InstalledApp, SharedUpdateItem, UpdateRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstalledFilterTabId {
    #[default]
    All,
    Updatable,
    Frozen,
    /// 已隐藏（`is_hidden` 规则）应用：其余签恒排除，仅在此签可见并可取消隐藏。
    Hidden,
    Downloads,
}

impl InstalledFilterTabId {
    pub const fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Updatable => "updatable",
            Self::Frozen => "frozen",
            Self::Hidden => "hidden",
            Self::Downloads => "downloads",
        }
    }

    pub fn from_key(raw: &str) -> Self {
        match raw {
            "updatable" => Self::Updatable,
            "frozen" => Self::Frozen,
            "hidden" => Self::Hidden,
            "downloads" => Self::Downloads,
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstalledSortOrder {
    #[default]
    Recent,
    Name,
}

impl InstalledSortOrder {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Recent => Self::Name,
            Self::Name => Self::Recent,
        }
    }
}

/// 自行更新的程序、Node 全局包和静态自动识别的版本不开放手改与探测。
pub fn is_installed_version_editable(app: &InstalledApp) -> bool {
    if app.is_self_managed() || is_node_pm_app(app) {
        return false;
    }
    if app.version.trim().is_empty() {
        return true;
    }
    app.version_source.is_editable()
}

/// 拆分安装路径为 `(目录前缀, 文件名尾段)`，便于单行优先保留文件名。
pub fn split_path_for_display(path: &str) -> (&str, &str) {
    let last_sep = path.rfind(['\\', '/']);
    match last_sep {
        Some(idx) => (&path[..=idx], &path[idx + 1..]),
        None => ("", path),
    }
}

pub fn build_rules_map(rules: &[UpdateRule]) -> HashMap<String, UpdateRule> {
    let mut map = HashMap::with_capacity(rules.len());
    for r in rules {
        let key = canonical_lookup_id(&r.app_id);
        if !key.is_empty() {
            map.insert(key, r.clone());
        }
    }
    map
}

pub fn build_updates_map(updates: &[SharedUpdateItem]) -> HashMap<String, SharedUpdateItem> {
    let mut map = HashMap::with_capacity(updates.len());
    for u in updates {
        let key = canonical_lookup_id(&u.app_id);
        if !key.is_empty() {
            map.insert(key, u.clone());
        }
    }
    map
}

pub fn resolve_installed_app_name(app: &InstalledApp, summary: Option<&AppSummary>) -> String {
    if let Some(summary) = summary {
        if !summary.core.name.trim().is_empty() {
            return summary.core.name.clone();
        }
    }
    if !app.app_name.trim().is_empty() {
        return app.app_name.clone();
    }
    app.app_id.clone()
}

/// 按签选出参与侧栏平台分布上报的已安装应用：`已隐藏` 签只统计隐藏项，其余签统计未隐藏项。
pub fn select_platform_scope_apps(
    installed_apps: &[InstalledApp],
    rules_by_id: &HashMap<String, UpdateRule>,
    tab: InstalledFilterTabId,
) -> Vec<InstalledApp> {
    let want_hidden = tab == InstalledFilterTabId::Hidden;
    installed_apps
        .iter()
        .filter(|a| {
            let hidden = rules_by_id
                .get(&canonical_lookup_id(&a.app_id))
                .is_some_and(|r| r.is_hidden);
            hidden == want_hidden
        })
        .cloned()
        .collect()
}

fn installed_name_key(app: &InstalledApp, catalog: &CatalogStore) -> String {
    let summary = catalog.merged_by_key(&canonical_lookup_id(&app.app_id));
    resolve_installed_app_name(app, summary).to_lowercase()
}

pub fn matches_installed_search(app: &InstalledApp, catalog: &CatalogStore, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    installed_name_key(app, catalog).contains(&q)
        || app.app_name.to_lowercase().contains(&q)
        || app.app_id.to_lowercase().contains(&q)
        || app.install_path.to_lowercase().contains(&q)
}

pub fn filter_and_sort_installed_apps(
    installed_apps: &[InstalledApp],
    catalog: &CatalogStore,
    rules_by_id: &HashMap<String, UpdateRule>,
    updates_by_id: &HashMap<String, SharedUpdateItem>,
    tab: InstalledFilterTabId,
    search_query: &str,
    sort_order: InstalledSortOrder,
) -> Vec<InstalledApp> {
    if tab == InstalledFilterTabId::Downloads {
        return Vec::new();
    }

    let mut filtered: Vec<InstalledApp> = installed_apps
        .iter()
        .filter(|app| {
            let key = canonical_lookup_id(&app.app_id);
            let rule = rules_by_id.get(&key);
            let is_hidden = rule.is_some_and(|r| r.is_hidden);
            if is_hidden != (tab == InstalledFilterTabId::Hidden) {
                return false;
            }
            match tab {
                InstalledFilterTabId::All => {}
                InstalledFilterTabId::Updatable => {
                    if rule.is_some_and(|r| r.is_frozen) || !updates_by_id.contains_key(&key) {
                        return false;
                    }
                }
                InstalledFilterTabId::Frozen => {
                    if !rule.is_some_and(|r| r.is_frozen) {
                        return false;
                    }
                }
                InstalledFilterTabId::Hidden => {}
                InstalledFilterTabId::Downloads => return false,
            }
            matches_installed_search(app, catalog, search_query)
        })
        .cloned()
        .collect();

    match sort_order {
        InstalledSortOrder::Name => {
            filtered.sort_by_cached_key(|app| installed_name_key(app, catalog));
        }
        InstalledSortOrder::Recent => {
            filtered.sort_by_key(|a| std::cmp::Reverse(a.installed_at));
        }
    }

    filtered
}

pub fn matches_download_task_search(task: &DownloadTaskItem, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    task.app_name.to_lowercase().contains(&q)
        || task.asset_name.to_lowercase().contains(&q)
        || task.raw_app_id.to_lowercase().contains(&q)
        || task.app_id.to_lowercase().contains(&q)
}

pub fn filter_and_sort_download_tasks(
    tasks: &[DownloadTaskItem],
    search_query: &str,
) -> Vec<String> {
    let mut out: Vec<_> = tasks
        .iter()
        .filter(|t| t.visible_in_downloads() && matches_download_task_search(t, search_query))
        .collect();
    out.sort_by(|a, b| {
        let a_active = a.status.is_active();
        let b_active = b.status.is_active();
        b_active.cmp(&a_active).then_with(|| {
            let ta = a.finished_at_ms.unwrap_or(a.started_at_ms);
            let tb = b.finished_at_ms.unwrap_or(b.started_at_ms);
            tb.cmp(&ta)
        })
    });
    out.into_iter().map(|task| task.app_id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::VersionSource;

    fn sample_installed(
        id: &str,
        name: &str,
        version: &str,
        source: VersionSource,
        method: &str,
        installed_at: i64,
    ) -> InstalledApp {
        InstalledApp {
            app_id: id.to_string(),
            app_name: name.to_string(),
            version: version.to_string(),
            version_source: source,
            installed_at,
            install_method: method.to_string(),
            install_scope: None,
            install_path: format!("C:\\Apps\\{name}.exe"),
            asset_name: format!("{name}.zip"),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    fn sample_update(id: &str, cur: &str, latest: &str) -> SharedUpdateItem {
        Arc::new(UpdateItem {
            release_target: None,
            app_id: id.to_string(),
            app_name: id.to_string(),
            current_version: cur.to_string(),
            latest_version: latest.to_string(),
            changelog: "notes".to_string(),
            icon: None,
            icon_bg: None,
        })
    }

    fn sample_rule(id: &str, is_frozen: bool, is_hidden: bool) -> UpdateRule {
        UpdateRule {
            app_id: id.to_string(),
            skipped_version: None,
            is_frozen,
            is_hidden,
            updated_at: 100,
        }
    }

    #[test]
    fn node_global_packages_are_never_version_editable() {
        for pm in ["npm", "pnpm", "yarn", "bun", "NPM"] {
            let empty_ver = sample_installed("acme/cli", "cli", "", VersionSource::Manual, pm, 100);
            assert!(
                !is_installed_version_editable(&empty_ver),
                "{pm} must not be editable even when version is empty"
            );
            let manual_ver =
                sample_installed("acme/cli", "cli", "1.0.0", VersionSource::Manual, pm, 100);
            assert!(!is_installed_version_editable(&manual_ver));
        }

        let auto_nonempty = sample_installed(
            "acme/win",
            "Win",
            "1.2.3",
            VersionSource::Auto,
            "portable_zip",
            100,
        );
        assert!(!is_installed_version_editable(&auto_nonempty));

        let auto_empty = sample_installed(
            "acme/win",
            "Win",
            "   ",
            VersionSource::Auto,
            "portable_zip",
            100,
        );
        assert!(is_installed_version_editable(&auto_empty));

        let probed = sample_installed(
            "acme/win",
            "Win",
            "1.2.3",
            VersionSource::Probed,
            "portable_zip",
            100,
        );
        assert!(is_installed_version_editable(&probed));
    }

    #[test]
    fn filter_tabs_counts_match_visible_rows_one_to_one_and_handle_case_variants() {
        let installed = vec![
            sample_installed(
                "Acme/Alpha",
                "Alpha",
                "1.0",
                VersionSource::Auto,
                "msi",
                300,
            ),
            sample_installed(
                "acme/beta",
                "Beta",
                "1.0",
                VersionSource::Manual,
                "portable_zip",
                200,
            ),
            sample_installed(
                "acme/gamma",
                "Gamma",
                "1.0",
                VersionSource::Auto,
                "portable_zip",
                100,
            ),
            sample_installed(
                "acme/delta",
                "Delta",
                "1.0",
                VersionSource::Auto,
                "portable_zip",
                50,
            ),
        ];
        // Case variants in rules and updates normalize via canonical_lookup_id
        let rules = build_rules_map(&[
            sample_rule("ACME/BETA", true, false),
            sample_rule("acme/GAMMA", false, true),
        ]);
        let updates = build_updates_map(&[
            sample_update("acme/alpha", "1.0", "2.0"),
            sample_update("acme/beta", "1.0", "2.0"),
            sample_update("ACME/GAMMA", "1.0", "2.0"),
        ]);
        let catalog = CatalogStore::new();

        for query in ["", "a", "alpha", "beta"] {
            let searched: Vec<InstalledApp> = installed
                .iter()
                .filter(|a| matches_installed_search(a, &catalog, query))
                .cloned()
                .collect();
            let stats = compute_installed_stats(&searched, &rules, &updates);

            let all_rows = filter_and_sort_installed_apps(
                &installed,
                &catalog,
                &rules,
                &updates,
                InstalledFilterTabId::All,
                query,
                InstalledSortOrder::Recent,
            );
            let upd_rows = filter_and_sort_installed_apps(
                &installed,
                &catalog,
                &rules,
                &updates,
                InstalledFilterTabId::Updatable,
                query,
                InstalledSortOrder::Recent,
            );
            let frz_rows = filter_and_sort_installed_apps(
                &installed,
                &catalog,
                &rules,
                &updates,
                InstalledFilterTabId::Frozen,
                query,
                InstalledSortOrder::Recent,
            );

            assert_eq!(stats.all_count, all_rows.len(), "query={query:?}");
            assert_eq!(stats.updatable_count, upd_rows.len(), "query={query:?}");
            assert_eq!(stats.frozen_count, frz_rows.len(), "query={query:?}");
        }

        // Updatable excludes frozen (beta) and hidden (gamma), leaving only alpha
        let updatable = select_updatable_installed(&installed, &rules, &updates);
        assert_eq!(updatable.len(), 1);
        assert!(Arc::ptr_eq(&updatable[0], &updates["acme/alpha"]));
        assert_eq!(updatable[0].app_id, "acme/alpha");
    }

    #[gpui::test]
    fn search_uses_current_catalog_names_without_narrowing_update_all(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::frame_trace;
        cx.update(|cx| {
            let mut store = crate::stores::AppStore::new(cx);
            let app = sample_installed("ACME/a", "Old", "1", VersionSource::Manual, "msi", 1);
            let other = sample_installed("acme/b", "Other", "1", VersionSource::Manual, "msi", 2);
            store.library.set_installed_apps(vec![app, other]);
            store.library.updates = vec![
                sample_update("acme/a", "1", "2"),
                sample_update("acme/b", "1", "2"),
            ];
            let mut catalog_app: AppSummary = serde_json::from_str(
                r#"{"id":"acme/a","name":"New Name","owner":"acme","repo":"a","icon":"",
                    "icon_bg":"","description":"","stars":0,"forks":0,"license":"",
                    "latest_version":"","category":"","category_name":"","is_verified":false,
                    "platforms":["windows"]}"#,
            )
            .unwrap();
            frame_trace::enable_for_test();
            store
                .catalog
                .set_full_catalog_apps(vec![catalog_app.clone()]);
            assert_eq!(store.sidebar_updates_count(), 2);
            for (name, expected) in [("New Name", 1), ("Renamed", 0)] {
                catalog_app.core.name = name.into();
                store
                    .catalog
                    .set_full_catalog_apps(vec![catalog_app.clone()]);
                assert_eq!(store.sidebar_updates_count(), 2);
                frame_trace::reset();
                let catalog = &store.catalog;
                let installed = store.filtered_installed_apps();
                let rules = build_rules_map(&store.library.update_rules);
                let updates = build_updates_map(&store.filtered_updates());
                let matched = filter_and_sort_installed_apps(
                    &installed,
                    catalog,
                    &rules,
                    &updates,
                    InstalledFilterTabId::All,
                    "new name",
                    InstalledSortOrder::Name,
                );
                assert_eq!(
                    compute_installed_stats(&matched, &rules, &updates).updatable_count,
                    expected
                );
                assert_eq!(
                    select_updatable_installed(&installed, &rules, &updates).len(),
                    2
                );
                assert_eq!(
                    (
                        frame_trace::value("build.catalog"),
                        frame_trace::value("build.platform")
                    ),
                    (0, 0)
                );
            }
        });
    }

    #[test]
    fn hidden_tab_lists_only_hidden_apps_and_scopes_platform_report() {
        let installed = vec![
            sample_installed(
                "acme/alpha",
                "Alpha",
                "1.0",
                VersionSource::Manual,
                "msi",
                10,
            ),
            sample_installed(
                "acme/gamma",
                "Gamma",
                "1.0",
                VersionSource::Manual,
                "msi",
                20,
            ),
        ];
        let rules = build_rules_map(&[sample_rule("acme/gamma", false, true)]);
        let updates = HashMap::new();
        let catalog = CatalogStore::new();

        let stats = compute_installed_stats(&installed, &rules, &updates);
        assert_eq!((stats.all_count, stats.hidden_count), (1, 1));

        let hidden_rows = filter_and_sort_installed_apps(
            &installed,
            &catalog,
            &rules,
            &updates,
            InstalledFilterTabId::Hidden,
            "",
            InstalledSortOrder::Recent,
        );
        assert_eq!(hidden_rows.len(), 1);
        assert_eq!(hidden_rows[0].app_id, "acme/gamma");
        assert_eq!(
            InstalledFilterTabId::from_key("hidden"),
            InstalledFilterTabId::Hidden
        );

        let scope_hidden =
            select_platform_scope_apps(&installed, &rules, InstalledFilterTabId::Hidden);
        assert_eq!(scope_hidden.len(), 1);
        assert_eq!(scope_hidden[0].app_id, "acme/gamma");
        for tab in [InstalledFilterTabId::All, InstalledFilterTabId::Downloads] {
            let scope = select_platform_scope_apps(&installed, &rules, tab);
            assert_eq!(scope.len(), 1);
            assert_eq!(scope[0].app_id, "acme/alpha");
        }
    }
}

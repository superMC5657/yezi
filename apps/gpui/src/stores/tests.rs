//! `stores` 全域单元测试与 GPUI headless 集成测试。

use super::*;
use crate::app_runtime::{
    build_tokio_runtime, spawn_core_event_pump, spawn_core_event_pump_with_stream, YeziGlobal,
};
use crate::i18n::Locale;
use crate::test_support::wait_until;
use crate::theme::{self, NoticeTone};
use gpui::TestAppContext;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use yezi_core::db::CustomAppEntry;
use yezi_core::events::{CoreEvent, EventHub, UpdateCheckFinished, UpdateCheckProgress};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::github::models::CatalogItem;
use yezi_core::icons::{IconFetchCtx, IconReadyPayload};
use yezi_core::models::{
    AppCore, AppSummary, DownloadProgressPayload, HostQuotaEvent, InstalledApp, UpdateItem,
    UpdateRule, VersionSource, WatchUpdatedPayload,
};
use yezi_core::oauth::OAuthUser;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

pub(super) fn make_summary(id: &str, platforms: &[&str]) -> AppSummary {
    let mut parts = id.splitn(2, '/');
    let owner = parts.next().unwrap_or("acme").to_string();
    let repo = parts.next().unwrap_or(id).to_string();
    AppSummary {
        core: AppCore {
            id: id.to_string(),
            name: repo.clone(),
            description_en: Some(format!("{repo} english desc")),
            owner,
            repo,
            icon: String::new(),
            icon_bg: String::new(),
            description: format!("{id} description"),
            stars: 42,
            forks: 5,
            license: "MIT".to_string(),
            latest_version: "v1.0.0".to_string(),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: Some("https://example.com".to_string()),
            platforms: platforms.iter().map(|s| (*s).to_string()).collect(),
            is_cataloged: Some(true),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    }
}

pub(super) fn make_installed(id: &str, method: &str) -> InstalledApp {
    InstalledApp {
        app_id: id.to_string(),
        app_name: id.to_string(),
        version: "v1.0.0".to_string(),
        version_source: VersionSource::Auto,
        installed_at: 1_700_000_000,
        install_method: method.to_string(),
        install_scope: None,
        install_path: "C:\\apps\\test".to_string(),
        asset_name: "app.zip".to_string(),
        asset_sha256: "abc".to_string(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }
}

pub(super) fn make_update(id: &str) -> UpdateItem {
    UpdateItem {
        release_target: None,
        app_id: id.to_string(),
        app_name: id.to_string(),
        current_version: "v1.0.0".to_string(),
        latest_version: "v2.0.0".to_string(),
        changelog: "notes".to_string(),
        icon: None,
        icon_bg: None,
    }
}

pub(super) fn make_custom_entry(
    id: &str,
    status: &str,
    archived: bool,
    platforms: &[&str],
) -> CustomAppEntry {
    let mut parts = id.splitn(2, '/');
    let owner = parts.next().unwrap_or("acme").to_string();
    let repo = parts.next().unwrap_or(id).to_string();
    CustomAppEntry {
        can_delete_archive: false,
        version_token: "version".into(),
        id: id.to_string(),
        item: CatalogItem {
            release_repo: None,
            id: id.to_string(),
            name: repo.clone(),
            owner,
            repo,
            icon: String::new(),
            icon_bg: String::new(),
            description: "custom desc".to_string(),
            description_en: None,
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: Vec::new(),
            alternatives: Vec::new(),
            default_version: "v1.0.0".to_string(),
            added_at: None,
            released_at: None,
            license: "MIT".to_string(),
            stars: 10,
            forks: 1,
            is_verified: false,
            homepage: Some("https://example.com".to_string()),
            install_dirs: Vec::new(),
            search_subdirs: Vec::new(),
            publishers: Vec::new(),
            platforms: platforms.iter().map(|s| (*s).to_string()).collect(),
            identifiers: HashMap::new(),
        },
        status: status.to_string(),
        pr_url: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        archived,
    }
}

pub(super) fn make_test_core(
    dir: &std::path::Path,
) -> (Arc<tokio::runtime::Runtime>, Arc<CoreRuntime>) {
    let tokio = build_tokio_runtime().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);
    (tokio, core)
}

#[test]
fn platform_filter_empty_set_and_json_persistence_parity() {
    assert_eq!(PLATFORM_IDS.len(), 6);
    assert_eq!(parse_selected_platforms_json(None), PlatformId::all_set());
    assert_eq!(
        parse_selected_platforms_json(Some("")),
        PlatformId::all_set()
    );
    assert_eq!(
        parse_selected_platforms_json(Some("{bad-json")),
        PlatformId::all_set()
    );
    assert_eq!(
        parse_selected_platforms_json(Some(r#""just-a-string""#)),
        PlatformId::all_set()
    );

    // 合法空数组 `[]` 保持为空集，不回退全选
    assert!(parse_selected_platforms_json(Some("[]")).is_empty());
    // 仅含未知平台名的合法数组也保持为空集
    assert!(parse_selected_platforms_json(Some(r#"["amigaos"]"#)).is_empty());
    assert_eq!(
        parse_selected_platforms_json(Some(r#"["WINDOWS","amigaos","Ios"]"#)),
        BTreeSet::from([PlatformId::Windows, PlatformId::Ios])
    );

    // 逐个取消勾选全部 6 平台可达到合法空集合 `∅`
    let mut current = PlatformId::all_set();
    for id in PLATFORM_IDS {
        current = toggle_platform_set(&current, id);
    }
    assert!(current.is_empty());
    assert_eq!(serialize_selected_platforms_json(&current), "[]");

    // 任意平台下 `∅` 均不匹配，哪怕是未确认的 loading 行也不穿透
    let resolved_other = HashSet::from(["acme/other".to_string()]);
    assert!(!match_platform_set(&["windows".into()], &current));
    assert!(!match_platform_set(&[], &current));
    assert!(!match_platform_set_with_loading(
        Some("acme/loading"),
        &[],
        &current,
        &resolved_other
    ));
    assert!(!match_platform_set_with_loading(
        Some("acme/other"),
        &[],
        &current,
        &resolved_other
    ));
}

#[test]
fn platform_load_state_three_states_and_loading_filter_rules() {
    let resolved_other = HashSet::from(["acme/other".to_string()]);
    assert_eq!(
        platform_load_state(Some("acme/win"), &["windows".into()], &resolved_other),
        PlatformLoadState::Known
    );
    assert_eq!(
        platform_load_state(Some("acme/loading"), &[], &resolved_other),
        PlatformLoadState::Loading
    );
    assert_eq!(
        platform_load_state(Some("Acme/Other"), &[], &resolved_other),
        PlatformLoadState::ConfirmedOther
    );

    // 非空平台选集下：loading 行恒放行，已确认 other 仅匹配 Other 桶
    let win_only = BTreeSet::from([PlatformId::Windows]);
    assert!(match_platform_set_with_loading(
        Some("acme/loading"),
        &[],
        &win_only,
        &resolved_other
    ));
    assert!(!match_platform_set_with_loading(
        Some("acme/other"),
        &[],
        &win_only,
        &resolved_other
    ));
    let other_only = BTreeSet::from([PlatformId::Other]);
    assert!(match_platform_set_with_loading(
        Some("acme/other"),
        &[],
        &other_only,
        &resolved_other
    ));

    // `select_platform_counts`：loading 行不计入 `other` 桶，已确认 other 计入
    let apps = vec![
        make_summary("acme/win", &["windows", "linux"]),
        make_summary("acme/loading", &[]),
        make_summary("acme/other", &[]),
    ];
    let counts = select_platform_counts(&apps, &resolved_other);
    assert_eq!(counts.windows, 1);
    assert_eq!(counts.linux, 1);
    assert_eq!(counts.other, 1);
}

#[test]
fn search_query_never_trims_full_catalog_favorites_or_installed_counts() {
    let mut catalog = CatalogStore::new();
    let vlc = make_summary("VideoLAN/VLC", &["windows", "linux"]);
    let tool = make_summary("acme/tool", &["windows"]);
    let mac = make_summary("acme/mac-app", &["macos"]);
    catalog.set_full_catalog_apps(vec![vlc.clone(), tool.clone(), mac.clone()]);

    // 模拟顶栏搜索 "vlc"：仅更新 `search_local_apps` 与 `search_query`
    catalog.set_search_query("vlc");
    catalog.set_search_local_apps(vec![vlc]);

    assert_eq!(catalog.full_merged_catalog_apps.len(), 3);
    assert_eq!(catalog.search_merged_apps().len(), 1);
    assert_eq!(catalog.search_merged_apps()[0].core.id, "VideoLAN/VLC");

    // 收藏计数基于全量合并目录（+ 未收录水合池），不受顶栏搜索词裁剪
    let favorites = BTreeSet::from([
        canonical_lookup_id("videolan/vlc"),
        canonical_lookup_id("ACME/MAC-APP"),
        canonical_lookup_id("uncataloged/extra"),
    ]);
    let extra = vec![make_summary("uncataloged/extra", &["linux"])];
    let all_platforms = PlatformId::all_set();
    let resolved_other = HashSet::new();

    assert_eq!(
        sidebar_favorites_count(
            &favorites,
            &catalog.full_merged_catalog_apps,
            &extra,
            &all_platforms,
            &resolved_other
        ),
        3
    );

    let linux_only = BTreeSet::from([PlatformId::Linux]);
    assert_eq!(
        sidebar_favorites_count(
            &favorites,
            &catalog.full_merged_catalog_apps,
            &extra,
            &linux_only,
            &resolved_other
        ),
        2
    );
}

#[test]
fn sidebar_updates_count_excludes_frozen_hidden_and_respects_platform_fallback_chain() {
    let catalog = vec![make_summary("Acme/InCatalog", &["windows"])];
    let apps_by_id = build_apps_by_id(&catalog);

    // 隐藏目录项不在 `full_merged_catalog_apps`，经 `get_cached_app_details_batch` 缓存水合恢复真实平台
    let mut cached_details = HashMap::new();
    cached_details.insert(
        canonical_lookup_id("acme/hidden-from-catalog"),
        make_summary("acme/hidden-from-catalog", &["macos"]),
    );

    let installed = vec![
        make_installed("acme/incatalog", "portable_zip"),
        make_installed("acme/hidden-from-catalog", "dmg"),
        make_installed("acme/frozen", "msi"),
        make_installed("acme/hidden-rule", "msi"),
        make_installed("acme/uncataloged-linux", "deb"),
    ];

    let updates = [
        make_update("Acme/InCatalog"),
        make_update("acme/hidden-from-catalog"),
        make_update("ACME/FROZEN"),
        make_update("acme/hidden-rule"),
        make_update("acme/uncataloged-linux"),
        // 无对应已装行的孤立更新项不计入
        make_update("acme/orphan"),
    ]
    .map(Arc::new);

    let rules = vec![
        UpdateRule {
            app_id: "acme/frozen".to_string(),
            skipped_version: None,
            is_frozen: true,
            is_hidden: false,
            updated_at: 1,
        },
        UpdateRule {
            app_id: "acme/hidden-rule".to_string(),
            skipped_version: None,
            is_frozen: false,
            is_hidden: true,
            updated_at: 1,
        },
    ];

    let all_platforms = PlatformId::all_set();
    let resolved_other = HashSet::new();
    // 全部平台下：InCatalog + hidden-from-catalog + uncataloged-linux = 3（排除 frozen & hidden-rule & orphan）
    assert_eq!(
        sidebar_updates_count(&SidebarUpdatesInput {
            installed_apps: &installed,
            updates: &updates,
            rules: &rules,
            apps_by_id: &apps_by_id,
            cached_details_by_id: &cached_details,
            selected: &all_platforms,
            resolved_other_ids: &resolved_other,
            host: PlatformId::Windows,
        },),
        3
    );

    // 仅选 Windows：仅 InCatalog（`deb` 回退 Linux，`hidden-from-catalog` 回退 macOS）
    let win_only = BTreeSet::from([PlatformId::Windows]);
    assert_eq!(
        sidebar_updates_count(&SidebarUpdatesInput {
            installed_apps: &installed,
            updates: &updates,
            rules: &rules,
            apps_by_id: &apps_by_id,
            cached_details_by_id: &cached_details,
            selected: &win_only,
            resolved_other_ids: &resolved_other,
            host: PlatformId::Windows,
        },),
        1
    );

    // 仅选 macOS：仅 `hidden-from-catalog`（来自 cached_details，不回退宿主 Windows）
    let mac_only = BTreeSet::from([PlatformId::Macos]);
    assert_eq!(
        sidebar_updates_count(&SidebarUpdatesInput {
            installed_apps: &installed,
            updates: &updates,
            rules: &rules,
            apps_by_id: &apps_by_id,
            cached_details_by_id: &cached_details,
            selected: &mac_only,
            resolved_other_ids: &resolved_other,
            host: PlatformId::Windows,
        },),
        1
    );

    // 空平台集合 `∅`：任何未收录/隐藏已装应用均不穿透，严格为 0
    let empty = BTreeSet::new();
    assert_eq!(
        sidebar_updates_count(&SidebarUpdatesInput {
            installed_apps: &installed,
            updates: &updates,
            rules: &rules,
            apps_by_id: &apps_by_id,
            cached_details_by_id: &cached_details,
            selected: &empty,
            resolved_other_ids: &resolved_other,
            host: PlatformId::Windows,
        },),
        0
    );
    assert!(select_platform_filtered_installed(
        &installed,
        &resolve_installed_platform_rows(
            &installed,
            &apps_by_id,
            &cached_details,
            PlatformId::Windows
        ),
        &empty,
        &resolved_other
    )
    .is_empty());
}

#[test]
fn sidebar_pending_count_equals_draft_plus_to_submit_plus_submitted() {
    let entries = vec![
        make_custom_entry("acme/draft-win", "draft", false, &["windows"]),
        make_custom_entry("acme/collected-win", "collected", false, &["windows"]),
        make_custom_entry(
            "acme/legacy-collected-mac",
            "local_collected",
            false,
            &["macos"],
        ),
        make_custom_entry("acme/submitted-linux", "submitted", false, &["linux"]),
        make_custom_entry("acme/archived-win", "submitted", true, &["windows"]),
    ];

    let all = PlatformId::all_set();
    let groups_all = select_pending_group_counts(&entries, &all);
    assert_eq!(groups_all.draft, 1);
    assert_eq!(groups_all.to_submit, 2);
    assert_eq!(groups_all.submitted, 1);
    assert_eq!(groups_all.archived, 1);
    assert_eq!(
        sidebar_pending_count(&entries, &all),
        groups_all.draft + groups_all.to_submit + groups_all.submitted
    );
    assert_eq!(sidebar_pending_count(&entries, &all), 4);

    let win = BTreeSet::from([PlatformId::Windows]);
    let groups_win = select_pending_group_counts(&entries, &win);
    assert_eq!(groups_win.draft, 1);
    assert_eq!(groups_win.to_submit, 1);
    assert_eq!(groups_win.submitted, 0);
    assert_eq!(groups_win.archived, 1);
    assert_eq!(sidebar_pending_count(&entries, &win), 2);

    let empty = BTreeSet::new();
    assert_eq!(sidebar_pending_count(&entries, &empty), 0);
}

#[test]
fn catalog_merge_preserves_blue_priority_local_marks_and_forge_isolation() {
    let mut verified_remote = make_summary("acme/verified", &["windows"]);
    verified_remote.core.is_verified = true;
    let unverified_remote = make_summary("acme/unverified", &["linux"]);

    let local_entries = [
        make_custom_entry("acme/verified", "collected", false, &["windows"]),
        make_custom_entry("acme/unverified", "submitted", false, &["linux"]),
        make_custom_entry("acme/local-only", "collected", false, &["macos"]),
        make_custom_entry("acme/archived", "collected", true, &["windows"]),
    ];
    let local_summaries: Vec<AppSummary> = local_entries
        .iter()
        .filter(|e| !e.archived && is_local_library_status(Some(e.status.as_str())))
        .map(custom_entry_to_summary)
        .collect();

    let merged = select_merged_catalog_apps(
        &[verified_remote, unverified_remote],
        &local_summaries,
        true,
        None,
    );
    assert_eq!(merged.len(), 3);
    // 蓝标优先：verified 不叠加 source=local
    assert!(merged[0].core.is_verified);
    assert_eq!(merged[0].core.source, None);
    // 未验证远端行叠加本地 submitted 标记
    assert_eq!(merged[1].core.source.as_deref(), Some("local"));
    assert_eq!(merged[1].core.status.as_deref(), Some("submitted"));
    // 本地新增行保留 added_at 与 source=local
    assert_eq!(merged[2].core.id, "acme/local-only");
    assert_eq!(merged[2].core.source.as_deref(), Some("local"));
    assert_eq!(merged[2].core.added_at.as_deref(), Some("2023-11-14"));

    // 搜索词过滤本地补位行
    let searched = select_merged_catalog_apps(&[], &local_summaries, true, Some("local-only"));
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].core.id, "acme/local-only");

    // 非 GitHub Forge 不与同名 GitHub 碰撞
    let catalog_ids = build_catalog_id_set(&[make_summary("foo/bar", &["windows"])]);
    let mut codeberg_row = make_summary("codeberg:foo/bar", &["linux"]);
    codeberg_row.core.forge = Some("codeberg".to_string());
    codeberg_row.core.is_cataloged = None;
    let annotated = annotate_is_cataloged(&codeberg_row, &catalog_ids, Some(&HashMap::new()));
    assert_eq!(annotated.core.is_cataloged, Some(false));
}

#[test]
fn online_catalog_stamp_waits_for_the_library_and_clears_stale_local_rows() {
    let mut row = make_summary("org/app", &["linux"]);
    row.core.source = Some("local".into());
    row.core.status = Some("collected".into());
    let mut catalog = CatalogStore::default();
    let annotate = |c: &CatalogStore| c.annotate_online(std::slice::from_ref(&row)).remove(0).core;
    assert_eq!(annotate(&catalog).source.as_deref(), Some("local"));
    catalog.sync_local_library_from_entries(&[]);
    let deleted = annotate(&catalog);
    assert_eq!(deleted.is_cataloged, Some(false));
    assert_eq!((deleted.source, deleted.status), (None, None));
    let ids = HashSet::from([row.core.id.clone()]);
    let remote = annotate_is_cataloged(&row, &ids, Some(&HashMap::new())).core;
    assert_eq!(remote.source.as_deref(), Some("remote"));
    assert_eq!(remote.status, None);
    assert_eq!(remote.is_cataloged, Some(true));
}

#[test]
fn navigation_and_view_platform_counts_slot_reset_on_switch() {
    let mut nav = NavigationStore::new();
    assert_eq!(nav.current_view, ViewType::Home);
    assert_eq!(VIEW_TYPES.len(), 10);
    assert!(!nav.navigate_str("trens"));
    assert_eq!(nav.current_view, ViewType::Home);
    assert!(nav.navigate_str("updates"));
    assert_eq!(nav.current_view, ViewType::Installed);
    assert_eq!(nav.consume_view_focus(), Some(ViewFocus::Updates));

    nav.save_scroll_offset(ViewType::Trends, 320.0);
    assert_eq!(nav.scroll_offset(ViewType::Trends, false), 320.0);
    nav.save_scroll_offset(ViewType::Home, 240.0);
    assert_eq!(nav.scroll_offset(ViewType::Home, true), 0.0);
    assert_eq!(nav.scroll_offset(ViewType::Home, false), 240.0);

    let mut pf = PlatformFilterStore::new();
    let custom_counts = PlatformCounts {
        macos: 7,
        ..Default::default()
    };
    pf.report_view_counts(ViewType::Latest, ViewType::Latest, Some(custom_counts));
    let catalog_counts = PlatformCounts {
        windows: 99,
        ..Default::default()
    };
    assert_eq!(
        pf.effective_sidebar_counts(ViewType::Latest, catalog_counts, None),
        custom_counts
    );

    // 切换视图自动清空槽位并回落全库分布
    pf.clear_view_counts_on_switch();
    assert!(pf.view_platform_counts.is_none());
    assert_eq!(
        pf.effective_sidebar_counts(ViewType::Home, catalog_counts, None),
        catalog_counts
    );
}

#[gpui::test]
async fn app_store_handles_all_10_core_events_and_8_app_events(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    core.social().watch_app("acme/watched").unwrap();

    // 写入一条已装记录与 cached_updates 供 `UpdateCheckFinished` 整表替换验证
    {
        let db = core.state.db().unwrap();
        for id in ["acme/final-update", "acme/found-live"] {
            let mut app = make_installed(id, "portable_zip");
            let file = dir.path().join(id.rsplit('/').next().unwrap());
            std::fs::write(&file, b"fixture").unwrap();
            app.install_path = file.to_string_lossy().into_owned();
            db.save_installed_app(&app).unwrap();
        }
        db.save_update_check(&yezi_core::db::UpdateCheckRow {
            item: yezi_core::models::UpdateItem {
                release_target: None,
                app_id: "acme/final-update".to_string(),
                app_name: "Final Update".to_string(),
                current_version: "v1.0.0".to_string(),
                latest_version: "v3.0.0".to_string(),
                changelog: "final".to_string(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 1_700_000_000,
        })
        .unwrap();
    }

    let seen_app_events: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen_app_events);

    let (store, _pump) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        let pump = spawn_core_event_pump(cx);
        let store = AppStore::init(cx);
        cx.subscribe(&store, move |_, ev: &AppEvent, _| {
            seen_clone.lock().unwrap().push(ev.event_name());
        })
        .detach();
        (store, pump)
    });

    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    // 创建真实本地图标文件用于 IconReady 校验
    let icon_path = dir.path().join("ready.png");
    std::fs::write(&icon_path, b"png").unwrap();

    // 1. 触发全量 10 类 CoreEvent
    core.events.emit(CoreEvent::QuotaUpdated(HostQuotaEvent {
        resource: Default::default(),
        host: "github.com".to_string(),
        rate_limit_remaining: Some(4200),
        rate_limit_limit: Some(5000),
        revision: 0,
        rate_limit_reset: Some(1_700_000_999),
    }));
    // 核心先提交公开提醒再推送事件，凭据失效后可从数据库恢复。
    core.state
        .db()
        .unwrap()
        .set_watch_notified("acme/watched", "v2.1.0", 1_700_000_001)
        .unwrap();
    core.events
        .emit(CoreEvent::WatchUpdated(WatchUpdatedPayload {
            app_id: "acme/watched".to_string(),
            version: "v2.1.0".to_string(),
        }));
    core.events.emit(CoreEvent::OAuthExpired);
    core.events.emit(CoreEvent::AffinityUpdated);
    core.events.emit(CoreEvent::CatalogSynced);
    core.events.emit(CoreEvent::IconReady(IconReadyPayload {
        id: "acme/icon-app".to_string(),
        path: icon_path.clone(),
        url: "https://cdn.simpleicons.org/icon-app".to_string(),
        level: 2,
        via: "live".to_string(),
        context: IconFetchCtx::Search {
            search_id: "s1".to_string(),
            gen: 1,
        },
    }));
    core.events
        .emit(CoreEvent::DownloadProgress(DownloadProgressPayload {
            attempt_id: None,
            task_id: "acme/dl-app".to_string(),
            downloaded_bytes: 512,
            total_bytes: 1024,
            speed_bytes_per_sec: 256,
            state: yezi_core::models::DownloadState::Downloading,
            message: None,
            file_name: Some("dl.zip".to_string()),
        }));
    core.events
        .emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
            checked: 0,
            total: 3,
            app_id: String::new(),
            app_name: String::new(),
        }));
    core.events
        .emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
            checked: 1,
            total: 3,
            app_id: "acme/checking".to_string(),
            app_name: "Checking".to_string(),
        }));
    let found = Arc::new(make_update("acme/found-live"));
    core.events.emit(CoreEvent::UpdateItemFound(found.clone()));

    // 校验 UpdateCheckFinished 前中间态保留流式进度与增量项
    wait_until(cx, |cx| {
        let s = store.read(cx);
        s.library.is_checking_updates
            && s.library
                .watch_notifications
                .iter()
                .any(|row| row.app_id == "acme/watched" && row.version == "v2.1.0")
            && s.library.host_quotas.contains_key("github.com")
            && s.downloads.get("acme/dl-app").is_some()
            && s.library
                .updates
                .iter()
                .any(|u| u.app_id == "acme/found-live")
    });

    cx.read(|cx| {
        let s = store.read(cx);
        assert_eq!(
            s.library
                .host_quotas
                .get("github.com")
                .and_then(|q| q.rate_limit_remaining),
            Some(4200)
        );
        assert_eq!(s.library.watch_notifications.len(), 1);
        assert!(s.library.updates.iter().any(|row| Arc::ptr_eq(row, &found)));
        assert!(s.library.is_checking_updates);
        assert_eq!(
            s.downloads.get("acme/dl-app").map(|t| (
                t.downloaded_bytes,
                t.speed_bytes_per_sec,
                t.status
            )),
            Some((512, 256, DownloadTaskStatus::Downloading))
        );
        let icon_store = s.icon_store().unwrap();
        assert_eq!(
            icon_store.read(cx).resolved_path("acme/icon-app"),
            Some(&icon_path)
        );
    });

    // 发出 UpdateCheckFinished：清空进度并以 get_cached_updates 整体替换
    core.events
        .emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: 3,
            total_found: 1,
        }));
    wait_until(cx, |cx| {
        let library = &store.read(cx).library;
        !library.is_checking_updates
            && library.updates.len() == 1
            && library.updates[0].app_id == "acme/final-update"
    });

    cx.read(|cx| {
        let s = store.read(cx);
        assert!(!s.library.is_checking_updates);
        assert!(s.library.update_check_progress.is_none());
        assert_eq!(s.library.updates.len(), 1);
        assert_eq!(s.library.updates[0].app_id, "acme/final-update");
    });

    // 2. 分发全部 8 类 AppEvent 并验证订阅者完整收到
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.toggle_platform(PlatformId::Macos, cx);
            assert!(!s
                .platform_filter
                .selected_platforms
                .contains(&PlatformId::Macos));

            s.trigger_app_event(
                AppEvent::CustomAppsChanged {
                    app_id: Some("acme/optimistic".to_string()),
                },
                cx,
            );
            s.trigger_app_event(AppEvent::DataImported, cx);
            s.trigger_app_event(AppEvent::OAuthChanged, cx);
            s.trigger_app_event(AppEvent::detail_cache_invalidate("acme/detail"), cx);
            s.trigger_app_event(AppEvent::toast("hello toast", NoticeTone::Success), cx);
            s.trigger_app_event(AppEvent::ResetPlatformFilter, cx);
            s.trigger_app_event(AppEvent::CatalogSynced, cx);
            s.trigger_app_event(AppEvent::AffinityUpdated, cx);

            assert_eq!(s.platform_filter.selected_platforms, PlatformId::all_set());
            assert!(s.library.has_custom_id("acme/optimistic"));
        });
    });
    cx.run_until_parked();

    let events = seen_app_events.lock().unwrap().clone();
    for expected in [
        "yezi:custom-apps-changed",
        "yezi:data-imported",
        "yezi:oauth-changed",
        "yezi:detail-cache-invalidate",
        "yezi:toast",
        "yezi:reset-platform-filter",
        "yezi:catalog-synced",
        "yezi:affinity-updated",
    ] {
        assert!(
            events.contains(&expected),
            "missing AppEvent {expected} in {events:?}"
        );
    }
}

#[gpui::test]
async fn core_event_pump_mixed_batch_matches_individual_updates(cx: &mut TestAppContext) {
    use crate::frame_trace;
    use gpui::AppContext as _;
    use yezi_core::models::DownloadState::*;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let progress = |id: &str, state, bytes| {
        CoreEvent::DownloadProgress(DownloadProgressPayload {
            attempt_id: None,
            task_id: id.into(),
            downloaded_bytes: bytes,
            total_bytes: 100,
            speed_bytes_per_sec: 5,
            state,
            message: (bytes == 10).then(|| "mirror".into()),
            file_name: (bytes == 10).then(|| "stream.zip".into()),
        })
    };
    let events = [
        progress("ACME/a", Downloading, 10),
        progress("acme/b", Downloading, 10),
        CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
            checked: 1,
            total: 2,
            app_id: "acme/a".into(),
            app_name: "A".into(),
        }),
        progress("acme/a", Cancelled, 20),
        progress("acme/b", Verified, 100),
        CoreEvent::UpdateItemFound(Arc::new(make_update("acme/b"))),
        progress("acme/a", Downloading, 30),
        progress("acme/b", Installing, 100),
        CoreEvent::OAuthExpired,
        progress("acme/b", Error, 100),
        CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: 2,
            total_found: 1,
        }),
    ];
    let tx = yezi_core::events::EventHub::new(16);
    let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
    let (single, batch, single_events, batch_events) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        let single = cx.new(|cx| AppStore::new(cx));
        let batch = AppStore::init(cx);
        YeziGlobal::init(cx, core.clone(), tokio);
        let mut setup = |store: &gpui::Entity<AppStore>| {
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "test".into(),
                    avatar_url: String::new(),
                    has_list_scope: false,
                    has_org_scope: false,
                    is_expired: false,
                });
                for id in ["acme/a", "acme/b"] {
                    s.downloads.begin_task(
                        id,
                        DownloadTaskMode::Update,
                        Some("chosen.zip"),
                        None,
                        DownloadTaskMeta::default(),
                    );
                }
            });
            let observed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let effects = observed.clone();
            cx.subscribe(store, move |_, ev: &AppEvent, _| {
                effects.borrow_mut().push(ev.clone())
            })
            .detach();
            observed
        };
        let a = setup(&single);
        let b = setup(&batch);
        (single, batch, a, b)
    });
    for event in events {
        cx.update(|cx| single.update(cx, |s, cx| s.handle_core_event(&event, cx)));
        tx.emit(event);
    }
    drop(tx);
    frame_trace::enable_for_test();
    cx.update(|cx| spawn_core_event_pump_with_stream(rx, cx))
        .await;
    wait_until(cx, |cx| {
        single.read(cx).library.updates.is_empty() && batch.read(cx).library.updates.is_empty()
    });
    assert_eq!(*single_events.borrow(), *batch_events.borrow());
    assert!(matches!(batch_events.borrow().as_slice(), [
        AppEvent::DetailCacheInvalidate { app_id }, AppEvent::Toast(_), AppEvent::OAuthChanged
    ] if app_id == "acme/b"));
    cx.read(|cx| {
        let mut expected = None;
        for store in [&single, &batch] {
            let s = store.read(cx);
            assert!(s.library.oauth_user.is_none());
            assert!(s.library.updates.is_empty());
            assert!(!s.library.is_checking_updates);
            assert!(s.library.update_check_progress.is_none());
            assert_eq!(
                s.downloads.get("acme/a").unwrap().status,
                DownloadTaskStatus::Cancelled
            );
            let b = s.downloads.get("acme/b").unwrap();
            assert_eq!(b.status, DownloadTaskStatus::Error);
            assert_eq!(b.verified, Some(true));
            assert_eq!(b.asset_name, "stream.zip");
            assert_eq!(b.requested_asset.as_deref(), Some("chosen.zip"));
            assert_eq!(b.mode, DownloadTaskMode::Update);
            let mut tasks = s.downloads.tasks().to_vec();
            for t in &mut tasks {
                t.started_at_ms = 0;
                t.finished_at_ms = t.finished_at_ms.map(|_| 0);
            }
            if let Some(prev) = expected.replace(tasks.clone()) {
                assert_eq!(prev, tasks);
            }
        }
    });
    assert_eq!(frame_trace::value("derive.download_meta"), 0);
    assert_eq!(frame_trace::value("notify.store"), 1);
}

#[gpui::test]
async fn lagged_core_event_pump_preserves_terminal_downloads_in_app_store(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());

    // 在 DownloadRegistry 写入一个终态（verified）和一个进行中（downloading）任务
    let (_g_live, _rx_live) = core.state.downloads.register("acme/live");
    core.state
        .downloads
        .record_progress(&DownloadProgressPayload {
            attempt_id: None,
            task_id: "acme/live".to_string(),
            downloaded_bytes: 300,
            total_bytes: 1000,
            speed_bytes_per_sec: 120,
            state: yezi_core::models::DownloadState::Downloading,
            message: None,
            file_name: Some("live.zip".to_string()),
        });

    let (g_done, _rx_done) = core.state.downloads.register("acme/done");
    core.state
        .downloads
        .record_progress(&DownloadProgressPayload {
            attempt_id: None,
            task_id: "acme/done".to_string(),
            downloaded_bytes: 2048,
            total_bytes: 2048,
            speed_bytes_per_sec: 0,
            state: yezi_core::models::DownloadState::Verified,
            message: Some("verified".to_string()),
            file_name: Some("done.exe".to_string()),
        });
    drop(g_done);

    {
        let db = core.state.db().unwrap();
        yezi_core::oauth::save_oauth_user_snapshot(
            &db,
            &OAuthUser {
                login: "octocat".to_string(),
                avatar_url: String::new(),
                has_list_scope: true,
                has_org_scope: false,
                is_expired: false,
            },
        );
    }

    let small_hub = EventHub::new(2);
    let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &small_hub);

    let (store, _pump) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        let store = AppStore::init(cx);
        let pump = spawn_core_event_pump_with_stream(rx, cx);
        (store, pump)
    });

    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    // 溢出容量 2（淘汰前两条 OAuthExpired，保留后两条非吊销事件），制造真实 RecvError::Lagged
    small_hub.emit(CoreEvent::OAuthExpired);
    small_hub.emit(CoreEvent::OAuthExpired);
    small_hub.emit(CoreEvent::CatalogSynced);
    small_hub.emit(CoreEvent::AffinityUpdated);

    wait_until(cx, |cx| {
        let s = store.read(cx);
        s.downloads.get("acme/done").is_some() && s.downloads.get("acme/live").is_some()
    });

    cx.read(|cx| {
        let s = store.read(cx);
        let done = s
            .downloads
            .get("acme/done")
            .expect("terminal download kept");
        assert_eq!(done.status, DownloadTaskStatus::Completed);
        assert_eq!(done.verified, Some(true));
        let live = s.downloads.get("acme/live").expect("active download kept");
        assert_eq!(live.status, DownloadTaskStatus::Downloading);
        assert_eq!(
            s.library.oauth_user.as_ref().map(|u| u.login.as_str()),
            Some("octocat")
        );
    });
}

#[gpui::test]
async fn platform_filter_persists_to_ui_prefs_and_restores_across_restart(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();

    // 第一次启动：切换平台选择至 `{Windows, Linux}`，然后关闭至空集 `∅` 验证持久化
    {
        let (tokio, core) = make_test_core(dir.path());
        let store = cx.update(|cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::ZhCn);
            YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
            theme::init(cx);
            AppStore::init(cx)
        });
        cx.condition(&store, |s, _| s.is_startup_loaded()).await;

        cx.update(|cx| {
            store.update(cx, |s, cx| {
                assert_eq!(s.platform_filter.selected_platforms, PlatformId::all_set());
                s.set_selected_platforms(
                    BTreeSet::from([PlatformId::Windows, PlatformId::Linux]),
                    cx,
                );
            });
        });

        cx.update(|cx| YeziGlobal::global(cx).writes.flush(&tokio));
        let saved = core
            .settings()
            .ui_prefs_get(UI_PREF_PLATFORM_FILTER_KEY)
            .unwrap();
        assert_eq!(saved.as_deref(), Some(r#"["windows","linux"]"#));
    }

    // 第二次启动（新 CoreRuntime + 新 AppStore）：从同一 SQLite 恢复 `["windows","linux"]`
    {
        let (tokio, core) = make_test_core(dir.path());
        let store = cx.update(|cx| {
            YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
            AppStore::init(cx)
        });
        cx.condition(&store, |s, _| s.is_startup_loaded()).await;

        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(
                s.platform_filter.selected_platforms,
                BTreeSet::from([PlatformId::Windows, PlatformId::Linux])
            );
        });

        // 写空集 `[]` 并验证再次重启仍恢复空集 `∅`（不回退全选）
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.set_selected_platforms(BTreeSet::new(), cx);
            });
        });
        cx.update(|cx| YeziGlobal::global(cx).writes.flush(&tokio));
    }

    {
        let (tokio, core) = make_test_core(dir.path());
        let store = cx.update(|cx| {
            YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
            AppStore::init(cx)
        });
        cx.condition(&store, |s, _| s.is_startup_loaded()).await;

        cx.read(|cx| {
            assert!(store.read(cx).platform_filter.selected_platforms.is_empty());
        });
    }
}

#[gpui::test]
async fn local_library_write_and_set_app_hidden_refresh_catalog_and_restamp_recents(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());

    // 先写入一条最近浏览记录，验证随后收录与隐藏时自动重标
    let seed_app = "microsoft/powertoys";
    {
        let db = core.state.db().unwrap();
        db.record_app_view("acme/custom-demo").unwrap();
    }

    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    // 插入一个自定义草稿并收为本地库成员，应自动刷新 `custom_app_entries` 与 `full_merged_catalog_apps`
    let item = CatalogItem {
        release_repo: None,
        id: "acme/custom-demo".to_string(),
        name: "Custom Demo".to_string(),
        owner: "acme".to_string(),
        repo: "custom-demo".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: "custom demo".to_string(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: Vec::new(),
        alternatives: Vec::new(),
        default_version: "v1.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 1,
        forks: 0,
        is_verified: false,
        homepage: Some("https://example.com".to_string()),
        install_dirs: Vec::new(),
        search_subdirs: Vec::new(),
        publishers: Vec::new(),
        platforms: vec!["windows".to_string()],
        identifiers: HashMap::new(),
    };

    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.write_draft(
                item.clone(),
                yezi_core::services::DraftWrite::Create,
                false,
                |_, _, _| true,
                cx,
            );
        });
    });

    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .custom_app_entries
            .as_ref()
            .is_some_and(|list| list.iter().any(|e| e.id == "acme/custom-demo"))
    });

    // A genuine SQLite rollback must not leak a local alias into already-read
    // view indexes. The draft edit itself is a separate successful operation.
    cx.read(|cx| {
        let catalog = &store.read(cx).catalog;
        assert!(!catalog
            .local_alias_status()
            .contains_key("acme/custom-demo"));
        assert!(!catalog.merged_catalog_id_set().contains("acme/custom-demo"));
    });
    core.state
        .db()
        .unwrap()
        .exec_write(
            "CREATE TRIGGER fail_catalog19_collect BEFORE UPDATE OF status ON custom_apps
         WHEN NEW.id = 'acme/custom-demo' AND NEW.status = 'collected'
         BEGIN SELECT RAISE(ABORT, 'no partial collect in fixture'); END",
            [],
        )
        .unwrap();
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let callback = failed.clone();
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.write_draft(
                item.clone(),
                yezi_core::services::DraftWrite::Edit(
                    s.library
                        .custom_app_entries
                        .as_ref()
                        .unwrap()
                        .iter()
                        .find(|entry| entry.id == "acme/custom-demo")
                        .unwrap()
                        .version_token
                        .clone(),
                ),
                true,
                move |_, write, _| {
                    assert!(!write.done && write.tone == NoticeTone::Error);
                    callback.set(true);
                    true
                },
                cx,
            );
        });
    });
    wait_until(cx, |_| failed.get());
    cx.read(|cx| {
        let catalog = &store.read(cx).catalog;
        assert!(!catalog
            .local_alias_status()
            .contains_key("acme/custom-demo"));
        assert!(!catalog.merged_catalog_id_set().contains("acme/custom-demo"));
    });
    core.state
        .db()
        .unwrap()
        .exec_write("DROP TRIGGER fail_catalog19_collect", [])
        .unwrap();

    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.write_draft(
                item,
                yezi_core::services::DraftWrite::Edit(
                    s.library
                        .custom_app_entries
                        .as_ref()
                        .unwrap()
                        .iter()
                        .find(|entry| entry.id == "acme/custom-demo")
                        .unwrap()
                        .version_token
                        .clone(),
                ),
                true,
                |_, _, _| true,
                cx,
            );
        });
    });

    wait_until(cx, |cx| {
        store
            .read(cx)
            .full_merged_catalog_apps()
            .iter()
            .any(|a| a.core.id == "acme/custom-demo" && a.core.source.as_deref() == Some("local"))
    });

    cx.read(|cx| {
        let catalog = &store.read(cx).catalog;
        assert_eq!(
            catalog
                .local_alias_status()
                .get("acme/custom-demo")
                .map(String::as_str),
            Some("collected")
        );
        assert!(catalog.merged_catalog_id_set().contains("acme/custom-demo"));
    });

    // 隐藏一个内置目录应用，验证 `full_catalog_apps` 自动剔除该项
    let had_seed = cx.read(|cx| {
        store
            .read(cx)
            .catalog
            .full_catalog_apps
            .iter()
            .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
    });
    if had_seed {
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.set_app_hidden(seed_app, true, true, cx);
            });
        });
        wait_until(cx, |cx| {
            !store
                .read(cx)
                .catalog
                .full_catalog_apps
                .iter()
                .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
        });
        cx.read(|cx| {
            assert!(!store
                .read(cx)
                .catalog
                .full_catalog_apps
                .iter()
                .any(|a| canonical_lookup_id(&a.core.id) == seed_app));
        });
    }
}

#[gpui::test]
async fn lazy_backfill_platforms_confirms_cached_empty_as_other(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());

    // 在 repo_card_cache 写入一条已确认无平台（空平台）的缓存，保证 get_platforms_lite 零网络返回空平台
    {
        let db = core.state.db().unwrap();
        let mut summary = make_summary("acme/empty-uncataloged", &[]);
        summary.core.is_cataloged = Some(false);
        db.upsert_repo_card(&yezi_core::db::RepoCardUpsert {
            summary,
            confirmed_other: true,
            is_private: Some(false),
        })
        .unwrap();
    }

    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    let mut row = make_summary("acme/empty-uncataloged", &[]);
    row.core.is_cataloged = Some(false);

    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.set_online_apps(vec![row.clone()], cx);
            s.lazy_backfill_platforms(&[row], false, cx);
        });
    });

    wait_until(cx, |cx| {
        store
            .read(cx)
            .platform_filter
            .resolved_other_ids
            .contains("acme/empty-uncataloged")
    });

    cx.read(|cx| {
        let s = store.read(cx);
        assert!(s
            .platform_filter
            .resolved_other_ids
            .contains("acme/empty-uncataloged"));
        assert_eq!(
            s.platform_filter
                .platform_load_state(Some("acme/empty-uncataloged"), &[]),
            PlatformLoadState::ConfirmedOther
        );
    });
}

#[test]
fn download_store_terminal_states_and_active_protection() {
    let mut ds = DownloadStore::new();
    ds.begin_task(
        "acme/active",
        DownloadTaskMode::Install,
        Some("active.exe"),
        None,
        DownloadTaskMeta::default(),
    );
    assert_eq!(ds.active_count(), 1);
    ds.dismiss_task("acme/active");
    assert!(
        ds.get("acme/active").is_some(),
        "active task must not be dismissed"
    );
    ds.clear_finished();
    assert!(
        ds.get("acme/active").is_some(),
        "active task must not be cleared"
    );

    ds.apply_resync_snapshot(
        &[
            yezi_core::models::DownloadTask::from_progress(
                yezi_core::models::DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/unverified".to_string(),
                    downloaded_bytes: 100,
                    total_bytes: 100,
                    speed_bytes_per_sec: 0,
                    state: yezi_core::models::DownloadState::CompletedUnverified,
                    message: None,
                    file_name: Some("a.zip".to_string()),
                },
                10,
            ),
            yezi_core::models::DownloadTask::from_progress(
                yezi_core::models::DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/tampered".to_string(),
                    downloaded_bytes: 100,
                    total_bytes: 100,
                    speed_bytes_per_sec: 0,
                    state: yezi_core::models::DownloadState::Tampered,
                    message: Some("hash mismatch".to_string()),
                    file_name: None,
                },
                11,
            ),
            yezi_core::models::DownloadTask::from_progress(
                yezi_core::models::DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/cancelled".to_string(),
                    downloaded_bytes: 50,
                    total_bytes: 100,
                    speed_bytes_per_sec: 0,
                    state: yezi_core::models::DownloadState::Cancelled,
                    message: None,
                    file_name: None,
                },
                12,
            ),
        ],
        |_| DownloadTaskMeta::default(),
    );

    let unverified = ds.get("acme/unverified").unwrap();
    assert_eq!(unverified.status, DownloadTaskStatus::Completed);
    assert_eq!(unverified.verified, Some(false));
    assert_eq!(
        ds.get("acme/tampered").unwrap().status,
        DownloadTaskStatus::Error
    );
    assert_eq!(
        ds.get("acme/cancelled").unwrap().status,
        DownloadTaskStatus::Cancelled
    );

    ds.clear_finished();
    assert_eq!(ds.tasks().len(), 1);
    assert!(ds.get("acme/active").is_some());
}

#[test]
fn catalog_refresh_removes_stale_verified_badges_without_dropping_history() {
    use yezi_core::services::RecentlyViewedApp;
    let id = [
        "acme/removed",
        "acme/downgraded",
        "acme/retained",
        "acme/local",
    ];
    let verified = |id| {
        let mut app = make_summary(id, &["linux"]);
        app.core.is_verified = true;
        app.core.source = Some("remote".into());
        app
    };
    let mut catalog = CatalogStore::new();
    catalog.set_full_catalog_apps(id.into_iter().map(verified).collect());
    catalog.set_recently_viewed(
        id.into_iter()
            .enumerate()
            .map(|(i, id)| RecentlyViewedApp {
                summary: verified(id),
                viewed_at: 100 - i as i64,
            })
            .collect(),
    );
    let old_history = catalog.recently_viewed.clone();
    catalog.sync_local_library_from_entries(&[make_custom_entry(
        id[3],
        "collected",
        false,
        &["linux"],
    )]);
    catalog.set_full_catalog_apps(vec![
        make_summary(id[1], &["linux"]),
        verified("ACME/RETAINED"),
    ]);

    let assert_history = |catalog: &CatalogStore| {
        let rows = catalog.recently_viewed_summaries();
        assert_eq!(
            rows.iter()
                .map(|row| row.core.id.as_str())
                .collect::<Vec<_>>(),
            id,
        );
        assert_eq!(
            rows.iter()
                .map(|row| row.core.is_verified)
                .collect::<Vec<_>>(),
            [false, false, true, false],
        );
        assert_eq!(rows[0].core.is_cataloged, Some(false));
        assert_eq!(rows[1].core.is_cataloged, Some(true));
        assert_eq!(rows[3].core.source.as_deref(), Some("local"));
        assert_eq!(rows[3].core.status.as_deref(), Some("collected"));
        assert_eq!(rows[0].core.stars, old_history[0].summary.core.stars);
        assert_eq!(
            catalog.recently_viewed[0].viewed_at,
            old_history[0].viewed_at
        );
    };
    assert_history(&catalog);

    catalog.set_recently_viewed(old_history.clone());
    assert_history(&catalog);
}

#[test]
fn recent_views_mask_and_app_settings_parsing() {
    let mut mask = RecentViewsMask::default();
    let recents = vec![
        yezi_core::services::RecentlyViewedApp {
            summary: make_summary("acme/old", &["windows"]),
            viewed_at: 100,
        },
        yezi_core::services::RecentlyViewedApp {
            summary: make_summary("acme/reopened", &["linux"]),
            viewed_at: 100,
        },
    ];
    mask.mark_cleared(&recents, 200);
    assert!(mask.filter_items(recents.clone()).is_empty());
    assert!(mask.unmask_app("ACME/REOPENED", 300_000));

    let roundtrip = RecentViewsMask::from_json(Some(&mask.to_json()));
    let kept = roundtrip.filter_items(recents);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].summary.core.id, "acme/reopened");

    let mut raw_settings = HashMap::new();
    raw_settings.insert("theme".to_string(), "dark".to_string());
    raw_settings.insert("language".to_string(), "en-US".to_string());
    raw_settings.insert("detail_cache_ttl_minutes".to_string(), "0".to_string());
    raw_settings.insert("show_custom".to_string(), "false".to_string());
    let parsed = AppSettings::from_persisted(&raw_settings);
    assert_eq!(parsed.theme, theme::ThemePreference::Dark);
    assert_eq!(parsed.language, Locale::EnUs);
    assert_eq!(parsed.detail_cache_ttl_minutes, 0);
    assert!(!parsed.show_custom);
}

#[gpui::test]
async fn app_store_home_search_counts_and_toggle_favorite_failure_keeps_state(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());

    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    cx.update(|cx| {
        store.update(cx, |s, cx| {
            // 隔离校验：搜索仅更新 search_local_apps + online_apps，不裁剪全量目录
            s.catalog.set_full_catalog_apps(vec![
                make_summary("acme/one", &["windows"]),
                make_summary("acme/two", &["macos"]),
                make_summary("acme/three", &["linux"]),
            ]);
            s.set_search_query("one", cx);
            s.set_search_local_apps(vec![make_summary("acme/one", &["windows"])], cx);
            s.set_online_apps(
                vec![
                    make_summary("acme/one", &["windows"]),
                    make_summary("acme/online-lin", &["linux"]),
                ],
                cx,
            );

            assert_eq!(s.full_merged_catalog_apps().len(), 3);
            // Home 搜索态侧栏平台计数按去重合并的搜索结果统计
            let home_search_counts = s.sidebar_platform_counts();
            assert_eq!(home_search_counts.windows, 1);
            assert_eq!(home_search_counts.linux, 1);
            assert_eq!(home_search_counts.macos, 0);

            // 切出 Home 自动回落全库计数
            s.navigate(ViewType::Installed, cx);
            let fallback_counts = s.sidebar_platform_counts();
            assert_eq!(fallback_counts.windows, 1);
            assert_eq!(fallback_counts.macos, 1);
            assert_eq!(fallback_counts.linux, 1);

            // 合法收藏切换持久化并更新 favorite_ids；非法 ID 拒绝且不写入
            s.toggle_favorite("acme/one", false, cx);
            s.toggle_favorite("not a valid id", false, cx);
            assert!(!s.library.favorite_ids.contains("not a valid id"));
        });
    });
    wait_until(cx, |cx| {
        store.read(cx).library.favorite_ids.contains("acme/one")
    });
}

#[test]
fn install_mode_mapping_and_install_scope_consumption() {
    use crate::stores::selectors::{installed_app_can_launch, is_node_pm_app};
    use crate::views::installed::manage_model::is_installed_version_editable;
    use yezi_core::models::InstallScope;

    assert_eq!(
        app_store::install_mode_for_update_flag(true),
        yezi_core::models::InstallMode::Update
    );
    assert_eq!(
        app_store::install_mode_for_update_flag(false),
        yezi_core::models::InstallMode::Install
    );

    // `install_scope = NodePm` 是 Node 全局包的权威信号：无安装路径仍可启动、版本号不可手改。
    let mut node = make_installed("acme/cli", "npm");
    node.install_scope = Some(InstallScope::NodePm);
    node.install_path = String::new();
    node.version_source = VersionSource::Manual;
    assert!(is_node_pm_app(&node));
    assert!(installed_app_can_launch(&node));
    assert!(!is_installed_version_editable(&node));

    // 存量记录缺失 `install_scope` 时回退按 `install_method` 判定。
    let mut legacy = make_installed("acme/legacy-cli", "pnpm");
    legacy.install_scope = None;
    assert!(is_node_pm_app(&legacy));

    // 非 NodePm 归属域即使无安装路径也不可启动。
    let mut portable = make_installed("acme/port", "portable_zip");
    portable.install_scope = Some(InstallScope::YeziPortable);
    portable.install_path = String::new();
    assert!(!is_node_pm_app(&portable));
    assert!(!installed_app_can_launch(&portable));

    // LibraryStore 原样保留核心层下发的 `install_scope`。
    let mut lib = LibraryStore::default();
    let mut external = make_installed("acme/ext", "portable_binary");
    external.install_scope = Some(InstallScope::ExternalInplace);
    lib.set_installed_apps(vec![node, external]);
    assert_eq!(
        lib.installed_apps
            .iter()
            .find(|a| a.app_id == "acme/ext")
            .and_then(|a| a.install_scope),
        Some(InstallScope::ExternalInplace)
    );
}

#[test]
fn requested_asset_survives_progress_updates() {
    let mut ds = DownloadStore::new();
    ds.begin_task(
        "acme/pick",
        DownloadTaskMode::Update,
        Some("pick-portable.zip"),
        None,
        DownloadTaskMeta::default(),
    );
    ds.begin_task(
        "acme/auto",
        DownloadTaskMode::Update,
        None,
        None,
        DownloadTaskMeta::default(),
    );
    for (id, file) in [
        ("acme/pick", "pick-portable.zip"),
        ("acme/auto", "auto-setup.exe"),
    ] {
        ds.apply_progress(
            &DownloadProgressPayload {
                attempt_id: None,
                task_id: id.to_string(),
                downloaded_bytes: 1,
                total_bytes: 2,
                speed_bytes_per_sec: 1,
                state: yezi_core::models::DownloadState::Downloading,
                message: None,
                file_name: Some(file.to_string()),
            },
            DownloadTaskMeta::default(),
        );
    }
    let pick = ds.get("acme/pick").unwrap();
    assert_eq!(pick.requested_asset.as_deref(), Some("pick-portable.zip"));
    let auto = ds.get("acme/auto").unwrap();
    assert_eq!(auto.asset_name, "auto-setup.exe");
    assert_eq!(
        auto.requested_asset, None,
        "auto-selected asset must not become an explicit pick on retry"
    );
}

/// Exercise the real GPUI queue, Tokio command and event pump; a recorder
/// only proves dispatch and would miss cancellation before backend registration.
#[cfg(target_os = "linux")]
#[gpui::test]
fn download_and_install_commands_keep_cancellation_and_tamper_separate(cx: &mut TestAppContext) {
    use crate::test_support::wait_until;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let listener = tokio
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio.spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if buf[..n].starts_with(b"GET /bad ") {
                    let _ = socket
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbad",
                        )
                        .await;
                } else {
                    while socket.read(&mut buf).await.unwrap_or(0) > 0 {}
                }
            });
        }
    });
    let name = "fixture-x86_64.AppImage";
    let paused = "fixture/pending";
    let bad = "fixture/corrupt";
    {
        let db = core.state.db().unwrap();
        db.set_setting("download_dir", output.path().to_str().unwrap())
            .unwrap();
        for (id, route) in [(paused, "waiting"), (bad, "bad")] {
            db.save_app_detail(
                id,
                &yezi_core::models::AppDetail {
                    release_target: None,
                    release: Some(yezi_core::models::ReleaseRecord {
                        repo: id.into(),
                        id: None,
                        page: None,
                        date: None,
                        status: yezi_core::models::ReleaseStatus::Available,
                        asset_ids: Default::default(),
                    }),
                    core: make_summary(id, &["linux"]).core,
                    changelog: String::new(),
                    readme_markdown: String::new(),
                    readme_variants: None,
                    releases: vec![yezi_core::models::ReleaseAsset {
                        upstream_id: None,
                        name: name.into(),
                        download_url: format!("http://{addr}/{route}"),
                        size_bytes: 1024 * 1024,
                        sha256: Some("0".repeat(64)),
                        os: "linux".into(),
                        arch: "x86_64".into(),
                        kind: "appimage".into(),
                        recommended: true,
                        actions: None,
                    }],
                    cached_at: Some(yezi_core::now_secs()),
                    is_stale: None,
                    is_private: false,
                },
            )
            .unwrap();
        }
    }
    let (store, _pump) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::ZhCn);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        let pump = crate::app_runtime::spawn_core_event_pump(cx);
        (AppStore::init(cx), pump)
    });
    wait_until(cx, |cx| store.read(cx).is_startup_loaded());
    store.update(cx, |s, cx| {
        s.download_asset_only(paused, Some(name.into()), cx);
        s.install_app_with_options(bad, Some(name.into()), None, false, cx);
        s.cancel_download(paused, cx);
    });
    wait_until(cx, |cx| {
        [paused, bad].iter().all(|id| {
            store
                .read(cx)
                .downloads
                .get(id)
                .is_some_and(|task| task.command_finished)
        })
    });
    cx.update(|cx| {
        let s = store.read(cx);
        assert_eq!(
            s.downloads.get(paused).unwrap().status,
            DownloadTaskStatus::Cancelled
        );
        let task = s.downloads.get(bad).unwrap();
        assert!(task.is_tampered());
        assert_eq!(task.status, DownloadTaskStatus::Error);
        assert_ne!(task.attempt_id, s.downloads.get(paused).unwrap().attempt_id);
    });
    store.update(cx, |s, cx| {
        let failure = s.downloads.get(bad).unwrap().clone();
        let attempt = failure.attempt_id;
        s.retry_download_task(failure, cx);
        assert_eq!(s.downloads.get(bad).unwrap().attempt_id, attempt);
    });
    assert_eq!(output.path().read_dir().unwrap().count(), 0);
    assert!(core
        .state
        .db()
        .unwrap()
        .get_installed_app(bad)
        .unwrap()
        .is_none());
    server.abort();
}

#[gpui::test]
async fn app_store_update_mode_wiring_gate_retry_and_external_pm_protection(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());

    // 预置一个 Scoop 托管路径（无需网络，Update 模式在 pre_download_plan 阶段即命中保护拦截；
    // 若误传 InstallMode::Install，则会走新装路径并命中无校验门禁弹窗，以此可严格验证模式透传）。
    let scoop_dir = dir
        .path()
        .join("scoop")
        .join("apps")
        .join("jbgit")
        .join("current");
    std::fs::create_dir_all(&scoop_dir).unwrap();
    let scoop_exe = scoop_dir.join("jbgit.exe");
    std::fs::write(&scoop_exe, b"scoop-bin").unwrap();
    {
        let db = core.state.db().unwrap();
        db.save_installed_app(&InstalledApp {
            app_id: "acme/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_scope: Some(yezi_core::models::InstallScope::ExternalInplace),
            install_path: scoop_exe.to_string_lossy().to_string(),
            asset_name: "system_detected".to_string(),
            asset_sha256: "system_verified".to_string(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        })
        .unwrap();
        // 更新门禁只接受仍在盘点中的应用；使用真实存在的旧版入口，而非仅缓存详情。
        let platform = std::env::consts::OS;
        let owned = dir.path().join("yezi-apps").join("acme-unverified");
        std::fs::create_dir_all(&owned).unwrap();
        let unverified_exe = owned.join(if cfg!(windows) {
            "unverified.exe"
        } else {
            "unverified"
        });
        std::fs::write(&unverified_exe, b"installed").unwrap();
        db.save_installed_app(&InstalledApp {
            app_name: "unverified".into(),
            version: "v0.9.0".into(),
            install_scope: Some(yezi_core::models::InstallScope::YeziPortable),
            install_path: unverified_exe.to_string_lossy().into_owned(),
            asset_name: format!("unverified-0.9.0-{platform}.zip"),
            ..make_installed("acme/unverified", "portable_zip")
        })
        .unwrap();
        db.save_app_detail(
            "acme/unverified",
            &yezi_core::models::AppDetail {
                release_target: None,
                release: Some(yezi_core::models::ReleaseRecord {
                    repo: "acme/unverified".into(),
                    id: None,
                    page: None,
                    date: None,
                    status: yezi_core::models::ReleaseStatus::Available,
                    asset_ids: Default::default(),
                }),
                core: make_summary("acme/unverified", &["windows", "macos", "linux"]).core,
                changelog: String::new(),
                readme_markdown: String::new(),
                readme_variants: None,
                releases: vec![yezi_core::models::ReleaseAsset {
                    upstream_id: None,
                    name: format!("unverified-1.0.0-{platform}.zip"),
                    download_url: "https://example.invalid/unverified.zip".into(),
                    size_bytes: 20_000_000,
                    sha256: None,
                    os: platform.into(),
                    arch: "universal".into(),
                    kind: "portable_zip".into(),
                    recommended: true,
                    actions: None,
                }],
                cached_at: Some(yezi_core::now_secs()),
                is_stale: None,
                is_private: false,
            },
        )
        .unwrap();
        db.save_app_detail(
            "acme/retry-inst",
            &yezi_core::models::AppDetail {
                release_target: None,
                release: Some(yezi_core::models::ReleaseRecord {
                    repo: "acme/retry-inst".into(),
                    id: None,
                    page: None,
                    date: None,
                    status: yezi_core::models::ReleaseStatus::Available,
                    asset_ids: Default::default(),
                }),
                core: make_summary("acme/retry-inst", &["windows", "macos", "linux"]).core,
                changelog: String::new(),
                readme_markdown: String::new(),
                readme_variants: None,
                releases: Vec::new(),
                cached_at: Some(yezi_core::now_secs()),
                is_stale: None,
                is_private: false,
            },
        )
        .unwrap();
    }

    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::ZhCn);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    // 1. apply_update -> InstallMode::Update -> 命中 Scoop 外部包管理器保护错误
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.apply_update("acme/jbgit", cx);
        });
    });
    cx.condition(&store, |s, _| {
        !s.library.installing_app_ids.contains("acme/jbgit")
    })
    .await;
    cx.update(|cx| {
        let s = store.read(cx);
        let task = s
            .downloads
            .get("acme/jbgit")
            .expect("download task tracked");
        assert_eq!(task.mode, DownloadTaskMode::Update);
        assert_eq!(task.status, DownloadTaskStatus::Error);
        assert!(
            task.message
                .as_deref()
                .is_some_and(|m| m.contains("scoop update jbgit")),
            "expected Scoop protection error, got {:?}",
            task.message
        );
    });

    // 2. batch_update_all -> InstallMode::Update -> 同样命中 Scoop 外部包管理器保护
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.downloads.dismiss_task("acme/jbgit");
            s.batch_update_all(&[make_update("acme/jbgit")], cx);
        });
    });
    cx.condition(&store, |s, _| !s.library.is_updating_all)
        .await;
    cx.update(|cx| {
        let s = store.read(cx);
        let task = s.downloads.get("acme/jbgit").expect("batch task tracked");
        assert_eq!(task.mode, DownloadTaskMode::Update);
        assert_eq!(task.status, DownloadTaskStatus::Error);
        assert!(task
            .message
            .as_deref()
            .is_some_and(|m| m.contains("scoop update jbgit")));
    });

    // 3. 未校验资产门禁在 update 流程中保留 is_update=true 上下文；重试与 DeepLink 均保持各自模式
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.install_app_with_options(
                "acme/unverified",
                Some(format!("unverified-1.0.0-{}.zip", std::env::consts::OS)),
                None,
                true,
                cx,
            );
        });
    });
    cx.condition(&store, |s, _| {
        s.navigation
            .modal_stack
            .iter()
            .any(|m| matches!(m, OpenModal::InstallConfirm(_)))
            || s.downloads
                .get("acme/unverified")
                .is_some_and(|t| t.status == DownloadTaskStatus::Error)
    })
    .await;
    cx.update(|cx| {
        let req = store
            .read(cx)
            .navigation
            .modal_stack
            .iter()
            .rev()
            .find_map(|m| match m {
                OpenModal::InstallConfirm(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!(
                    "unverified gate modal; task: {:?}",
                    store
                        .read(cx)
                        .downloads
                        .get("acme/unverified")
                        .and_then(|r| r.message.as_deref())
                )
            });
        assert_eq!(req.app_id, "acme/unverified");
        match req.kind {
            InstallConfirmKind::UnverifiedAsset { is_update, .. } => {
                assert!(is_update, "is_update=true context must survive gate");
            }
            ref other => panic!("unexpected confirm kind: {other:?}"),
        }
        store.update(cx, |s, cx| {
            s.cancel_install_confirm(&req, cx);
        });
    });

    // 4. 取消后的回调不可构造一次任意的免校验重试。
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.downloads.dismiss_task("acme/jbgit");
            s.confirm_install_from_gate(
                &InstallConfirmRequest {
                    app_id: "acme/jbgit".to_string(),
                    kind: InstallConfirmKind::UnverifiedAsset {
                        gate_id: 1,
                        asset_name: None,
                        custom_install_dir: None,
                        is_update: true,
                    },
                },
                cx,
            );
            assert!(s.downloads.get("acme/jbgit").is_none());
        });
    });

    // 5. retry_download_task 对 Update / Install 保留各自模式、custom_install_dir 与显式选包
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let custom_dir = dir.path().join("custom-retry");
            s.downloads.begin_task(
                "acme/retry-inst",
                DownloadTaskMode::Install,
                Some("retry-inst-portable.zip"),
                Some(custom_dir.clone()),
                DownloadTaskMeta::default(),
            );
            s.downloads.mark_error("acme/retry-inst", "boom");
            let failed_install = s.downloads.get("acme/retry-inst").unwrap().clone();
            s.retry_download_task(failed_install, cx);
            let retried = s.downloads.get("acme/retry-inst").unwrap();
            assert_eq!(retried.mode, DownloadTaskMode::Install);
            assert_eq!(
                retried.custom_install_dir.as_deref(),
                Some(custom_dir.as_path())
            );
            assert_eq!(
                retried.requested_asset.as_deref(),
                Some("retry-inst-portable.zip")
            );

            s.downloads.begin_task(
                "acme/jbgit",
                DownloadTaskMode::Update,
                None,
                None,
                DownloadTaskMeta::default(),
            );
            s.downloads.mark_error("acme/jbgit", "boom");
            let failed_update = s.downloads.get("acme/jbgit").unwrap().clone();
            s.retry_download_task(failed_update, cx);
            assert_eq!(
                s.downloads.get("acme/jbgit").unwrap().mode,
                DownloadTaskMode::Update
            );
        });
    });
    cx.condition(&store, |s, _| {
        !s.library.installing_app_ids.contains("acme/jbgit")
            && !s.library.installing_app_ids.contains("acme/retry-inst")
    })
    .await;
}

#[gpui::test]
fn installed_queries_reuse_catalog_and_platforms_during_progress(cx: &mut TestAppContext) {
    use crate::frame_trace;
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            frame_trace::enable_for_test();
            s.catalog.set_full_catalog_apps(vec![
                make_summary("acme/a", &["windows"]),
                make_summary("ACME/A", &["linux"]),
                make_summary("gitlab:acme/a", &["macos"]),
            ]);
            s.library.set_installed_apps(vec![
                make_installed("ACME/a", "deb"),
                make_installed("gitlab:acme/a", "msi"),
            ]);
            s.library.updates = vec![
                Arc::new(make_update("acme/a")),
                Arc::new(make_update("gitlab:acme/a")),
            ];
            s.platform_filter
                .set_selected(BTreeSet::from([PlatformId::Windows]));
            assert_eq!(s.sidebar_updates_count(), 1);
            assert_eq!(s.filtered_updates()[0].app_id, "acme/a");
            frame_trace::reset();
            s.catalog
                .patch_icon_batch(&HashMap::from([("acme/a".into(), "icon.png".into())]));
            s.handle_core_event(
                &CoreEvent::DownloadProgress(DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/a".into(),
                    downloaded_bytes: 1,
                    total_bytes: 2,
                    speed_bytes_per_sec: 1,
                    state: yezi_core::models::DownloadState::Downloading,
                    message: None,
                    file_name: None,
                }),
                cx,
            );
            for _ in 0..10 {
                assert_eq!(
                    s.catalog.find_by_id("acme/a").unwrap().core.icon,
                    "icon.png"
                );
                assert!(s
                    .catalog
                    .find_by_id("gitlab:acme/a")
                    .unwrap()
                    .core
                    .icon
                    .is_empty());
                assert_eq!(s.filtered_installed_apps()[0].app_id, "ACME/a");
                assert_eq!(s.filtered_updates()[0].app_id, "acme/a");
                assert_eq!(s.sidebar_updates_count(), 1);
            }
            assert_eq!(
                (
                    frame_trace::value("build.catalog"),
                    frame_trace::value("build.platform")
                ),
                (0, 0)
            );
        });
    });
}

#[gpui::test]
fn installed_projection_tracks_details_and_matches_reference_selectors(cx: &mut TestAppContext) {
    use crate::frame_trace;
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            let mut catalog = vec![
                make_summary("acme/a", &["windows"]),
                make_summary("gitlab:acme/a", &["macos"]),
                make_summary("acme/unknown", &[]),
            ];
            s.catalog.set_full_catalog_apps(catalog.clone());
            s.library.set_installed_apps(vec![
                make_installed("ACME/a", "deb"),
                make_installed("gitlab:acme/a", "msi"),
                make_installed("acme/unknown", "msi"),
                make_installed("acme/hydrated", "dmg"),
                make_installed("acme/missing", "deb"),
            ]);
            s.library.installed_hydrated_by_id.insert(
                "acme/hydrated".into(),
                make_summary("acme/hydrated", &["linux"]),
            );
            s.library.updates = [
                "acme/a",
                "gitlab:acme/a",
                "acme/unknown",
                "acme/hydrated",
                "acme/missing",
                "acme/orphan",
            ]
            .map(make_update)
            .map(Arc::new)
            .into();
            s.library.update_rules = ["gitlab:acme/a", "acme/unknown"]
                .map(|key| UpdateRule {
                    app_id: key.into(),
                    skipped_version: None,
                    is_frozen: key == "acme/unknown",
                    is_hidden: key == "gitlab:acme/a",
                    updated_at: 1,
                })
                .into();
            s.library.set_favorites_from_raw(&["acme/unknown".into()]);
            s.platform_filter
                .set_selected(BTreeSet::from([PlatformId::Windows]));
            assert_eq!(s.sidebar_favorites_count(), 1);
            assert_eq!(s.sidebar_updates_count(), 1);
            assert_eq!(s.installed_platform_counts(true).macos, 1);
            frame_trace::enable_for_test();
            s.mark_platform_other_ids(&["acme/unknown".into()]);
            assert_eq!(s.sidebar_favorites_count(), 0);
            assert_eq!(s.sidebar_platform_counts().other, 1);
            assert_eq!(s.installed_platform_counts(false).windows, 2);
            for id in ["acme/a", "acme/hydrated"] {
                let detail = yezi_core::models::AppDetail {
                    release_target: None,
                    release: None,
                    core: make_summary(id, &["ios"]).core,
                    readme_markdown: String::new(),
                    readme_variants: None,
                    changelog: String::new(),
                    releases: vec![],
                    cached_at: None,
                    is_stale: None,
                    is_private: false,
                };
                s.apply_detail_write_through(&detail, cx);
            }
            assert_eq!(s.installed_platform_counts(false).ios, 2);
            s.platform_filter
                .set_selected(BTreeSet::from([PlatformId::Ios]));
            assert_eq!(s.sidebar_updates_count(), 2);
            assert_eq!(
                (
                    frame_trace::value("build.catalog"),
                    frame_trace::value("build.platform")
                ),
                (0, 0)
            );

            catalog.reverse();
            catalog[2] = make_summary("acme/a", &["android"]);
            s.catalog.set_full_catalog_apps(catalog);
            s.catalog
                .sync_local_library_from_entries(&[make_custom_entry(
                    "acme/missing",
                    "collected",
                    false,
                    &["windows"],
                )]);
            let lookup = build_apps_by_id(s.full_merged_catalog_apps());
            let rows = resolve_installed_platform_rows(
                &s.library.installed_apps,
                &lookup,
                &s.library.installed_hydrated_by_id,
                host_platform(),
            );
            for selected in [
                BTreeSet::new(),
                PlatformId::all_set(),
                BTreeSet::from([PlatformId::Other]),
                BTreeSet::from([PlatformId::Windows]),
                BTreeSet::from([PlatformId::Android]),
            ] {
                s.platform_filter.set_selected(selected.clone());
                let other = &s.platform_filter.resolved_other_ids;
                let expected = select_platform_filtered_installed(
                    &s.library.installed_apps,
                    &rows,
                    &selected,
                    other,
                );
                assert_eq!(
                    s.filtered_installed_apps()
                        .into_iter()
                        .map(|a| a.app_id)
                        .collect::<Vec<_>>(),
                    expected.into_iter().map(|a| a.app_id).collect::<Vec<_>>()
                );
                let updates =
                    select_platform_filtered_updates(&s.library.updates, &rows, &selected, other);
                let filtered = s.filtered_updates();
                assert_eq!(filtered.len(), updates.len());
                assert!(filtered
                    .iter()
                    .zip(&updates)
                    .all(|(a, b)| Arc::ptr_eq(a, b)));
                assert_eq!(
                    s.sidebar_updates_count(),
                    sidebar_updates_count(&SidebarUpdatesInput {
                        installed_apps: &s.library.installed_apps,
                        updates: &s.library.updates,
                        rules: &s.library.update_rules,
                        apps_by_id: &lookup,
                        cached_details_by_id: &s.library.installed_hydrated_by_id,
                        selected: &selected,
                        resolved_other_ids: other,
                        host: host_platform(),
                    })
                );
            }
        });
    });
}

mod library_cards;
mod runtime_scenarios;

#[test]
fn inventory_rejects_stale_lists_and_update_events_after_removal() {
    let mut lib = LibraryStore::new();
    lib.set_installed_apps(vec![make_installed("acme/app", "zip")]);
    lib.upsert_update_item(Arc::new(make_update("acme/app")));
    assert_eq!(lib.updates.len(), 1);
    let stale = lib.begin_inventory();
    lib.remove_installed_key("acme/app");
    assert!(!lib.inventory_current(stale));
    lib.upsert_update_item(Arc::new(make_update("acme/app")));
    lib.replace_updates(vec![make_update("acme/app").into()]);
    assert!(lib.updates.is_empty());
    let mut new = make_installed("acme/app", "zip");
    new.version = "v2.0.0".into();
    lib.upsert_installed(new);
    lib.upsert_update_item(Arc::new(make_update("acme/app")));
    assert!(lib.updates.is_empty());
}

#[gpui::test]
async fn inventory_entry_rechecks_local_files_without_network(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let mut app = make_installed("acme/widget", "npm");
    let manifest = dir.path().join("package.json");
    std::fs::write(&manifest, r#"{"name":"widget","version":"1.0.0"}"#).unwrap();
    app.install_path = dir.path().to_string_lossy().into_owned();
    app.asset_name = "widget".into();
    core.state.db().unwrap().save_installed_app(&app).unwrap();
    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;
    std::fs::remove_file(&manifest).unwrap();
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            assert!(s.install_status("acme/widget").is_installed);
            s.library
                .upsert_update_item(Arc::new(make_update("acme/widget")));
            assert!(s.navigate(ViewType::Installed, cx));
        })
    });
    cx.condition(&store, |s, _| !s.install_status("acme/widget").is_installed)
        .await;
    cx.read(|cx| {
        let s = store.read(cx);
        assert!(s.library.updates.is_empty());
        assert!(s.library.installed_apps.is_empty());
        assert!(!s.library.is_checking_updates);
    });
}

#[gpui::test]
async fn inventory_manual_scan_survives_concurrent_single_receipt(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    for name in ["alpha", "beta"] {
        let mut app = make_installed(&format!("acme/{name}"), "npm");
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(
            path.join("package.json"),
            format!(r#"{{"name":"{name}","version":"1.0.0"}}"#),
        )
        .unwrap();
        app.install_path = path.to_string_lossy().into_owned();
        app.asset_name = name.into();
        core.state.db().unwrap().save_installed_app(&app).unwrap();
    }
    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;
    let mut events = core.events.subscribe();
    std::fs::remove_file(dir.path().join("beta/package.json")).unwrap();
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            assert_eq!(s.library.installed_apps.len(), 2);
            s.library
                .upsert_update_item(Arc::new(make_update("acme/beta")));
            s.check_for_updates_and_refresh(cx);
            // Hold the foreground callback while the real Core scan reads
            // the old alpha row and publishes beta's absence. Wait until the
            // scan releases alpha's lease so the removal is not rejected as busy.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let scanned = core.state.db().unwrap().get_installed_apps().unwrap();
                if scanned.len() == 1
                    && scanned[0].app_id == "acme/alpha"
                    && core.state.install_locks.try_acquire("acme/alpha").is_ok()
                {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "inventory did not publish beta's absence and release alpha"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            s.unmanage_app("acme/alpha", cx);
        })
    });
    cx.condition(&store, |s, _| {
        !s.library.is_checking_updates && s.library.installed_apps.is_empty()
    })
    .await;
    cx.read(|cx| {
        let s = store.read(cx);
        assert!(s.library.installed_apps.is_empty());
        assert!(s.library.updates.is_empty());
        assert_eq!(s.sidebar_updates_count(), 0);
    });
    let finishes = std::iter::from_fn(|| events.try_recv().ok())
        .filter(|ev| matches!(ev, CoreEvent::UpdateCheckFinished(done) if done.total_checked == 0))
        .count();
    assert_eq!(finishes, 1);
}

#[gpui::test]
async fn recovery_catalog_and_finish_keep_the_committed_list_and_reject_old_frames(
    cx: &mut TestAppContext,
) {
    use yezi_core::event_stream::CoreEventStream;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let mut app = make_installed("acme/tool", "portable_zip");
    let file = dir.path().join("tool");
    std::fs::write(&file, b"fixture").unwrap();
    app.install_path = file.to_string_lossy().into_owned();
    core.state.db().unwrap().save_installed_app(&app).unwrap();
    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, core.clone(), tokio);
        theme::init(cx);
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;
    store.update(cx, |s, _| {
        s.library.set_installed_apps(vec![app]);
        s.library.is_checking_updates = true;
    });
    let item = make_update("acme/tool");
    core.state
        .db()
        .unwrap()
        .save_update_check(&yezi_core::db::UpdateCheckRow {
            item: item.clone().into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 1,
        })
        .unwrap();
    let hub = EventHub::new(4);
    let stream = CoreEventStream::from_hub(core, &hub);
    let start = CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
        checked: 0,
        total: 1,
        app_id: String::new(),
        app_name: String::new(),
    });
    let mut stale = item.clone();
    stale.latest_version = "stale".into();
    hub.emit(CoreEvent::AffinityUpdated);
    hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
        total_checked: 1,
        total_found: 1,
    }));
    hub.emit(start.clone());
    hub.emit(CoreEvent::CatalogSynced);
    hub.emit(CoreEvent::UpdateItemFound(stale.into()));
    let pump = cx.update(|cx| spawn_core_event_pump_with_stream(stream, cx));
    wait_until(cx, |cx| !store.read(cx).library.is_checking_updates);
    cx.read(|cx| {
        let library = &store.read(cx).library;
        assert_eq!(library.updates.len(), 1, "replay erased committed updates");
        assert_eq!(library.updates[0].as_ref(), &item);
    });
    let mut fresh = item;
    fresh.latest_version = "v3.0.0".into();
    hub.emit(start);
    hub.emit(CoreEvent::UpdateItemFound(fresh.clone().into()));
    drop(hub);
    pump.await;
    cx.read(|cx| {
        let library = &store.read(cx).library;
        assert!(library.is_checking_updates);
        assert_eq!(library.updates[0].as_ref(), &fresh);
    });
}

#[gpui::test]
fn recovery_preserves_unknown_values_clears_confirmed_empty_and_rejects_late_snapshot(
    cx: &mut TestAppContext,
) {
    use yezi_core::runtime::RuntimeSnapshot;
    let store = cx.update(AppStore::init);
    store.update(cx, |s, cx| {
        let mut snap = RuntimeSnapshot {
            generation: 1,
            downloads: vec![],
            cached_updates: Some(vec![Arc::new(make_update("acme/new"))]),
            oauth_user: Some(Some(OAuthUser {
                login: "current".into(),
                avatar_url: String::new(),
                is_expired: false,
                has_list_scope: true,
                has_org_scope: true,
            })),
            plugin_revision: 0,
            quota_revision: 0,
            host_quotas: None,
        };
        s.handle_resync_snapshot(&snap, cx);
        assert!(Arc::ptr_eq(
            &s.library.updates[0],
            &snap.cached_updates.as_ref().unwrap()[0]
        ));
        snap.generation = 3;
        snap.oauth_user = None;
        snap.cached_updates = None;
        s.handle_resync_snapshot(&snap, cx);
        snap.generation = 2;
        snap.oauth_user = Some(None);
        snap.cached_updates = Some(vec![]);
        s.handle_resync_snapshot(&snap, cx);
        assert_eq!(s.library.active_login(), Some("current"));
        assert_eq!(s.library.updates.len(), 1);
        snap.generation = 4;
        s.handle_resync_snapshot(&snap, cx);
        assert!(s.library.active_login().is_none());
        assert!(s.library.updates.is_empty());
    });
}

#[gpui::test]
fn catalog19_index_rebuilds_only_the_changed_projection(cx: &mut TestAppContext) {
    use crate::frame_trace;
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            frame_trace::enable_for_test();
            s.catalog.set_full_catalog_apps(vec![
                make_summary("acme/a", &["windows"]),
                make_summary("acme/b", &[]),
            ]);
            let categories = ["dev"];
            let selected = BTreeSet::from([PlatformId::Windows]);
            let f = |s: &AppStore| {
                s.catalog.category_stats(
                    &categories,
                    &selected,
                    &s.platform_filter.resolved_other_ids,
                )
            };
            assert!(s.catalog.catalog_id_set().contains("acme/b"));
            assert!(s.catalog.local_alias_status().is_empty());
            assert_eq!(
                s.catalog.category_count(
                    &categories,
                    &selected,
                    &s.platform_filter.resolved_other_ids,
                    0
                ),
                2
            );
            assert_eq!(frame_trace::value("19.category_previews"), 0);
            let first = f(s);
            assert_eq!(first.preview(0), [0, 1]);
            for _ in 0..12 {
                assert!(s.catalog.catalog_id_set().contains("acme/b"));
                assert!(s.catalog.local_alias_status().is_empty());
                assert!(std::rc::Rc::ptr_eq(&first, &f(s)));
                assert_eq!(s.sidebar_platform_counts().other, 0);
            }
            assert_eq!(frame_trace::value("19.catalog_alias_builds"), 1);
            assert_eq!(frame_trace::value("19.local_index_builds"), 1);
            assert_eq!(frame_trace::value("19.category_members"), 1);
            assert_eq!(frame_trace::value("19.category_previews"), 1);
            assert_eq!(frame_trace::value("19.platform_counts"), 1);

            s.mark_platform_other_ids(&["acme/b".into()]);
            assert_eq!(f(s).count(0), 1);
            assert_eq!(s.sidebar_platform_counts().other, 1);
            assert_eq!(frame_trace::value("19.catalog_alias_builds"), 1);

            let detail = yezi_core::models::AppDetail {
                release_target: None,
                release: None,
                core: make_summary("acme/b", &["windows"]).core,
                readme_markdown: String::new(),
                readme_variants: None,
                changelog: String::new(),
                releases: vec![],
                cached_at: None,
                is_stale: None,
                is_private: false,
            };
            s.apply_detail_write_through(&detail, cx);
            assert_eq!(f(s).count(0), 2);
            assert_eq!(s.sidebar_platform_counts().windows, 2);
            assert_eq!(s.sidebar_platform_counts().other, 0);
            // Stars can change previews even when the platform revision stays unchanged.
            let mut detail = detail;
            detail.core.stars += 7;
            s.apply_detail_write_through(&detail, cx);
            assert_eq!(f(s).preview(0), [1, 0]);
            assert_eq!(s.sidebar_platform_counts().windows, 2);

            assert_eq!(
                s.catalog
                    .category_stats(
                        &categories,
                        &BTreeSet::new(),
                        &s.platform_filter.resolved_other_ids
                    )
                    .total_count,
                0
            );
            s.catalog
                .sync_local_library_from_entries(&[make_custom_entry(
                    "acme/local",
                    "submitted",
                    false,
                    &["windows"],
                )]);
            assert_eq!(
                s.catalog
                    .local_alias_status()
                    .get("acme/local")
                    .map(String::as_str),
                Some("submitted")
            );
            assert!(s.catalog.merged_catalog_id_set().contains("acme/local"));
            assert!(!s.catalog.catalog_id_set().contains("acme/local"));
            assert_eq!(f(s).count(0), 3);
            s.catalog.set_show_custom(false);
            assert_eq!(f(s).count(0), 2);
            assert_eq!(
                s.catalog.trend_by_key("acme/local").unwrap().core.id,
                "acme/local"
            );

            s.catalog
                .set_full_catalog_apps(vec![make_summary("acme/replaced", &["linux"])]);
            assert!(!s.catalog.catalog_id_set().contains("acme/a"));
            assert!(s.catalog.catalog_id_set().contains("acme/replaced"));
            assert!(s.catalog.merged_by_key("acme/a").is_none());
            assert_eq!(s.sidebar_platform_counts().linux, 1);
            assert_eq!(f(s).count(0), 0);
        });
    });
}

#[gpui::test]
fn catalog19_other_confirmation_invalidates_a_duplicate_row(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.catalog.set_full_catalog_apps(vec![
                make_summary("acme/same", &["windows"]),
                make_summary("ACME/SAME", &[]),
            ]);
            let select = BTreeSet::from([PlatformId::Windows]);
            let counts = |s: &AppStore| {
                s.catalog.category_count(
                    &["dev"],
                    &select,
                    &s.platform_filter.resolved_other_ids,
                    0,
                )
            };
            assert_eq!(counts(s), 2);
            assert_eq!(s.sidebar_platform_counts().other, 0);
            assert!(s.mark_platform_other_ids(&["acme/same".into()]));
            assert_eq!(counts(s), 1);
            assert_eq!(s.sidebar_platform_counts().other, 1);
        });
    });
}

#[test]
fn catalog19_shared_online_index_preserves_signature_precedence() {
    let mut catalog = CatalogStore::new();
    let mut marked = make_summary("acme/target", &["windows"]);
    marked.core.source = Some("local".into());
    marked.core.status = Some("submitted".into());
    let verified = make_summary("acme/verified", &[]);
    let mut codeberg = make_summary("codeberg:acme/target", &["linux"]);
    codeberg.core.forge = Some("codeberg".into());
    catalog.set_full_catalog_apps(vec![marked, codeberg.clone()]);
    catalog.sync_local_library_from_entries(&[make_custom_entry(
        "acme/target",
        "collected",
        false,
        &["windows"],
    )]);
    let mut github = make_summary("https://github.com/acme/target.git", &[]);
    github.core.forge = Some("github".into());
    let mut draft = github.clone();
    draft.core.source = Some("custom".into());
    draft.core.status = Some("draft".into());
    let annotate = catalog.annotate_online(&[github, codeberg, draft, verified]);
    assert_eq!(annotate[0].core.status.as_deref(), Some("collected"));
    assert_eq!(annotate[1].core.source, None);
    assert_eq!(annotate[2].core.source.as_deref(), Some("custom"));
    assert_eq!(annotate[3].core.is_cataloged, Some(false));

    // Hidden local additions still participate in the online alias rules.
    catalog.set_show_custom(false);
    let remote_only = catalog.annotate_online(&[make_summary("acme/target", &[])]);
    assert_eq!(remote_only[0].core.status.as_deref(), Some("submitted"));
}

#[test]
fn category19_preview_projection_matches_the_old_stable_sort_and_count() {
    let specs = [
        ("acme/zed", 40, "dev", "media"),
        ("acme/atlas", 41, "DEV", "dev"),
        ("acme/beta", 41, "dev", "media"),
        ("acme/classic", 50, "dev", "开发工具"),
        ("acme/caption", 50, "media", "dev"),
    ];
    let rows: Vec<_> = specs
        .into_iter()
        .map(|(id, stars, category, name)| {
            let mut app = make_summary(id, &["windows"]);
            app.core.stars = stars;
            app.core.category = category.into();
            app.core.category_name = name.into();
            app
        })
        .collect();
    use crate::views::categories::{compute_category_stats, CATEGORY_DEFINITIONS};
    let category_keys = CATEGORY_DEFINITIONS.map(|meta| meta.id);
    let (reference, total) = compute_category_stats(&rows);
    let mut catalog = crate::stores::CatalogStore::new();
    catalog.set_full_catalog_apps(rows);
    let stats = catalog.category_stats(
        &category_keys,
        &std::collections::BTreeSet::from([crate::stores::PlatformId::Windows]),
        &HashSet::new(),
    );
    assert_eq!(stats.total_count, total);
    for (idx, expected) in reference.iter().enumerate() {
        assert_eq!(category_keys[idx], expected.meta.id);
        assert_eq!(stats.count(idx), expected.count);
        let ids: Vec<_> = stats
            .preview(idx)
            .iter()
            .map(|&pos| catalog.full_merged_catalog_apps[pos].core.id.as_str())
            .collect();
        assert_eq!(
            ids,
            expected
                .preview_apps
                .iter()
                .map(|app| app.core.id.as_str())
                .collect::<Vec<_>>()
        );
    }
}

#[gpui::test]
fn issue24_icon_indexes_patch_duplicates_only_and_leave_unrelated_search_revision(
    cx: &mut TestAppContext,
) {
    use crate::frame_trace;
    use yezi_core::services::RecentlyViewedApp;
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            let c = &mut s.catalog;
            let key = "fixture/wanted";
            let wanted = || make_summary(key, &["linux"]);
            let raws = (0..998)
                .map(|i| make_summary(&format!("fixture/app{i}"), &["linux"]))
                .chain([wanted(), make_summary("FIXTURE/WANTED", &["linux"])])
                .collect();
            c.set_full_catalog_apps(raws);
            c.sync_local_library_from_entries(&[make_custom_entry(key, "collected", false, &["linux"])]);
            c.set_uncataloged_extras(vec![wanted(), wanted()]);
            c.set_recently_viewed(vec![RecentlyViewedApp { summary: wanted(), viewed_at: 1_000 }]);
            c.set_search_local_apps(vec![make_summary("fixture/search-only", &["linux"])]);
            c.set_online_apps(vec![make_summary("fixture/online-only", &["linux"])]);
            let rev = c.search_revision;
            frame_trace::enable_for_test();
            c.patch_icon_batch(&HashMap::from([(key.into(), "icon-a.svg".into())]));
            let cold = frame_trace::value("24.icon.index_row");
            assert!(cold >= 1000);
            assert_eq!(c.search_revision, rev);
            frame_trace::reset();
            c.patch_icon_batch(&HashMap::from([(key.into(), "icon-b.svg".into())]));
            assert_eq!(frame_trace::value("24.icon.index_row"), 0);
            assert_eq!(c.search_revision, rev);
            let mut exact_hits = 0u64;
            for rows in [&c.full_catalog_apps, &c.full_merged_catalog_apps, &c.local_library_summaries, &c.uncataloged_extra_apps] {
                for app in rows.iter().filter(|app| app.core.id.eq_ignore_ascii_case(key)) {
                    assert_eq!(app.core.icon, "icon-b.svg");
                    exact_hits += 1;
                }
            }
            assert_eq!(c.recently_viewed[0].summary.core.icon, "icon-b.svg");
            assert_eq!(frame_trace::value("24.icon.point_hit"), exact_hits + 1);
            assert!(c.full_catalog_apps[0].core.icon.is_empty());
            assert!(c.search_local_apps[0].core.icon.is_empty());
            c.set_search_local_apps(vec![wanted()]);
            c.set_online_apps(vec![wanted()]);
            let new_rev = c.search_revision;
            let batch = HashMap::from([(key.into(), String::new())]);
            // Write nonempty before testing the explicit letter badge in both search lanes.
            c.patch_icon_batch(&HashMap::from([(key.into(), "icon-c.svg".into())]));
            assert_eq!(c.search_revision, new_rev.wrapping_add(1));
            c.patch_icon_batch(&batch);
            assert_eq!(c.search_revision, new_rev.wrapping_add(2));
            assert!(c.search_local_apps[0].core.icon.is_empty());
            assert!(c.online_apps[0].core.icon.is_empty());
            c.patch_icon_batch(&batch);
            assert_eq!(c.search_revision, new_rev.wrapping_add(2));
            c.clear_recently_viewed();
            c.set_search_query("");
            c.patch_icon_batch(&HashMap::from([(key.into(), "last.svg".into())]));
            assert!(c.search_local_apps.is_empty());
            assert!(c.recently_viewed.is_empty());
            eprintln!("YEZI24_ICON cold_index_rows={cold} warm_full_scans=0 warm_point_hits={} unrelated_search_revision_delta=0", exact_hits + 1);
        });
    });
}

#[gpui::test]
async fn actual_quota_store_recovers_a_missed_logout_without_reviving_startup(
    cx: &mut TestAppContext,
) {
    use crate::views::settings::oauth_account_card::format_all_quota_lines;
    cx.executor().allow_parking();
    crate::frame_trace::enable_for_test();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let (store, _pump) = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        theme::init(cx);
        (AppStore::init(cx), spawn_core_event_pump(cx))
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;
    let mut headers = Default::default();
    core.notify_rate_limit("github.com", &headers);
    headers.insert("x-ratelimit-limit", "6000".parse().unwrap());
    let mut events = core.events.subscribe();
    for remaining in (51..=100).rev() {
        headers.insert(
            "x-ratelimit-remaining",
            remaining.to_string().parse().unwrap(),
        );
        core.notify_rate_limit("github.com", &headers);
        assert!(matches!(events.try_recv(), Ok(CoreEvent::QuotaUpdated(row))
            if row.rate_limit_remaining == Some(remaining)));
    }
    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .host_quotas
            .get("github.com")
            .is_some_and(|q| q.rate_limit_remaining == Some(51))
    });
    cx.read(|cx| {
        let lines = format_all_quota_lines(&store.read(cx).library.host_quotas, Locale::EnUs);
        assert_eq!(lines[0].0, "github.com · REST Core");
        assert!(lines[0].1.contains("51"));
    });

    // The runtime processes revocation, but keep the GPUI executor out of the
    // loop until its real broadcast receiver has lagged past both tombstones.
    let mut auth = core.events.subscribe();
    tokio.block_on(async {
        core.notify_auth_expired();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if matches!(auth.recv().await, Ok(CoreEvent::OAuthExpired)) {
                    break;
                }
            }
        })
        .await
        .expect("Core completes the real revocation");
    });
    for _ in 0..yezi_core::events::EventHub::DEFAULT_CAPACITY + 1 {
        core.events.emit(CoreEvent::AffinityUpdated);
    }
    wait_until(cx, |cx| store.read(cx).library.host_quotas.is_empty());
    assert_eq!(crate::frame_trace::value("event.lagged"), 1);
    headers.insert("x-ratelimit-remaining", "70".parse().unwrap());
    core.notify_rate_limit("github.com", &headers);
    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .host_quotas
            .get("github.com")
            .is_some_and(|q| q.rate_limit_remaining == Some(70))
    });
    assert!(tokio.block_on(core.shutdown()));
}

#[gpui::test]
fn stale_detail_preserves_confirmed_local_release(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            let id = "acme/widget";
            let mut current = make_summary(id, &["windows"]);
            current.core.latest_version = "v2".into();
            current.core.released_at = Some("2026-11-13".into());
            current.core.source = Some("local".into());
            s.catalog.set_full_catalog_apps(vec![current]);
            let stale = yezi_core::models::AppDetail {
                release_target: None,
                release: None,
                core: make_summary(id, &["linux"]).core,
                readme_markdown: String::new(),
                readme_variants: None,
                changelog: String::new(),
                releases: vec![],
                cached_at: Some(0),
                is_stale: Some(true),
                is_private: false,
            };
            s.apply_detail_write_through(&stale, cx);
            let row = &s.catalog.merged_by_key(id).unwrap().core;
            assert_eq!(row.latest_version, "v2");
            assert_eq!(row.released_at.as_deref(), Some("2026-11-13"));
            assert_eq!(row.platforms, ["windows"]);
        });
    });
}

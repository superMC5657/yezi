//! 核心运行时引导草稿：将原 `lib.rs::run()` 的 setup 启动序列搬迁至此，Issue 02 正式化为 `CoreRuntime::bootstrap`。

use crate::db::Database;
use crate::events::{CoreEvent, EventHub};
use crate::github::CatalogService;
use crate::mirror::MirrorManager;
use crate::{
    get_app_data_dir, models, now_secs, z_log, AppState, APP_DATA_DIR, GLOBAL_AFFINITY_TX,
    GLOBAL_AUTH_EXPIRED_TX, GLOBAL_QUOTA_TX, GLOBAL_WATCH_TX,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 原 `lib.rs::run()` setup 闭包内的启动序列草稿（无 Tauri 依赖，Issue 02 收敛为 `CoreRuntime::bootstrap`）。
#[allow(dead_code)]
pub(crate) fn bootstrap_legacy_sequence(
    log_dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
) -> (Arc<AppState>, EventHub) {
    z_log::install_panic_hook();

    if let Some(log_dir) = log_dir {
        z_log::prune(&log_dir);
    }
    if let Some(data_dir) = data_dir {
        let _ = APP_DATA_DIR.set(data_dir);
    }

    // 冻结启动期外部 env 代理并取首个快照摘要；此后运行期按快照实时感知系统代理变化。
    let proxy_summary = crate::proxy::capture_initial_env_proxy();

    let db_dir = get_app_data_dir();
    let _ = std::fs::create_dir_all(&db_dir);
    let db_path = db_dir.join("yezi.db");

    let config_source = crate::config::config_source_summary();
    let strict_errors = crate::config::is_strict_errors();

    let (db, db_mode, db_fallback_err) = match Database::open(&db_path) {
        Ok(db) => (db, "disk", None),
        Err(open_err) => {
            if strict_errors {
                panic!("db open failed strict_errors=true: {open_err}");
            }
            (
                Database::open_in_memory().expect("failed to init database"),
                "memory",
                Some(open_err.to_string()),
            )
        }
    };

    // 趋势榜与 ETag/详情缓存：启动后 best-effort 清扫过期/超量快照（吞错，不阻塞启动）。
    {
        let _ = db.prune_expired_trend_board_cache(now_secs());
        let _ = db.prune_starred_feed_cache(now_secs());
        let _ = db.prune_bounded_caches(
            crate::db::cache::API_ETAG_CACHE_MAX_ROWS,
            crate::db::cache::APP_DETAILS_CACHE_MAX_ROWS,
        );
        let assets_dir = db_dir.join("cache").join("assets");
        let _ = db.enforce_asset_quota_lru(&assets_dir);
        // 运行期图标写入按节流触发淘汰，启动期补一次全量。
        crate::icons::enforce_icon_quota_lru(Some(&db), &db_dir.join("icons"));
    }

    let saved_token = crate::oauth::resolve_github_token(&db, &Mutex::new(None));
    let saved_mirror = db.get_setting("active_mirror").ok().flatten();

    // 空库播种 catalog.json、装载远端精选与本地库 overlay、校准收录标记（零网络）；
    // 此后目录权威归 SQLite catalog_apps 维护。
    let catalog = CatalogService::new_empty();
    catalog.initialize_from_db(&db);
    let mut mirror = MirrorManager::new();
    if let Some(ref m_id) = saved_mirror {
        mirror.apply_initial_mirror(m_id);
    }
    let mirror_summary = mirror.active_summary();

    let (quota_tx, mut quota_rx) = tokio::sync::mpsc::unbounded_channel::<models::HostQuotaEvent>();
    let _ = GLOBAL_QUOTA_TX.set(quota_tx);
    let (watch_tx, mut watch_rx) =
        tokio::sync::mpsc::unbounded_channel::<models::WatchUpdatedPayload>();
    let _ = GLOBAL_WATCH_TX.set(watch_tx);
    let (auth_tx, mut auth_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let _ = GLOBAL_AUTH_EXPIRED_TX.set(auth_tx);
    let (affinity_tx, mut affinity_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let _ = GLOBAL_AFFINITY_TX.set(affinity_tx);

    let db_arc = Arc::new(Mutex::new(db));
    let state = Arc::new(AppState {
        db: Arc::clone(&db_arc),
        catalog,
        mirror: Mutex::new(mirror),
        github_token: Mutex::new(saved_token.clone()),
        sync_lock: tokio::sync::Mutex::new(()),
        startup_catalog_synced: std::sync::atomic::AtomicBool::new(false),
        downloads: crate::installer::DownloadRegistry::new(),
    });
    let hub = EventHub::default();

    let db_for_worker = Arc::clone(&db_arc);
    let db_for_auth = Arc::clone(&db_arc);
    let db_for_startup_affinity = Arc::clone(&db_arc);

    z_log::log_startup_banner(&z_log::StartupBanner {
        config_source,
        proxy: &proxy_summary,
        mirror: &mirror_summary,
        strict_errors,
        db_mode,
    });
    if let Some(reason) = db_fallback_err {
        let mut ev = z_log::WideEvent::new("app", "db open failed fallback to in-memory");
        ev.field("db_mode", db_mode)
            .field("reason", crate::log_support::short_reason(&reason));
        ev.error();
    }
    for warn_msg in crate::config::take_startup_warnings() {
        log::warn!(target: "app", "{}", warn_msg);
    }

    let quota_hub = hub.clone();
    tokio::spawn(async move {
        while let Some(ev) = quota_rx.recv().await {
            if let Ok(db) = db_for_worker.lock() {
                let _ = db.update_host_rate_limit(
                    &ev.host,
                    ev.rate_limit_remaining,
                    ev.rate_limit_limit,
                    ev.rate_limit_reset,
                );
            }
            quota_hub.emit(CoreEvent::QuotaUpdated(ev));
        }
    });

    let watch_hub = hub.clone();
    tokio::spawn(async move {
        while let Some(ev) = watch_rx.recv().await {
            watch_hub.emit(CoreEvent::WatchUpdated(ev));
        }
    });

    let auth_hub = hub.clone();
    let state_for_auth = Arc::clone(&state);
    tokio::spawn(async move {
        while auth_rx.recv().await.is_some() {
            if let Ok(db) = db_for_auth.lock() {
                let _ = crate::oauth::revoke_oauth_session(
                    &db,
                    &state_for_auth.github_token,
                    crate::oauth::RevokeReason::AuthExpired401,
                );
            }
            auth_hub.emit(CoreEvent::OAuthExpired);
        }
    });

    let affinity_hub = hub.clone();
    tokio::spawn(async move {
        while affinity_rx.recv().await.is_some() {
            affinity_hub.emit(CoreEvent::AffinityUpdated);
        }
    });

    let sync_hub = hub.clone();
    let state_for_sync = Arc::clone(&state);
    tokio::spawn(async move {
        if let Ok(res) = crate::services::run_sync_catalog(&state_for_sync, false).await {
            if res.updated {
                state_for_sync
                    .startup_catalog_synced
                    .store(true, std::sync::atomic::Ordering::Release);
                sync_hub.emit(CoreEvent::CatalogSynced);
            }
        }
    });

    // 进程启动只注册一次深链协议，不依赖 UI 挂载。
    let _ = crate::deeplink::register_windows_protocol();

    let init_token = saved_token;
    tokio::spawn(async move {
        crate::probe_and_announce_rate_limit(init_token.as_deref()).await;
        if let Some(ref tok) = init_token {
            let should_sync = db_for_startup_affinity
                .lock()
                .ok()
                .map(|db| CatalogService::should_sync_affinity(&db, crate::now_secs()))
                .unwrap_or(false);
            if should_sync
                && CatalogService::sync_github_affinity_signals_bg(
                    &db_for_startup_affinity,
                    tok,
                    None,
                )
                .await
                .is_ok()
            {
                crate::notify_affinity_updated();
            }
        }
    });

    (state, hub)
}

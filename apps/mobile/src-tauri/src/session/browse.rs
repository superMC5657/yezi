use super::{AppRow, Phase, Reply, Session, SessionState, STOPPED};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    future::Future,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;
use yezi_core::{
    forge::canonical_app_id,
    icons::{detect_image_mime, is_valid_image},
    runtime::CoreRuntime,
    services::{BrowseAction, BrowseDetail, BrowseMode, ConfirmedIcon},
    AppError, AppResult,
};

impl Session {
    pub(super) async fn running(&self) -> Reply<Arc<CoreRuntime>> {
        match &*self.phase.lock().await {
            Phase::Running { core, .. } => Ok(core.clone()),
            _ => Err(STOPPED),
        }
    }

    pub(super) async fn local<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&CoreRuntime) -> AppResult<T> + Send + 'static,
    ) -> Reply<T> {
        let core = self.running().await?;
        tokio::task::spawn_blocking(move || operation(&core))
            .await
            .map_err(|_| "local_failed")?
            .map_err(|_| "local_failed")
    }
}

#[derive(Serialize)]
pub(crate) struct Home {
    featured: Vec<AppRow>,
    recent: Vec<AppRow>,
    fallback: bool,
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn browse_home(session: SessionState<'_>, visit_seed: u32) -> Reply<Home> {
    let platform = session.platform().key();
    session
        .local(move |core| {
            let home = core
                .catalog()
                .browse_home(visit_seed.into(), &[platform.into()])?;
            Ok(Home {
                featured: home.featured.into_iter().map(AppRow::from).collect(),
                recent: home.recent.into_iter().map(AppRow::from).collect(),
                fallback: home.fallback,
            })
        })
        .await
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn favorite_apps(session: SessionState<'_>) -> Reply<Vec<AppRow>> {
    let apps = session
        .running()
        .await?
        .social()
        .favorite_apps()
        .await
        .map_err(|_| "favorites_failed")?;
    Ok(apps.into_iter().map(AppRow::from).collect())
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn toggle_favorite(session: SessionState<'_>, app_id: String) -> Reply<bool> {
    session
        .local(move |core| core.social().toggle_favorite(&app_id))
        .await
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn browse_detail(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    app_id: String,
    mode: BrowseMode,
) -> Reply<BrowseDetail> {
    #[cfg(target_os = "android")]
    let device = crate::device::device_info(app);
    #[cfg(not(target_os = "android"))]
    let device = async { None };
    session.read_detail(app_id, mode, device).await
}

/// What the rows of a list can do on this device, from details stored here. Never uses the network.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn app_actions(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    app_ids: Vec<String>,
) -> Reply<Vec<Option<BrowseAction>>> {
    session.platform().require_apk()?;
    let detail = session.running().await?.detail();
    #[cfg(target_os = "android")]
    let device = crate::device::device_info(app).await;
    #[cfg(not(target_os = "android"))]
    let device = None;
    detail
        .cached_actions(app_ids, device)
        .await
        .map_err(|_| "local_failed")
}

/// A stable code. Reasons the host gave pass through, everything else is a local failure.
fn detail_error(error: &AppError) -> &'static str {
    error
        .fetch_kind()
        .map_or("detail_failed", |kind| kind.as_str())
}

impl Session {
    async fn read_detail(
        &self,
        app_id: String,
        mode: BrowseMode,
        device: impl Future<Output = Option<crate::device::DeviceInfo>>,
    ) -> Reply<BrowseDetail> {
        let detail = self.running().await?.detail();
        let request = async {
            if self.platform().has_apk() {
                detail
                    .browse_android_detail(&app_id, mode, device.await)
                    .await
            } else {
                detail.browse_detail(&app_id, mode).await
            }
        };
        timeout(Duration::from_secs(30), Box::pin(request))
            .await
            .map_err(|_| "timeout")?
            .map_err(|error| detail_error(&error))
    }
}

// Only accept paths resolved by Core. The WebView never supplies a URL or filename.
pub(super) fn image_data(root: &Path, path: &Path) -> Option<String> {
    const LIMIT: u64 = 5 * 1024 * 1024;
    let file = path.canonicalize().ok()?;
    if !file.starts_with(root.canonicalize().ok()?) || !file.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > LIMIT as usize || !is_valid_image(&bytes) {
        return None;
    }
    Some(format!(
        "data:{};base64,{}",
        detect_image_mime(&bytes),
        STANDARD.encode(bytes)
    ))
}

// The confirmed path can be stale. Online requests let Core check freshness first.
async fn icon_path(
    online: bool,
    restore: impl Future<Output = Option<PathBuf>>,
    local: impl Future<Output = Reply<Option<PathBuf>>>,
) -> Reply<Option<PathBuf>> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    if online {
        let attempt = async {
            let _slot = SLOTS.acquire().await.ok()?;
            restore.await
        };
        if let Ok(Some(path)) = timeout(Duration::from_secs(16), Box::pin(attempt)).await {
            return Ok(Some(path));
        }
    }
    local.await
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn catalog_icon(
    session: SessionState<'_>,
    app_id: String,
    online: bool,
) -> Reply<Option<String>> {
    let app_id = canonical_app_id(&app_id).ok_or("invalid_app_id")?;
    let core = session.running().await?;
    let icons = core.icons();
    let root = icons.icons_dir();
    let restore = async { icons.restore_or_fetch_icon_cycle(&app_id).await.ok()?.path };
    let local = async {
        let cached = core
            .detail()
            .get_confirmed_icons_batch(vec![app_id.clone()])
            .await
            .map_err(|_| "icon_failed")?
            .pop()
            .flatten();
        Ok(match cached {
            Some(ConfirmedIcon::LocalPath(path)) => Some(path),
            _ => None,
        })
    };
    let Some(path) = icon_path(online, restore, local).await? else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || image_data(&root, &path))
        .await
        .map_err(|_| "icon_failed")
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::discover::{browse_apps, browse_categories, search_history};
    use serde_json::{json, to_value};
    use yezi_core::services::{BrowseStatus, DiscoverQuery};

    #[tokio::test]
    async fn local_commands_share_the_private_session_and_preserve_source_identity() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Ok((dir.path().to_owned(), dir.path().join("cache")));
        let session = Session::default();
        assert!(browse_home(&session, 1).await.is_err());
        let paths = open();
        session.open(move || paths, || {}).await.unwrap();
        let home = browse_home(&session, 42).await.unwrap();
        assert!(!home.featured.is_empty());
        assert!(home
            .featured
            .iter()
            .chain(&home.recent)
            .all(|a| a.platforms.iter().any(|p| p == "android")));
        let query = |platforms| browse_apps(&session, filter("LocalSend", "network", platforms));
        assert_eq!(query(&[]).await.unwrap().total, 0);
        let page = query(&["android"]).await.unwrap();
        let id = "localsend/localsend";
        let row = page.items.iter().find(|app| app.id == id).unwrap();
        assert!(to_value(row).unwrap().get("icon").is_none());
        assert!(catalog_icon(&session, id.into(), false)
            .await
            .unwrap()
            .is_none());
        for online in [false, true] {
            assert_eq!(
                catalog_icon(&session, "bad\nid".into(), online).await,
                Err("invalid_app_id")
            );
        }
        let detail = browse_detail(&session, id.into(), BrowseMode::Cached)
            .await
            .unwrap();
        assert_eq!(detail.status, BrowseStatus::Uncached);
        assert_eq!(detail.release_repo, id);
        assert!(!detail.description.is_empty());
        assert!(toggle_favorite(&session, id.to_uppercase()).await.unwrap());
        assert!(session.shutdown().await);
        assert!(favorite_apps(&session).await.is_err());

        let reopened = Session::default();
        let paths = open();
        reopened.open(move || paths, || {}).await.unwrap();
        let favorites = favorite_apps(&reopened).await.unwrap();
        assert_eq!(favorites[0].id, id);
        assert_eq!(favorites[0].name, row.name);
        assert!(!toggle_favorite(&reopened, id.into()).await.unwrap());
        assert!(favorite_apps(&reopened).await.unwrap().is_empty());
        assert!(reopened.shutdown().await);
    }

    #[test]
    fn detail_modes_are_explicit() {
        for (mode, expected) in [
            ("cached", BrowseMode::Cached),
            ("normal", BrowseMode::Normal),
            ("refresh", BrowseMode::Refresh),
        ] {
            let actual = serde_json::from_value::<BrowseMode>(json!(mode)).unwrap();
            assert_eq!(actual, expected);
        }
        assert!(serde_json::from_value::<BrowseMode>(json!("other")).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn online_revalidates_before_local_fallback_and_offline_never_probes() {
        let local = || async { Ok(Some(PathBuf::from("stale"))) };
        let fresh = Some(PathBuf::from("fresh"));
        assert_eq!(
            icon_path(true, std::future::ready(fresh.clone()), local()).await,
            Ok(fresh)
        );
        assert_eq!(
            icon_path(true, async { None }, local()).await,
            local().await
        );
        assert_eq!(
            icon_path(true, std::future::pending(), local()).await,
            local().await
        );
        assert_eq!(
            icon_path(false, async { panic!("offline probe") }, local()).await,
            local().await
        );
    }

    #[test]
    fn icon_transport_only_encodes_bounded_images_in_the_icon_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("icons");
        std::fs::create_dir(&root).unwrap();
        let path = root.join("app.png");
        let png = include_bytes!("../../../../../assets/brand/icons/icon.png");
        std::fs::write(&path, png).unwrap();
        assert!(image_data(&root, &path)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        let outside = root.join("../other.png");
        std::fs::write(&outside, png).unwrap();
        assert!(image_data(&root, &outside).is_none());
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(6 * 1024 * 1024)
            .unwrap();
        assert!(image_data(&root, &path).is_none());
        std::fs::write(&path, b"not an image").unwrap();
        assert!(image_data(&root, &path).is_none());
    }

    fn filter(query: &str, category: &str, platforms: &[&str]) -> DiscoverQuery {
        serde_json::from_value(json!({
            "query": query, "category": category, "platforms": platforms, "page": 1
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn history_edits_return_the_settled_list_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Ok((dir.path().to_owned(), dir.path().join("cache")));
        let session = Session::default();
        let paths = open();
        session.open(move || paths, || {}).await.unwrap();
        let edit = |change| {
            let change = serde_json::from_value(change).unwrap();
            search_history(&session, change)
        };
        assert!(edit(json!(null)).await.unwrap().is_empty());
        edit(json!({"record":"photoshop"})).await.unwrap();
        let list = edit(json!({"record":" gimp "})).await.unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.contains(&"gimp".to_string()));
        assert_eq!(edit(json!({"remove":"gimp"})).await.unwrap(), ["photoshop"]);
        assert!(session.shutdown().await);

        let reopened = Session::default();
        let paths = open();
        reopened.open(move || paths, || {}).await.unwrap();
        assert_eq!(
            search_history(&reopened, None).await.unwrap(),
            ["photoshop"]
        );
        let clear = serde_json::from_value(json!("clear")).unwrap();
        assert!(search_history(&reopened, clear).await.unwrap().is_empty());
        assert!(reopened.shutdown().await);
    }

    async fn seed(core: &CoreRuntime) {
        let item = |repo: &str, name: &str, platforms: &[&str]| {
            json!({
                "id": format!("fixture/{repo}"), "owner":"fixture", "repo":repo,
                "name":name, "description":"offline", "platforms":platforms,
                "category":"dev", "category_name":"Dev", "default_version":"latest",
                "icon":"", "icon_bg":"", "aliases":[], "stars":10, "forks":0,
                "license":"MIT", "identifiers":{}, "is_verified":false
            })
        };
        let body = serde_json::to_vec(&[
            item("droid", "Fixture Droid", &["android"]),
            item("fruit", "Fixture Fruit", &["ios"]),
            item("both", "Fixture Both", &["android", "ios"]),
        ])
        .unwrap();
        let catalog = core.catalog();
        let key = format!("document:{:064x}", 1);
        let saved = catalog
            .save_document_sources(catalog.catalog_sources().unwrap().revision, vec![key], true)
            .unwrap();
        let result = catalog
            .sync_with_documents(saved.revision, true, true, &move |_| {
                Box::pin(std::future::ready(Some(body.clone())))
            })
            .await
            .unwrap();
        assert!(result.updated && result.failed_sources == 0);
    }

    #[tokio::test]
    async fn offline_mobile_matrix_owns_platform_even_when_the_user_changes_filters() {
        use crate::session::{
            account::{account_action, mobile_account, Action},
            downloads,
            installs::InstallSupport,
            Installation, Platform,
        };
        use std::cell::Cell;
        use yezi_core::services::{AccountRequest, AccountStatus};
        for (platform, install) in [
            (Platform::Android, Installation::Source),
            (Platform::Android, Installation::Unsupported),
            (Platform::Ios, Installation::Unsupported),
        ] {
            let root = tempfile::tempdir().unwrap();
            let new_session = || Session {
                platform,
                ..Default::default()
            };
            let paths = || {
                let base = root.path().to_owned();
                move || {
                    Ok(super::super::Directories {
                        data: base.join("store"),
                        cache: base.join("cache"),
                        logs: base.join("logs"),
                    })
                }
            };
            let session = new_session();
            let core = session.open(paths(), || {}).await.unwrap();
            seed(&core).await;
            let support = || async {
                assert_eq!(platform, Platform::Android, "unexpected Android call");
                let enabled = install == Installation::Source;
                Ok(InstallSupport {
                    query: enabled,
                    install,
                    uninstall: enabled,
                })
            };
            let result = session.startup(support()).await.unwrap();
            let facts = to_value(&result.capabilities).unwrap();
            let android = platform == Platform::Android;
            assert_eq!(facts["platform"], platform.key());
            assert_eq!(facts["install"], to_value(install).unwrap());
            for key in [
                "device",
                "apk_download",
                "documents",
                "copy_verification",
                "open_verification",
                "system_theme",
                "system_proxy",
                "export_files",
                "open_links",
                "clipboard",
            ] {
                assert_eq!(facts[key], android);
            }
            for key in ["query", "uninstall"] {
                assert_eq!(facts[key], install == Installation::Source);
            }
            let home = browse_home(&session, 1).await.unwrap();
            let preview = result.apps.unwrap();
            assert!(!preview.is_empty() && !home.featured.is_empty());
            for row in preview.iter().chain(&home.featured).chain(&home.recent) {
                assert!(row.platforms.iter().any(|p| p == platform.key()));
            }
            for (filters, ids) in [
                (&["ios"][..], vec!["fixture/both", "fixture/fruit"]),
                (&["android"], vec!["fixture/both", "fixture/droid"]),
                (&[], vec![]),
            ] {
                let page = browse_apps(&session, filter("fixture", "", filters))
                    .await
                    .unwrap();
                assert_eq!(page.matched, 3);
                assert_eq!(page.platform_counts["ios"], 2);
                let mut actual: Vec<_> = page.items.iter().map(|row| row.id.as_str()).collect();
                actual.sort();
                assert_eq!(actual, ids);
            }
            let overview = browse_categories(&session, vec!["ios".into()], vec![])
                .await
                .unwrap();
            let page = browse_apps(&session, filter("", "", &["ios"]))
                .await
                .unwrap();
            assert_eq!(
                (overview.total, overview.matched),
                (page.total, page.matched)
            );
            crate::session::discover::tests::answers_without_a_device(&session, &core).await;
            assert_eq!(session.platform(), platform);
            let probed = Cell::new(false);
            let id = "fixture/both";
            let detail = session
                .read_detail(id.into(), BrowseMode::Cached, async {
                    probed.set(true);
                    None
                })
                .await
                .unwrap();
            assert_eq!(probed.get(), android);
            assert_eq!(detail.description, "offline");
            assert!(detail.apk.is_none());
            // Without device facts no row claims that a release suits this device.
            assert_eq!(
                app_actions(&session, vec![id.into()]).await,
                if android {
                    Ok(vec![None])
                } else {
                    Err("unsupported")
                }
            );
            if android {
                assert!(downloads::apk_downloads(&session).await.is_ok());
            } else {
                assert!(matches!(
                    downloads::apk_downloads(&session).await,
                    Err("unsupported")
                ));
                assert!(matches!(
                    downloads::start_apk_download(
                        &session,
                        serde_json::from_value(json!({
                            "appId": id, "selectionKey": "a".repeat(64), "attemptId": "b".repeat(32)
                        }))
                        .unwrap()
                    )
                    .await,
                    Err("unsupported")
                ));
                assert!(matches!(
                    downloads::cancel_apk_download(
                        &session,
                        serde_json::from_value(json!({
                            "attemptId":"b".repeat(32)
                        }))
                        .unwrap()
                    )
                    .await,
                    Err("unsupported")
                ));
            }
            crate::session::exports::tests::follow_the_capability(&session, android).await;
            crate::session::project::tests::reads_without_a_device(&session, id).await;
            assert!(toggle_favorite(&session, id.into()).await.unwrap());
            let account = mobile_account(&session, AccountRequest::Read)
                .await
                .unwrap();
            assert_eq!(account.status, AccountStatus::Anonymous);
            for action in [Action::Copy, Action::Open] {
                assert!(!account_action(&session, action, account.attempt)
                    .await
                    .unwrap());
            }
            let logout = mobile_account(
                &session,
                AccountRequest::Logout {
                    generation: account.generation,
                },
            )
            .await
            .unwrap();
            assert!(logout.user.is_none());
            assert_eq!(logout.status, AccountStatus::Anonymous);
            let wire = to_value(logout).unwrap();
            for key in [
                "access_token",
                "device_code",
                "github_oauth_token",
                "host_tokens",
            ] {
                assert!(wire.get(key).is_none());
            }
            assert!(session.shutdown().await);
            drop(core);
            let reopened = new_session();
            reopened.open(paths(), || {}).await.unwrap();
            assert_eq!(
                to_value(reopened.startup(support()).await.unwrap().capabilities).unwrap(),
                facts
            );
            assert_eq!(favorite_apps(&reopened).await.unwrap()[0].id, id);
            assert_eq!(
                browse_detail(&reopened, id.into(), BrowseMode::Cached)
                    .await
                    .unwrap()
                    .description,
                "offline"
            );
            assert!(reopened.shutdown().await);
        }
    }
}

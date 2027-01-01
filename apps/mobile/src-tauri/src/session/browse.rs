use super::{AppRow, Phase, Reply, Session, STOPPED};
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
    services::{BrowseDetail, BrowseMode, ConfirmedIcon},
    AppResult,
};

#[cfg(target_os = "android")]
type SessionState<'a> = tauri::State<'a, Session>;
#[cfg(not(target_os = "android"))]
type SessionState<'a> = &'a Session;

impl Session {
    pub(super) async fn running(&self) -> Reply<Arc<CoreRuntime>> {
        match &*self.0.lock().await {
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
    session
        .local(move |core| {
            let home = core
                .catalog()
                .browse_home(visit_seed.into(), &["android".into()])?;
            Ok(Home {
                featured: home.featured.into_iter().map(AppRow::from).collect(),
                recent: home.recent.into_iter().map(AppRow::from).collect(),
                fallback: home.fallback,
            })
        })
        .await
}

#[derive(Serialize)]
pub(crate) struct Page {
    items: Vec<AppRow>,
    total: usize,
    has_more: bool,
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn browse_apps(
    session: SessionState<'_>,
    query: String,
    category: String,
    platforms: Vec<String>,
    page: u32,
) -> Reply<Page> {
    session
        .local(move |core| {
            let feed = core
                .catalog()
                .browse_prefix(&query, &category, &platforms, page)?;
            Ok(Page {
                items: feed.items.into_iter().map(AppRow::from).collect(),
                total: feed.total,
                has_more: feed.has_more,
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
    let detail = session.running().await?.detail();
    let request = async {
        #[cfg(target_os = "android")]
        let device = crate::device::device_info(app).await;
        #[cfg(not(target_os = "android"))]
        let device = None;
        detail.browse_android_detail(&app_id, mode, device).await
    };
    timeout(Duration::from_secs(30), Box::pin(request))
        .await
        .map_err(|_| "detail_timeout")?
        .map_err(|_| "detail_failed")
}

// Only accept paths resolved by Core. The WebView never supplies a URL or filename.
fn image_data(root: &Path, path: &Path) -> Option<String> {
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
    use serde_json::{json, to_value};
    use yezi_core::services::BrowseStatus;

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
        let query =
            |platforms| browse_apps(&session, "LocalSend".into(), "network".into(), platforms, 1);
        assert_eq!(query(vec![]).await.unwrap().total, 0);
        let page = query(vec!["android".into()]).await.unwrap();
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
}

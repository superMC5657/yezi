use super::{AppRow, Phase, Reply, Session, STOPPED};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path, sync::Arc, time::Duration};
use tokio::time::timeout;
use yezi_core::{
    icons::{detect_image_mime, is_valid_image},
    runtime::CoreRuntime,
    services::{BrowseDetail, ConfirmedIcon},
    AppResult,
};

#[cfg(target_os = "android")]
type SessionState<'a> = tauri::State<'a, Session>;
#[cfg(not(target_os = "android"))]
type SessionState<'a> = &'a Session;

impl Session {
    async fn running(&self) -> Reply<Arc<CoreRuntime>> {
        match &*self.0.lock().await {
            Phase::Running { core, .. } => Ok(core.clone()),
            _ => Err(STOPPED),
        }
    }

    async fn local<T: Send + 'static>(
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
                .browse_apps(&query, &category, &platforms, page, None)?;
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

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Cached,
    Normal,
    Refresh,
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn browse_detail(
    session: SessionState<'_>,
    app_id: String,
    mode: Mode,
) -> Reply<BrowseDetail> {
    let detail = session.running().await?.detail();
    let request = detail.browse_detail(
        &app_id,
        matches!(mode, Mode::Cached),
        matches!(mode, Mode::Refresh),
    );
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

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn catalog_icon(
    session: SessionState<'_>,
    app_id: String,
    online: bool,
) -> Reply<Option<String>> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let core = session.running().await?;
    let icons = core.icons();
    let root = icons.icons_dir();
    let cached = core
        .detail()
        .get_confirmed_icons_batch(vec![app_id.clone()])
        .await
        .map_err(|_| "icon_failed")?
        .pop()
        .flatten();
    let path = match cached {
        Some(ConfirmedIcon::LocalPath(path)) => path,
        _ if online => {
            let attempt = async {
                let _slot = SLOTS.acquire().await.ok()?;
                icons.restore_or_fetch_icon_cycle(&app_id).await.ok()?.path
            };
            let Ok(Some(path)) = timeout(Duration::from_secs(16), Box::pin(attempt)).await else {
                return Ok(None);
            };
            path
        }
        _ => return Ok(None),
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
        let detail = browse_detail(&session, id.into(), Mode::Cached)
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
        for (mode, expected) in [("normal", Mode::Normal), ("refresh", Mode::Refresh)] {
            let actual = serde_json::from_value::<Mode>(json!(mode)).unwrap();
            assert_eq!(
                std::mem::discriminant(&actual),
                std::mem::discriminant(&expected)
            );
        }
        assert!(serde_json::from_value::<Mode>(json!("other")).is_err());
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

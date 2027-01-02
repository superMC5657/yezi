//! Project pages: similar apps, recent views, icons, README text and the handoffs out of the WebView.
use super::{browse::image_data, AppRow, Platform, Reply, SessionState};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    future::Future,
    path::Path,
    time::{Duration, SystemTime},
};
use tokio::time::timeout;
use yezi_core::{
    forge::canonical_app_id,
    icons::IconCycleResult,
    recommend::Reason,
    runtime::CoreRuntime,
    services::{BrowseMode, ConfirmedIcon, ReadmeDocument, ReadmePage},
};

#[derive(Serialize)]
pub(crate) struct Similar {
    target_id: String,
    items: Vec<SimilarRow>,
}

#[derive(Serialize)]
struct SimilarRow {
    #[serde(flatten)]
    app: AppRow,
    reasons: Vec<Reason>,
}

/// Local evidence only. An empty list means nothing relevant is known.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn similar_apps(session: SessionState<'_>, app_id: String) -> Reply<Similar> {
    let detail = session.running().await?.detail();
    let found = detail
        .similar_to(&app_id)
        .await
        .map_err(|_| "local_failed")?;
    Ok(Similar {
        target_id: found.target_id,
        items: found
            .items
            .into_iter()
            .map(|item| SimilarRow {
                app: item.app.into(),
                reasons: item.reasons,
            })
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RecentChange {
    Open(String),
    Clear,
}

/// Applies one change and returns the list after it.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn recent_views(
    session: SessionState<'_>,
    change: Option<RecentChange>,
) -> Reply<Vec<AppRow>> {
    let social = session.running().await?.social();
    let request = async {
        match change {
            Some(RecentChange::Open(id)) => social.open_recent_view(&id)?,
            Some(RecentChange::Clear) => social.clear_recent_views()?,
            None => {}
        }
        social.recent_views().await
    };
    let rows = request.await.map_err(|_| "local_failed")?;
    Ok(rows.into_iter().map(|row| row.summary.into()).collect())
}

const ICON_BATCH: usize = 48;

/// Confirmed icons already stored on this device, in request order. Never uses the network.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn confirmed_icons(
    session: SessionState<'_>,
    app_ids: Vec<String>,
) -> Reply<Vec<Option<String>>> {
    if app_ids.len() > ICON_BATCH {
        return Err("invalid_request");
    }
    let core = session.running().await?;
    let root = core.icons().icons_dir();
    let found = core
        .detail()
        .get_confirmed_icons_batch(app_ids)
        .await
        .map_err(|_| "icon_failed")?;
    tokio::task::spawn_blocking(move || {
        found
            .into_iter()
            .map(|icon| match icon {
                Some(ConfirmedIcon::LocalPath(path)) => image_data(&root, &path),
                _ => None,
            })
            .collect()
    })
    .await
    .map_err(|_| "icon_failed")
}

#[derive(Serialize)]
pub(crate) struct IconChoice {
    app_id: String,
    image: Option<String>,
    source: String,
    level: i32,
    total: usize,
    /// Only projects outside the catalog can change their icon source.
    can_cycle: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IconRead {
    /// The source recorded on this device. Never uses the network.
    Cached,
    /// The same, or the first usable source when none was recorded.
    Normal,
    Next,
}

/// Reads the saved icon source, or moves on to the next one.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn icon_source(
    session: SessionState<'_>,
    app_id: String,
    mode: IconRead,
) -> Reply<IconChoice> {
    let app_id = canonical_app_id(&app_id).ok_or("invalid_app_id")?;
    let icons = session.running().await?.icons();
    if mode == IconRead::Cached {
        let local = icons.clone();
        let id = app_id.clone();
        let saved = tokio::task::spawn_blocking(move || local.saved_icon_source(&id))
            .await
            .map_err(|_| "icon_failed")?
            .map_err(|_| "icon_failed")?;
        // Level 0 means that no source has been recorded yet.
        return Ok(IconChoice {
            app_id,
            image: None,
            can_cycle: saved.as_ref().is_none_or(|row| !row.is_cataloged),
            level: saved.as_ref().map_or(0, |row| row.level),
            total: saved.as_ref().map_or(0, |row| row.total_levels),
            source: saved.map(|row| row.source).unwrap_or_default(),
        });
    }
    let request = async {
        if mode == IconRead::Next {
            icons.cycle_app_icon(&app_id).await
        } else {
            icons.restore_or_fetch_icon_cycle(&app_id).await
        }
    };
    let found: IconCycleResult = timeout(Duration::from_secs(20), Box::pin(request))
        .await
        .map_err(|_| "icon_timeout")?
        .map_err(|_| "icon_failed")?;
    let root = icons.icons_dir();
    let path = found.path;
    let image = tokio::task::spawn_blocking(move || path.and_then(|path| image_data(&root, &path)))
        .await
        .map_err(|_| "icon_failed")?;
    Ok(IconChoice {
        app_id,
        image,
        source: found.source,
        level: found.level,
        total: found.total_levels,
        can_cycle: !found.is_cataloged,
    })
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn readme_page(
    session: SessionState<'_>,
    app_id: String,
    mode: BrowseMode,
) -> Reply<ReadmePage> {
    let detail = session.running().await?.detail();
    detail
        .readme(&app_id, mode, Duration::from_secs(30))
        .await
        .map_err(|_| "readme_failed")
}

/// Resolves links, images and headings of one README. Does not read or send anything.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn prepare_readme(
    markdown: String,
    owner: String,
    repo: String,
    forge_host: String,
    dark: bool,
) -> Reply<ReadmeDocument> {
    tokio::task::spawn_blocking(move || {
        CoreRuntime::prepare_readme(&markdown, &owner, &repo, &forge_host, dark)
    })
    .await
    .map_err(|_| "readme_failed")
}

/// Downloads a README image through the shared cache. The WebView never connects to the host itself.
#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn readme_image(
    session: SessionState<'_>,
    app_id: String,
    url: String,
) -> Reply<Option<String>> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
    let core = session.running().await?;
    let root = core.icons().cache_dir();
    let detail = core.detail();
    let request = async {
        let _slot = SLOTS.acquire().await.ok()?;
        detail.fetch_or_cache_asset(&url, Some(&app_id)).await.ok()
    };
    let Ok(Some(path)) = timeout(Duration::from_secs(30), Box::pin(request)).await else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || image_data(&root, &path))
        .await
        .map_err(|_| "image_failed")
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Handoff {
    /// Opens a web page in the system browser.
    Link(String),
    Text(String),
    /// Base64 of a PNG drawn by the page.
    Image(String),
}

/// Hands one link, text or picture to the system. Returns whether the system accepted it.
#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn hand_off(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    item: Handoff,
) -> Reply<bool> {
    let cache = session.running().await?.icons().cache_dir();
    #[cfg(target_os = "android")]
    let send = |command, args| crate::device::invoke(&app, command, args);
    #[cfg(not(target_os = "android"))]
    let send = |_, _| async { None };
    Ok(deliver(session.platform(), item, &cache, send).await)
}

const TEXT_LIMIT: usize = 200 * 1024;
const IMAGE_LIMIT: usize = 12 * 1024 * 1024;

fn store_copied_image(cache: &Path, encoded: &str) -> Option<String> {
    if encoded.len() > IMAGE_LIMIT / 3 * 4 + 4 {
        return None;
    }
    let bytes = STANDARD.decode(encoded).ok()?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let dir = cache.join("clipboard");
    std::fs::create_dir_all(&dir).ok()?;
    // The clipboard holds one picture, so earlier files are no longer reachable.
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "png") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let name = format!("{stamp}.png");
    std::fs::write(dir.join(&name), bytes).ok()?;
    Some(name)
}

async fn deliver<F: Future<Output = Option<Value>>>(
    platform: Platform,
    item: Handoff,
    cache: &Path,
    send: impl FnOnce(&'static str, Value) -> F,
) -> bool {
    let (links, clipboard) = (platform.has_links(), platform.has_clipboard());
    let (command, args) = match item {
        Handoff::Link(url) if links => {
            let Ok(url) = yezi_core::validate_external_http_url(&url) else {
                return false;
            };
            ("openLink", json!({ "url": url }))
        }
        Handoff::Text(text) if clipboard && !text.is_empty() && text.len() <= TEXT_LIMIT => {
            ("copyText", json!({ "text": text }))
        }
        Handoff::Image(encoded) if clipboard => {
            let cache = cache.to_owned();
            let stored =
                tokio::task::spawn_blocking(move || store_copied_image(&cache, &encoded)).await;
            let Ok(Some(name)) = stored else {
                return false;
            };
            ("copyImage", json!({ "name": name }))
        }
        _ => return false,
    };
    let receipt = timeout(Duration::from_secs(3), send(command, args)).await;
    receipt
        .ok()
        .flatten()
        .is_some_and(|row| row["done"] == true)
}

#[cfg(all(test, not(target_os = "android")))]
pub(super) mod tests {
    use super::super::Session;
    use super::*;
    use std::cell::RefCell;

    const PNG: &[u8] = include_bytes!("../../../../../assets/brand/icons/icon.png");

    #[tokio::test]
    async fn handoffs_need_the_capability_a_safe_payload_and_a_native_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let image = || Handoff::Image(STANDARD.encode(PNG));
        let text = || Handoff::Text("cargo install yezi".into());
        let link = |url: &str| Handoff::Link(url.into());
        let never = |_, _| async { panic!("unexpected native call") };
        for item in [image(), text(), link("https://example.org")] {
            assert!(!deliver(Platform::Ios, item, dir.path(), never).await);
        }
        assert!(!dir.path().join("clipboard").exists());
        for url in [
            "market://details?id=a",
            "intent://a#Intent;end",
            "javascript:alert(1)",
            "https://user:secret@example.org",
            "file:///data/data/com.yezi.mobile",
        ] {
            assert!(!deliver(Platform::Android, link(url), dir.path(), never).await);
        }
        for item in [
            Handoff::Text(String::new()),
            Handoff::Text("a".repeat(TEXT_LIMIT + 1)),
            Handoff::Image("not base64".into()),
            Handoff::Image(STANDARD.encode("<svg/>")),
        ] {
            assert!(!deliver(Platform::Android, item, dir.path(), never).await);
        }
        let sent = RefCell::new(Vec::new());
        for item in [link("HTTPS://example.org/a"), text(), image(), image()] {
            let done = deliver(Platform::Android, item, dir.path(), |command, args| {
                sent.borrow_mut().push((command, args));
                async { Some(json!({"done": true})) }
            });
            assert!(done.await);
        }
        let sent = sent.into_inner();
        assert_eq!(
            sent[0],
            ("openLink", json!({"url":"https://example.org/a"}))
        );
        assert_eq!(sent[1].0, "copyText");
        let files: Vec<_> = std::fs::read_dir(dir.path().join("clipboard"))
            .unwrap()
            .flatten()
            .map(|file| file.file_name().into_string().unwrap())
            .collect();
        assert_eq!(files, [sent[3].1["name"].as_str().unwrap()]);
        for receipt in [None, Some(json!({})), Some(json!({"done": false}))] {
            assert!(
                !deliver(Platform::Android, text(), dir.path(), |_, _| async {
                    receipt
                })
                .await
            );
        }
    }

    /// Everything a project page reads stays available without an ABI, an installer or a bridge.
    pub(in crate::session) async fn reads_without_a_device(session: &Session, id: &str) {
        let similar = similar_apps(session, id.into()).await.unwrap();
        assert_eq!(similar.target_id, id);
        for row in &similar.items {
            assert!(row.app.id != id && !row.reasons.is_empty());
        }
        assert!(recent_views(session, None).await.unwrap().is_empty());
        let opened = recent_views(session, Some(RecentChange::Open(id.to_uppercase())))
            .await
            .unwrap();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].id, id);
        let cleared = recent_views(session, Some(RecentChange::Clear)).await;
        assert!(cleared.unwrap().is_empty());
        assert!(
            recent_views(session, Some(RecentChange::Open("bad id".into())))
                .await
                .is_err()
        );
        let icons = confirmed_icons(session, vec![id.into(), "not a repository".into()]).await;
        assert_eq!(icons.unwrap(), [None, None]);
        assert!(confirmed_icons(session, vec![id.into(); ICON_BATCH + 1])
            .await
            .is_err());
        let page = readme_page(session, id.into(), BrowseMode::Cached)
            .await
            .unwrap();
        assert!(page.app_id == id && page.variants.is_empty() && page.unchecked);
        let text = "[Guide](docs/guide.md)\n\n## Usage".to_string();
        let owner = || "fixture".to_string();
        let ready = prepare_readme(text, owner(), owner(), "github.com".into(), false)
            .await
            .unwrap();
        assert_eq!(ready.headings.len(), 1);
        for mode in [IconRead::Cached, IconRead::Normal, IconRead::Next] {
            let refused = icon_source(session, "not a repository".into(), mode).await;
            assert_eq!(refused.err(), Some("invalid_app_id"));
        }
        // A page opened without the network still tells that no source was chosen yet.
        let unread = icon_source(session, "fixture/uncataloged".into(), IconRead::Cached).await;
        let unread = unread.unwrap();
        assert!(unread.can_cycle && unread.level == 0 && unread.image.is_none());
        assert!(
            !hand_off(session, Handoff::Link("market://details?id=a".into()))
                .await
                .unwrap()
        );
        // No supported host, so nothing is requested.
        let local = readme_image(session, id.into(), "file:///etc/passwd".into()).await;
        assert_eq!(local.unwrap(), None);
    }
}

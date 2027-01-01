use super::{Reply, SessionState};

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn save_appearance(
    session: SessionState<'_>,
    key: String,
    value: String,
) -> Reply<()> {
    session
        .local(move |core| core.settings().save_appearance(&key, &value))
        .await
}

const ANCHOR: &str = "ui.mobile.settings_anchor";

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Anchor {
    Appearance,
    Network,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn settings_anchor(
    session: SessionState<'_>,
    anchor: Option<Anchor>,
) -> Reply<Option<Anchor>> {
    session
        .local(move |core| {
            let settings = core.settings();
            if let Some(anchor) = anchor {
                settings.ui_prefs_set(ANCHOR, &serde_json::to_string(&anchor)?)?;
                return Ok(Some(anchor));
            }
            Ok(settings
                .ui_prefs_get(ANCHOR)?
                .and_then(|value| serde_json::from_str(&value).ok()))
        })
        .await
}

#[cfg(target_os = "android")]
#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn apply_theme(
    app: tauri::AppHandle,
    dark: bool,
    follow_system: Option<bool>,
) -> Reply<bool> {
    crate::device::invoke(
        &app,
        "applyTheme",
        serde_json::json!({ "dark": dark, "followSystem": follow_system.unwrap_or(false) }),
    )
    .await
    .and_then(|result| result.get("dark")?.as_bool())
    .ok_or("theme_unavailable")
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::{snapshot, Session};

    #[tokio::test]
    async fn settings_survive_reopen_and_navigation_is_not_a_business_setting() {
        let root = tempfile::tempdir().unwrap();
        let paths = || (root.path().to_owned(), root.path().join("cache"));
        let session = Session::default();
        let first = paths();
        session.open(move || Ok(first), || {}).await.unwrap();
        for (key, value) in [
            ("language", "en-US"),
            ("theme", "light"),
            ("theme", "dark"),
            ("ui_scale", "150"),
            ("font_size", "16"),
        ] {
            save_appearance(&session, key.into(), value.into())
                .await
                .unwrap();
        }
        for (key, value) in [
            ("theme", "unknown"),
            ("ui_scale", "700"),
            ("active_mirror", "direct"),
            ("github_oauth_token", "value"),
        ] {
            assert!(save_appearance(&session, key.into(), value.into())
                .await
                .is_err());
        }
        assert_eq!(settings_anchor(&session, None).await.unwrap(), None);
        settings_anchor(&session, Some(Anchor::Network))
            .await
            .unwrap();
        assert!(session.shutdown().await);

        let reopened = Session::default();
        let second = paths();
        let core = reopened.open(move || Ok(second), || {}).await.unwrap();
        let display = snapshot(&core).await.unwrap().appearance.unwrap();
        assert_eq!(display["language"].value, "en-US");
        assert_eq!(display["theme"].value, "dark");
        assert_eq!(display["font_size"].value, "16");
        assert_eq!(display["ui_scale"].value, "150");
        assert_eq!(
            settings_anchor(&reopened, None).await.unwrap(),
            Some(Anchor::Network)
        );
        assert!(!core.settings().get_settings().unwrap().contains_key(ANCHOR));
        assert!(reopened.shutdown().await);
    }
}

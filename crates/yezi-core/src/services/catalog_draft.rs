//! 从仓库摘要补全并保存收录草稿。详情或图标不可用时保留摘要中的可用信息。

use crate::{
    db::CustomAppEntry,
    github::models::CatalogItem,
    models::{AppCore, AppSummary},
    AppError, AppResult, AppState,
};

/// 供界面提前展示本地化提示，保存前仍由核心校验。
pub fn unsupported_forge(app: &AppSummary) -> Option<&str> {
    app.core
        .forge
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("github"))
        .or_else(|| app.core.id.split_once(':').map(|(prefix, _)| prefix))
}

fn normalize_source(summary: AppSummary) -> AppResult<AppCore> {
    let id = super::require_app_id(&summary.core.id).map_err(AppError::new)?;
    if let Some(forge) = unsupported_forge(&summary) {
        return Err(AppError::new(format!(
            "仅支持 GitHub owner/repo，{forge} 形态 id 暂不收录：{id}"
        )));
    }
    let mut app = summary.core;
    let (owner, repo) = id
        .split_once('/')
        .ok_or_else(|| AppError::new(format!("无法识别的应用标识: {id}")))?;
    // 保留摘要中的原始大小写，用于生成区分大小写的安装目录和原生标识。
    for (field, expected) in [(&mut app.owner, owner), (&mut app.repo, repo)] {
        let supplied = field.trim();
        if !supplied.is_empty() && supplied.to_lowercase() != expected {
            return Err(AppError::new(format!("仓库坐标与应用标识不一致: {id}")));
        }
        *field = first_non_blank(&[supplied, expected]).to_owned();
    }
    app.id = id;
    Ok(app)
}

pub(super) async fn move_in_to_draft(
    state: &AppState,
    summary: AppSummary,
) -> AppResult<CustomAppEntry> {
    let mut app = normalize_source(summary)?;
    if !CatalogItem::is_concrete_license(&app.license) {
        if let Ok(detail) =
            super::catalog_detail::get_app_details(state, app.id.clone(), false).await
        {
            merge_detail(&mut app, detail.core);
        }
    }
    let remote = crate::icons::restore_or_fetch_icon_cycle(state, app.id.clone())
        .await
        .ok()
        .map(|cycle| cycle.remote_url);
    super::catalog_custom::write_custom_draft(
        state,
        build_draft(app, remote),
        super::DraftWrite::MoveIn,
    )
}

fn merge_detail(app: &mut AppCore, detail: AppCore) {
    if app.description.trim().is_empty() {
        app.description = detail.description;
    }
    if detail
        .description_en
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        app.description_en = detail.description_en;
    }
    if CatalogItem::is_concrete_license(&detail.license) {
        app.license = detail.license;
    }
    if detail.homepage.as_deref().is_some_and(is_remote_http_url) {
        app.homepage = detail.homepage;
    }
    if !detail.platforms.is_empty() {
        app.platforms = detail.platforms;
    }
    if !yezi_model::is_placeholder_version(&detail.latest_version) {
        app.latest_version = detail.latest_version;
    }
}

fn is_remote_http_url(url: &str) -> bool {
    CatalogItem::is_remote_http_icon(&url.to_ascii_lowercase())
}

fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut result = Vec::new();
    for value in values {
        if !value.is_empty() && !result.contains(&value) {
            result.push(value);
        }
    }
    result
}

fn platforms(input: &[String], text: &str) -> Vec<String> {
    let normalized = unique(
        input
            .iter()
            .map(|p| p.trim().to_lowercase())
            .filter(|p| p != "other"),
    );
    if !normalized.is_empty() {
        return normalized;
    }
    let text = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    match (text.contains("android"), has(&["ios", "iphone", "ipad"])) {
        (true, false) => return vec!["android".into()],
        (false, true) => return vec!["ios".into()],
        _ => {}
    }
    let desktop = [
        (
            "windows",
            has(&["windows", "win32", "win64", "winui", "wpf"]),
        ),
        (
            "macos",
            has(&["macos", "mac os", "darwin", "appkit", "cocoa"]),
        ),
        (
            "linux",
            has(&["linux", "appimage", "flatpak"])
                || text
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|s| s == "deb"),
        ),
    ];
    let single = desktop.iter().filter(|(_, hit)| *hit).count() == 1;
    desktop
        .into_iter()
        .filter(|(_, hit)| !single || *hit)
        .map(|(p, _)| p.into())
        .collect()
}

fn first_non_blank<'a>(values: &[&'a str]) -> &'a str {
    values
        .iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn build_draft(app: AppCore, remote: Option<String>) -> CatalogItem {
    let id = app.id;
    let owner = app.owner.as_str();
    let repo = app.repo.as_str();
    let name = first_non_blank(&[&app.name, repo]);
    let description = first_non_blank(&[&app.description, &app.name, &id]);
    let description_en = app.description_en.filter(|v| !v.trim().is_empty());
    let category = app.category.trim().to_ascii_lowercase();
    let (category, category_name) =
        if crate::db::custom_apps::OFFICIAL_CATEGORIES.contains(&category.as_str()) {
            (
                category.as_str(),
                first_non_blank(&[&app.category_name, &category]),
            )
        } else {
            let guessed = crate::github::http::guess_category(
                Some(&format!("{name} {repo} {description}")),
                description_en.as_deref(),
                &[],
            );
            (guessed.key, guessed.name)
        };
    let platforms = platforms(&app.platforms, &format!("{repo} {name} {description}"));
    let install_dirs = unique([repo.to_owned(), repo.to_lowercase()]);
    let mut candidates = install_dirs.clone();
    let compact = repo.to_lowercase().replace(['.', '-'], "");
    if !compact.is_empty() && !candidates.contains(&compact) {
        candidates.push(compact);
    }
    let identifiers = platforms
        .iter()
        .map(|platform| {
            let values = if platform == "windows" {
                candidates.iter().map(|s| format!("{s}.exe")).collect()
            } else {
                candidates.clone()
            };
            (platform.clone(), values)
        })
        .collect();
    let publisher = owner
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'))
        .filter_map(|part| {
            let mut chars = part.chars();
            Some(format!(
                "{}{}",
                chars.next()?.to_uppercase(),
                chars.as_str()
            ))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let icon = remote
        .as_deref()
        .into_iter()
        .chain([app.icon.as_str()])
        .map(str::trim)
        .find(|url| is_remote_http_url(url))
        .unwrap_or_default();
    let homepage = app
        .homepage
        .as_deref()
        .map(str::trim)
        .filter(|s| is_remote_http_url(s))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("https://github.com/{owner}/{repo}"));
    CatalogItem {
        aliases: unique([name.to_lowercase(), repo.to_lowercase(), id.clone()]),
        name: name.into(),
        owner: owner.into(),
        repo: repo.into(),
        icon: icon.into(),
        icon_bg: first_non_blank(&[&app.icon_bg, crate::github::http::DEFAULT_ICON_BG]).into(),
        description: description.into(),
        id,
        description_en,
        category: category.into(),
        category_name: category_name.into(),
        alternatives: app.alternatives,
        default_version: if yezi_model::is_placeholder_version(&app.latest_version) {
            "v0.1.0".into()
        } else {
            app.latest_version.trim().into()
        },
        released_at: None,
        added_at: app.added_at,
        license: first_non_blank(&[&app.license, "OpenSource"]).into(),
        stars: app.stars,
        forks: app.forks,
        is_verified: false,
        homepage: Some(homepage),
        install_dirs,
        search_subdirs: vec!["bin".into()],
        publishers: unique([publisher]),
        platforms,
        identifiers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn from_summary(summary: AppSummary, remote: Option<String>) -> CatalogItem {
        build_draft(normalize_source(summary).unwrap(), remote)
    }

    fn make_summary(id: &str, platforms: &[&str]) -> AppSummary {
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

    #[test]
    fn move_in_draft_identifiers() {
        let app = make_summary(
            "Acme/My-Tool.X",
            &[" Windows ", "windows", "other", "linux"],
        );
        let item = from_summary(app, None);
        assert_eq!(
            item.identifiers["windows"],
            ["My-Tool.X.exe", "my-tool.x.exe", "mytoolx.exe"]
        );
        assert_eq!(
            item.identifiers["linux"],
            ["My-Tool.X", "my-tool.x", "mytoolx"]
        );
        assert_eq!(item.platforms, ["windows", "linux"]);
    }

    #[test]
    fn move_in_draft_icon() {
        let mut app = make_summary("Acme/Tool", &[]);
        app.core.icon = "https://example.com/app.png".into();
        let build = from_summary;
        assert_eq!(
            build(app.clone(), Some(" https://example.com/chosen.png ".into())).icon,
            "https://example.com/chosen.png"
        );
        assert_eq!(
            build(app.clone(), Some("data:image/png;base64,x".into())).icon,
            app.core.icon
        );
        app.core.icon = " http://example.com/summary.png ".into();
        assert_eq!(
            build(app.clone(), None).icon,
            "http://example.com/summary.png"
        );
        for invalid in [
            "",
            "   ",
            "local.png",
            "/icons/app.png",
            "data:image/png;base64,x",
        ] {
            app.core.icon = invalid.into();
            assert!(build(app.clone(), None).icon.is_empty());
        }
    }

    #[test]
    fn move_in_draft_infers_missing_metadata() {
        let mut app = make_summary("Acme/Player", &["other"]);
        app.core.category.clear();
        app.core.category_name.clear();
        app.core.description = "Android video player".into();
        let item = from_summary(app, None);
        assert_eq!(item.category, "media");
        assert_eq!(item.category_name, "影音视听");
        assert_eq!(item.platforms, ["android"]);
        assert_eq!(item.identifiers["android"], ["Player", "player"]);
        let desktop = from_summary(make_summary("Acme/tool", &[]), None);
        assert_eq!(desktop.platforms, ["windows", "macos", "linux"]);
        assert_eq!(desktop.identifiers["macos"], ["tool"]);
    }

    #[test]
    fn rejects_forge_sources_before_enrichment() {
        let mut app = make_summary("acme/tool", &[]);
        assert!(normalize_source(app.clone()).is_ok());
        app.core.forge = Some("codeberg".into());
        assert!(normalize_source(app)
            .unwrap_err()
            .to_string()
            .contains("codeberg"));
        for id in ["codeberg:acme/tool", "gh:acme/tool", "xyz:acme/tool"] {
            assert!(normalize_source(make_summary(id, &[])).is_err());
        }
    }

    #[test]
    fn enriches_placeholder_metadata_and_preserves_summary_description() {
        let mut app = make_summary("Acme/Tool", &[]);
        app.core.license = "OpenSource".into();
        app.core.category = "external".into();
        let mut detail = make_summary("Acme/Tool", &["darwin-arm64"]).core;
        detail.description = "detail".into();
        detail.homepage = Some("https://example.com/tool".into());
        detail.latest_version = "v2".into();
        merge_detail(&mut app.core, detail);
        let item = from_summary(app, None);
        assert_eq!(item.license, "MIT");
        assert_eq!(item.description, "Acme/Tool description");
        assert_eq!(item.homepage.as_deref(), Some("https://example.com/tool"));
        assert_eq!(item.default_version, "v2");
        assert_eq!(item.identifiers["darwin-arm64"], ["Tool", "tool"]);
        assert_eq!(item.id, "acme/tool");
        assert_eq!(item.category, "dev");
        assert!(!item.is_verified);
        assert_eq!(item.aliases, ["tool", "acme/tool"]);
        assert_eq!(item.install_dirs, ["Tool", "tool"]);
        assert_eq!(item.search_subdirs, ["bin"]);
        assert_eq!(item.publishers, ["Acme"]);
    }

    #[test]
    fn draft_preserves_explicit_platforms_and_never_invents_a_license() {
        for (raw, expected) in [
            ("", "OpenSource"),
            ("OpenSource", "OpenSource"),
            ("MIT", "MIT"),
        ] {
            let mut app = make_summary("o/AtlasPlayer", &["windows"]);
            app.core.license = raw.into();
            app.core.category.clear();
            app.core.description = "Android video player".into();
            let draft = from_summary(app, None);
            assert_eq!(draft.license, expected);
            assert_eq!(draft.category, "media");
            assert_eq!(draft.platforms, ["windows"]);
            assert_eq!(draft.identifiers.len(), 1);
            assert_eq!(draft.publishers, ["O"]);
        }
    }

    #[test]
    fn rejects_invalid_or_conflicting_coordinates() {
        for (id, owner, repo) in [
            ("broken", "Acme", ""),
            ("", "Acme", "Tool"),
            ("Acme/Tool", "Someone", "Tool"),
            ("Acme/Tool", "Acme", "Other"),
            ("Acme/Tool", "Someone", "Other"),
        ] {
            let mut app = make_summary(id, &[]);
            app.core.owner = owner.into();
            app.core.repo = repo.into();
            app.core.name = "DisplayName".into();
            assert!(normalize_source(app).is_err(), "{id} / {owner} / {repo}");
        }
    }

    #[test]
    fn bare_trend_placeholders_produce_the_same_draft_in_both_shells() {
        let build = |version: &str, category: &str| {
            let mut app = make_summary("Acme/AtlasPlayer", &[]);
            app.core.latest_version = version.into();
            app.core.category = category.into();
            app.core.category_name = category.into();
            from_summary(app, None)
        };
        let gpui = build("", "");
        assert_eq!(gpui.category, "media");
        assert_eq!(gpui.category_name, "影音视听");
        assert_eq!(gpui.default_version, "v0.1.0");
        for (version, category) in [
            ("latest", "external"),
            (" LATEST ", "External"),
            ("...", "unknown"),
        ] {
            let tauri = build(version, category);
            assert_eq!(
                serde_json::to_value(&tauri).unwrap(),
                serde_json::to_value(&gpui).unwrap()
            );
        }
        let explicit = build("v4.1", "office");
        assert_eq!(explicit.category, "office");
        assert_eq!(explicit.default_version, "v4.1");
    }

    #[test]
    fn placeholder_detail_does_not_erase_real_version() {
        let mut summary = make_summary("Acme/Tool", &[]);
        let mut detail = summary.core.clone();
        detail.latest_version = "latest".into();
        merge_detail(&mut summary.core, detail);
        assert_eq!(from_summary(summary, None).default_version, "v1.0.0");
    }

    #[test]
    fn canonical_id_fills_missing_coordinates_without_using_display_name() {
        let mut app = make_summary("Acme/Tool", &["windows"]);
        app.core.name = " Display Name ".into();
        app.core.owner.clear();
        app.core.repo = "  ".into();
        let item = from_summary(app, None);
        assert_eq!(item.id, "acme/tool");
        assert_eq!(item.owner, "acme");
        assert_eq!(item.repo, "tool");
        assert_eq!(item.name, "Display Name");
        assert_eq!(item.identifiers["windows"], ["tool.exe"]);
    }

    #[test]
    fn first_non_blank_trims_and_skips_empty_candidates() {
        assert_eq!(first_non_blank(&[" ", "", "  title ", "fallback"]), "title");
        assert_eq!(first_non_blank(&[" ", ""]), "");
    }
}

//! 从仓库摘要或仓库地址补全并保存收录草稿。详情或图标不可用时保留摘要中的可用信息。

use crate::{
    db::CustomAppEntry,
    forge::{ForgeType, RepositoryUrlParser, UniversalRepoCoord},
    github::models::CatalogItem,
    models::{AppCore, AppSummary},
    repositories::{detail_service, DetailSources},
    AppError, AppResult, AppState,
};

/// 按仓库地址新建草稿的结果。地址写错、已有条目属于正常情况，由界面各自给出提示；
/// 取不到仓库信息时返回错误。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RepoDraft {
    Created {
        entry: Box<CustomAppEntry>,
    },
    /// 不是 GitHub 仓库地址。
    InvalidRepo,
    /// 收录页里已有同一仓库的条目，状态不限。
    DraftExists {
        id: String,
    },
    /// 应用目录里已经有这个仓库。
    Cataloged {
        id: String,
    },
}

/// 识别用户填写的 GitHub 仓库：`owner/repo`、`@owner/repo`、仓库或其子页面的网址，协议可省略。
pub fn parse_github_repo(input: &str) -> Option<UniversalRepoCoord> {
    let text = input.trim().trim_start_matches('@');
    let coord = RepositoryUrlParser::parse(text)
        .or_else(|| RepositoryUrlParser::parse(&format!("https://{text}")))?;
    let host = coord.host.strip_prefix("www.").unwrap_or(&coord.host);
    let default_host = ForgeType::GitHub.default_host();
    (coord.forge == ForgeType::GitHub && host == default_host).then(|| UniversalRepoCoord {
        host: default_host.to_owned(),
        ..coord
    })
}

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
    Box::pin(save_with_icon(state, app, None)).await
}

async fn save_with_icon(
    state: &AppState,
    mut app: AppCore,
    raw: Option<yezi_model::catalog_models::GitHubLicense>,
) -> AppResult<CustomAppEntry> {
    // 只在用户移入或新建草稿时补探，不给搜索列表逐条增加请求。
    let auth = yezi_catalog::RequestCredential::github(state)?;
    let probe = yezi_catalog::license_probe::github_draft(
        &app.owner,
        &app.repo,
        auth.token(),
        raw.as_ref(),
        &app.license,
        &app.description,
    );
    let (license, remote) = tokio::join!(
        auth.scope(&state.signals, probe),
        crate::icons::restore_or_fetch_icon_cycle(state, app.id.clone())
    );
    auth.check_current(state)?;
    if let Some(license) = license {
        app.license = license;
    }
    let remote = remote.ok().map(|cycle| cycle.remote_url);
    super::catalog_custom::write_custom_draft(
        state,
        build_draft(app, remote),
        super::DraftWrite::MoveIn,
    )
}

/// 按仓库地址取得名称、简介、协议、版本、平台与图标，保存为草稿。
pub(super) async fn draft_from_repo(state: &AppState, input: &str) -> AppResult<RepoDraft> {
    let Some(coord) = parse_github_repo(input) else {
        return Ok(RepoDraft::InvalidRepo);
    };
    let id = super::require_app_id(&coord.to_app_id()).map_err(AppError::new)?;
    if state.db()?.get_custom_app(&id)?.is_some() {
        return Ok(RepoDraft::DraftExists { id });
    }
    if state.catalog.get_trusted_catalog_item(&id).is_some() {
        return Ok(RepoDraft::Cataloged { id });
    }
    let (app, raw) = Box::pin(fetch_repo(state, &coord, None)).await?;
    repo_draft_outcome(Box::pin(save_with_icon(state, app, raw)).await)
}

fn repo_draft_outcome(result: AppResult<CustomAppEntry>) -> AppResult<RepoDraft> {
    match result {
        Ok(entry) => Ok(RepoDraft::Created {
            entry: Box::new(entry),
        }),
        // 联网期间同一仓库可能已从别处移入。
        Err(AppError::DraftIdConflict(id)) => Ok(RepoDraft::DraftExists { id }),
        Err(AppError::DraftAlreadyCataloged(id)) => Ok(RepoDraft::Cataloged { id }),
        Err(error) => Err(error),
    }
}

/// 草稿单独记录推导字段的来源，旧草稿和用户手填的平台按显式声明处理。
pub(super) async fn save_editor_draft(
    state: &AppState,
    mut item: CatalogItem,
    intent: super::DraftWrite,
    base: Option<&str>,
) -> AppResult<CustomAppEntry> {
    use crate::db::custom_apps::{resolve_license_gate, validate_custom_item, ValidateMode};
    let id = validate_custom_item(&item, ValidateMode::DraftLenient, &resolve_license_gate())
        .map_err(AppError::invalid_input)?;
    let (previous, was_inferred) = {
        let db = state.db()?;
        (
            db.get_custom_app(&id)?.map(|entry| entry.item),
            db.draft_platforms_inferred(&id)?,
        )
    };
    let inferred = item.platforms.is_empty()
        || (was_inferred
            && previous.as_ref().is_some_and(|old| {
                old.platforms == item.platforms && old.identifiers == item.identifiers
            }));
    let source = previous
        .as_ref()
        .map(CatalogItem::effective_release_repo)
        .transpose()?
        .unwrap_or_else(|| id.clone());
    let target = item.effective_release_repo()?;
    if !target.eq_ignore_ascii_case(&source) {
        let auth = yezi_catalog::RequestCredential::github(state)?;
        let lookup = crate::github::detail_fetch::draft_release(&item, auth.token(), base);
        let result = auth.scope(&state.signals, lookup).await;
        auth.check_current(state)?;
        let (tag, platforms) = match result {
            Ok(value) => value,
            Err(_) if target.eq_ignore_ascii_case(&id) => (String::new(), Vec::new()),
            Err(err) => return Err(err.into()),
        };
        item.default_version = tag;
        item.released_at = None;
        if inferred {
            item.platforms = platforms;
            item.identifiers
                .retain(|key, _| item.platforms.contains(key));
            for platform in &item.platforms {
                item.identifiers.entry(platform.clone()).or_insert_with(|| {
                    vec![if platform == "windows" {
                        format!("{}.exe", item.repo)
                    } else {
                        item.repo.clone()
                    }]
                });
            }
        }
    }
    // Edit 的版本令牌在网络请求之后、同一写事务内检查。
    let db = state.db()?;
    state
        .catalog
        .write_editor_draft(&db, item, intent, inferred)
}

async fn fetch_repo(
    state: &AppState,
    coord: &UniversalRepoCoord,
    api_base: Option<&str>,
) -> AppResult<(AppCore, Option<yezi_model::catalog_models::GitHubLicense>)> {
    let auth = yezi_catalog::RequestCredential::github(state)?;
    let lookup = super::catalog_search::lookup_github_repo(state, coord, &auth, api_base);
    let summary = auth.scope(&state.signals, lookup).await;
    auth.check_current(state)?;
    let (summary, raw) = summary
        .ok_or_else(|| AppError::Http(format!("未能读取 {}/{}", coord.owner, coord.repo)))?;
    let mut app = normalize_source(summary)?;
    // 用户多半按小写填写，仓库名以 GitHub 返回的大小写为准。
    if app.name.eq_ignore_ascii_case(&app.repo) {
        app.repo = app.name.clone();
    }
    let sources = DetailSources {
        github_api_base: api_base,
        forge: None,
    };
    let detail = detail_service::resolve_app_detail(state, sources, &app.id, false);
    if let Ok(detail) = Box::pin(detail).await {
        merge_detail(&mut app, detail.core);
    }
    // 当前仓库声明优先于详情缓存，主许可探测仍使用原始字段。
    if let Some(id) = raw.as_ref().and_then(|lic| lic.resolve()) {
        app.license = id;
    }
    Ok((app, raw))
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
        release_repo: None,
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
    fn repo_input_accepts_common_github_forms_and_keeps_case() {
        for input in [
            "RustDesk/rustdesk",
            " @RustDesk/rustdesk ",
            "github.com/RustDesk/rustdesk",
            "www.github.com/RustDesk/rustdesk",
            "https://github.com/RustDesk/rustdesk.git",
            "https://github.com/RustDesk/rustdesk/releases/tag/1.4",
            "https://github.com/RustDesk/rustdesk?tab=readme-ov-file#install",
        ] {
            let coord = parse_github_repo(input).unwrap_or_else(|| panic!("{input}"));
            assert_eq!(
                (coord.owner.as_str(), coord.repo.as_str()),
                ("RustDesk", "rustdesk")
            );
            assert_eq!(coord.to_app_id(), "RustDesk/rustdesk");
        }
        for input in [
            "",
            "rustdesk",
            "rust desk/rustdesk",
            "https://github.com/rustdesk",
            "https://codeberg.org/acme/tool",
            "codeberg:acme/tool",
            "https://gist.github.com/acme/0123",
            "https://github.com.evil.test/acme/tool",
        ] {
            assert!(parse_github_repo(input).is_none(), "{input}");
        }
    }

    #[tokio::test]
    async fn split_editor_uses_the_unsaved_target_and_preserves_source_metadata() {
        let (_dir, state) = mock_state();
        let mut item = crate::services::tests::sample_item("yetone/cumora");
        item.platforms.clear();
        item.identifiers.clear();
        let first = super::super::catalog_custom::write_custom_draft(
            &state,
            item,
            super::super::DraftWrite::Create,
        )
        .unwrap();
        let mut draft = first.item.clone();
        draft.release_repo = Some("yetone/cumora-releases".into());
        let server=crate::test_support::serve(|request|{
            assert!(request.starts_with("GET /repos/yetone/cumora-releases/releases/latest "));
            crate::test_support::Reply::ok(r#"{"id":494102258,"tag_name":"v0.21.1","assets":[{"name":"Cumora-Setup-0.21.1.exe","size":20000000,"browser_download_url":"https://example.org/Cumora-Setup-0.21.1.exe"}]}"#)
        }).await;
        let save = || {
            save_editor_draft(
                &state,
                draft.clone(),
                super::super::DraftWrite::Edit(first.version_token.clone()),
                Some(&server.base),
            )
        };
        let saved = save().await.unwrap();
        assert_eq!(saved.item.default_version, "v0.21.1");
        assert_eq!(saved.item.platforms, ["windows"]);
        assert_eq!(saved.item.license, first.item.license);
        assert!(save().await.is_err());
        assert!(state
            .db()
            .unwrap()
            .draft_platforms_inferred(&first.id)
            .unwrap());
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_custom_app(&first.id)
                .unwrap()
                .unwrap()
                .item
                .release_repo,
            draft.release_repo
        );
    }

    #[tokio::test]
    async fn split_draft_preserves_saved_manual_platforms_across_switch_and_clear() {
        let (_dir, state) = mock_state();
        let mut item = crate::services::tests::sample_item("org/editor");
        item.platforms = vec!["linux".into()];
        item.identifiers = [("linux".into(), vec!["my-editor".into()])].into();
        let mut entry = save_editor_draft(&state, item, super::super::DraftWrite::Create, None)
            .await
            .unwrap();
        let srv = crate::test_support::serve(|request| {
            let tag = if request.contains("/org/builds/") {
                "v2"
            } else {
                "v1"
            };
            crate::test_support::Reply::ok(
                serde_json::json!({"id":1,"tag_name":tag,"assets":[]}).to_string(),
            )
        })
        .await;
        for (target, version) in [(Some("org/builds"), "v2"), (None, "v1")] {
            let mut draft = state
                .db()
                .unwrap()
                .get_custom_app(&entry.id)
                .unwrap()
                .unwrap()
                .item;
            draft.release_repo = target.map(str::to_owned);
            entry = save_editor_draft(
                &state,
                draft,
                super::super::DraftWrite::Edit(entry.version_token),
                Some(&srv.base),
            )
            .await
            .unwrap();
            assert_eq!(entry.item.platforms, ["linux"]);
            assert_eq!(entry.item.identifiers["linux"], ["my-editor"]);
            assert_eq!(entry.item.default_version, version);
            assert_eq!(entry.item.release_repo.as_deref(), target);
        }
    }

    #[tokio::test]
    async fn split_blank_draft_infers_linux_switches_and_rejects_incomplete_release() {
        let (_dir, state) = mock_state();
        let server=crate::test_support::serve(|req| {
            let name=if req.contains("/linux/") {"editor-linux-x64.AppImage"} else {"editor-setup.exe"};
            let reply=crate::test_support::Reply::ok(serde_json::json!({"id":1,"tag_name":"v2","assets":[{
                "id":3,"name":name,"size":20000000,"browser_download_url":format!("https://example.org/{name}")
            }]}).to_string());
            if req.contains("/partial/"){reply.header("link",r#"<https://example.org>; rel="next""#)}else{reply}
        }).await;
        let mut item = crate::services::tests::sample_item("org/editor");
        item.platforms.clear();
        item.identifiers.clear();
        let mut intent = super::super::DraftWrite::Create;
        for (repo, platform) in [
            (Some("org/linux"), "linux"),
            (Some("org/windows"), "windows"),
            (Some("org/linux"), "linux"),
            (None, "windows"),
        ] {
            item.release_repo = repo.map(str::to_owned);
            let saved = save_editor_draft(&state, item, intent, Some(&server.base))
                .await
                .unwrap();
            assert_eq!(saved.item.platforms, [platform]);
            item = saved.item;
            intent = super::super::DraftWrite::Edit(saved.version_token);
        }
        item.release_repo = Some("org/partial".into());
        let error = save_editor_draft(&state, item, intent, Some(&server.base))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("重试") && !error.contains("暂无"), "{error}");
    }

    fn mock_state() -> (tempfile::TempDir, AppState) {
        let temp = tempfile::tempdir().unwrap();
        let state = AppState::test_with_dir(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        (temp, state)
    }

    #[tokio::test]
    async fn repo_draft_stops_before_the_network_for_invalid_and_known_repositories() {
        let (_temp, state) = mock_state();
        let outcome = draft_from_repo(&state, "rustdesk").await.unwrap();
        assert!(matches!(outcome, RepoDraft::InvalidRepo));

        let saved = from_summary(make_summary("Acme/Tool", &["windows"]), None);
        super::super::catalog_custom::write_custom_draft(
            &state,
            saved,
            super::super::DraftWrite::MoveIn,
        )
        .unwrap();
        let outcome = draft_from_repo(&state, "https://github.com/ACME/tool")
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(outcome).unwrap(),
            serde_json::json!({"status": "draft_exists", "id": "acme/tool"})
        );
    }

    #[test]
    fn additional_sources_do_not_block_official_contributions() {
        let (_temp, state) = mock_state();
        let mut item = from_summary(make_summary("Acme/Tool", &["WINDOWS"]), None);
        item.default_version.clear();
        item.category_name.clear();
        item.platforms = vec!["WINDOWS".into()];
        {
            let db = state.db().unwrap();
            db.in_write_scope(|| db.upsert_catalog_item_in_tx(&item, "https://extra.test/catalog"))
                .unwrap();
        }
        let entry = super::super::catalog_custom::write_custom_draft(
            &state,
            item,
            super::super::DraftWrite::Create,
        )
        .unwrap();
        assert_eq!(entry.id, "acme/tool");
        assert_eq!(entry.item.default_version, "v0.1.0");
        assert_eq!(entry.item.category_name, entry.item.category);
        assert_eq!(entry.item.platforms, ["windows"]);
    }

    #[test]
    fn repo_draft_rechecks_the_remote_manifest_when_saving() {
        let (_temp, state) = mock_state();
        let item = from_summary(make_summary("Acme/Tool", &["windows"]), None);
        assert!(!state.catalog.is_cataloged(&item.id));
        let db = state.db().unwrap();
        db.in_write_scope(|| db.replace_catalog_apps_in_tx(std::slice::from_ref(&item)))
            .unwrap();
        drop(db);
        let result = super::super::catalog_custom::write_custom_draft(
            &state,
            item,
            super::super::DraftWrite::MoveIn,
        );
        assert!(matches!(
            repo_draft_outcome(result).unwrap(),
            RepoDraft::Cataloged { id } if id == "acme/tool"
        ));
        assert!(state
            .db()
            .unwrap()
            .get_custom_app("acme/tool")
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn repo_lookup_fills_the_draft_and_reports_a_missing_repository() {
        use crate::test_support::{serve_concurrent, Reply};
        use serde_json::json;
        let srv = serve_concurrent(|raw| async move {
            let path = raw.split(' ').nth(1).unwrap_or_default().to_lowercase();
            match path.as_str() {
                "/repos/acme/special" => Reply::ok(
                    json!({"name":"Special","private":false,"license":{
                        "key":"other","spdx_id":"LicenseRef-No-Claude","name":"Other"
                    }})
                    .to_string(),
                ),
                "/repos/acme/old" => Reply::ok(
                    json!({"full_name":"Acme/Tool","name":"Tool","private":false}).to_string(),
                ),
                "/repos/acme/tool" => Reply::ok(
                    json!({"name": "Tool", "description": "Video player", "private": false,
                        "visibility": "public", "stargazers_count": 7, "forks_count": 1,
                        "homepage": "https://tool.test", "license": {"spdx_id": "MIT"},
                        "default_branch": "main", "topics": []})
                    .to_string(),
                ),
                "/repos/acme/tool/releases/latest" => Reply::ok(
                    json!({"tag_name": "v2.1.0", "assets": [{"name": "Tool-setup.exe",
                        "size": 9_000_000,
                        "browser_download_url": "https://acme.test/Tool-setup.exe"}]})
                    .to_string(),
                ),
                _ => Reply::status("404 Not Found"),
            }
        })
        .await;
        let (_temp, state) = mock_state();
        let fetch = |input: &'static str| {
            let (state, base) = (&state, srv.base.clone());
            async move {
                let coord = parse_github_repo(input).unwrap();
                state.scope(fetch_repo(state, &coord, Some(&base))).await
            }
        };
        let item = build_draft(fetch("Acme/tool").await.unwrap().0, None);
        assert_eq!(item.id, "acme/tool");
        assert_eq!((item.owner.as_str(), item.repo.as_str()), ("Acme", "Tool"));
        assert_eq!(item.name, "Tool");
        assert_eq!(item.description, "Video player");
        assert_eq!(item.license, "MIT");
        assert_eq!(item.homepage.as_deref(), Some("https://tool.test"));
        assert_eq!(item.default_version, "v2.1.0");
        assert_eq!(item.platforms, ["windows"]);
        assert_eq!(item.category, "media");
        let (special, raw) = fetch("Acme/special").await.unwrap();
        assert_eq!(special.license, "NO-CLAUDE");
        assert_eq!(
            raw.unwrap().spdx_id.as_deref(),
            Some("LicenseRef-No-Claude")
        );
        let (renamed, _) = fetch("Acme/old").await.unwrap();
        assert_eq!(renamed.id, "acme/tool");
        assert!(matches!(
            fetch("Acme/Missing").await,
            Err(AppError::Http(_))
        ));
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

use crate::CatalogHost;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::cache::{
    cache_icon_url_shared_hit, decode_image_data_uri, ensure_icons_dir_async,
    hash_icon_candidate_filenames, is_icon_file_fresh, load_or_new_cycle,
    new_configured_api_client, new_configured_icon_client, read_any_cached_icon_file,
    read_level_cache_path, read_valid_image_file, write_icon_file, CachedIconFlight, IconRef,
    SplitCacheProbe,
};
use super::cycle::{
    adopt_probe_cache_file, first_available_level, is_cycle_restore_fresh, is_fallback_for_level,
    merge_detail_icon, next_cycle_level, resolve_icon_coord, seal_cycle_selection,
    seal_empty_selection, source_for_level,
};
use super::fetch::{level_for_detail_icon, probe_anon_simple, probe_l2_simple, probe_l3_trees};
use super::image_sniff::infer_ext_from_url;

/// 图标缓存命中结果（本地磁盘绝对路径 + 可选级别 + 来源链接）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IconHit {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<i32>,
    pub source_url: String,
}

/// 图标轮换返回结构（路径优先：`path` 为本地缓存文件绝对路径，L5 首字母徽章时为 `None`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IconCycleResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub remote_url: String,
    pub level: i32,
    pub source: String,
    pub is_fallback: bool,
    pub total_levels: usize,
    pub is_cataloged: bool,
}

fn cycle_result(
    level: i32,
    path: Option<PathBuf>,
    remote_url: String,
    is_cataloged: bool,
) -> IconCycleResult {
    IconCycleResult {
        path,
        remote_url,
        level,
        source: source_for_level(level).to_string(),
        is_fallback: is_fallback_for_level(level),
        total_levels: 5,
        is_cataloged,
    }
}

fn empty_cycle_result(is_cataloged: bool) -> IconCycleResult {
    cycle_result(5, None, String::new(), is_cataloged)
}

async fn probe_readme(
    api_client: &reqwest::Client,
    state: &dyn CatalogHost,
    token: Option<&str>,
    owner: &str,
    repo: &str,
    app_id: &str,
) -> String {
    if let Ok(db) = state.db() {
        if let Ok(Some(detail)) = db.get_app_detail(app_id, None) {
            if !detail.readme_markdown.trim().is_empty() {
                let logo = crate::github::CatalogService::extract_logo_from_readme(
                    &detail.readme_markdown,
                    owner,
                    repo,
                );
                if let Some(url) = logo {
                    if crate::github::markdown::is_http_url(url.trim()) {
                        return url;
                    }
                }
            }
        }
    }

    let readme_url = crate::github::github_readme_endpoint(owner, repo);
    let mut headers = crate::forge::http::preset_headers(
        crate::forge::http::ApiPreset::GithubApi,
        token,
        crate::forge::http::AuthScheme::Bearer,
    );
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/vnd.github.raw"),
    );
    let timeout = crate::config::api_timeout_capped(std::time::Duration::from_secs(8));
    let request = api_client.get(&readme_url).headers(headers);
    use yezi_net::executor::{send, success_body, MAX_TEXT_BYTES};
    if let Ok(resp) = send(request, timeout, MAX_TEXT_BYTES, success_body).await {
        if resp.status().is_success() {
            let raw_readme = resp.text();
            if let Some(url) =
                crate::github::CatalogService::extract_logo_from_readme(&raw_readme, owner, repo)
            {
                if crate::github::markdown::is_http_url(url.trim()) {
                    return url;
                }
            }
        }
    }

    String::new()
}

#[allow(clippy::too_many_arguments)]
async fn ensure_cycle_levels(
    cycle: &mut crate::db::AppIconCycle,
    state: &dyn CatalogHost,
    owner: &str,
    repo: &str,
    app_id: &str,
    is_cataloged: bool,
    catalog_item: Option<&crate::github::CatalogItem>,
    token: Option<&str>,
) {
    let icon_client = new_configured_icon_client();
    let api_client = new_configured_api_client();

    if is_cataloged && cycle.l1_url.trim().is_empty() {
        if let Some(item) = catalog_item {
            let u = item.icon.trim();
            if u.starts_with("http://") || u.starts_with("https://") {
                cycle.l1_url = u.to_string();
            }
        }
    }

    let need_l2 = cycle.l2_url.trim().is_empty();
    let need_l3 =
        token.filter(|t| !t.trim().is_empty()).is_some() && cycle.l3_url.trim().is_empty();
    let need_l4 = cycle.l4_url.trim().is_empty();
    let slow_headers = token.filter(|t| !t.trim().is_empty()).map(|t| {
        crate::forge::http::preset_headers(
            crate::forge::http::ApiPreset::GithubApi,
            Some(t),
            crate::forge::http::AuthScheme::Token,
        )
    });

    let (probed_l2, probed_l3, probed_l4) = tokio::join!(
        async {
            if need_l2 {
                probe_l2_simple(&icon_client, owner, repo)
                    .await
                    .unwrap_or_default()
            } else {
                String::new()
            }
        },
        async {
            if need_l3 {
                probe_l3_trees(&api_client, slow_headers.as_ref(), owner, repo)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            } else {
                String::new()
            }
        },
        async {
            if need_l4 {
                probe_readme(&api_client, state, token, owner, repo, app_id).await
            } else {
                String::new()
            }
        }
    );

    if need_l2 && !probed_l2.is_empty() {
        cycle.l2_url = probed_l2;
    }
    if need_l3 && !probed_l3.is_empty() {
        cycle.l3_url = probed_l3;
    }
    if need_l4 && !probed_l4.is_empty() {
        cycle.l4_url = probed_l4;
    }
}

async fn split_cache_path(
    state: &dyn CatalogHost,
    icons_dir: &Path,
    icon: &IconRef<'_>,
    is_cataloged: bool,
    cycle: Option<&crate::db::AppIconCycle>,
) -> Option<PathBuf> {
    let probe = {
        let db = state.db().ok()?;
        SplitCacheProbe::prepare(&db, icon, is_cataloged, cycle)
    };
    let dir = icons_dir.to_owned();
    let hit = tokio::task::spawn_blocking(move || probe.inspect(&dir))
        .await
        .ok()??;
    let db = state.db().ok()?;
    hit.heal_meta(&db, icon.url, is_cataloged, cycle)
        .then_some(hit.path)
}

async fn level_cache_path(icons_dir: &Path, url: &str, ext: &str) -> Option<(PathBuf, String)> {
    let (dir, url, ext) = (icons_dir.to_owned(), url.to_owned(), ext.to_owned());
    tokio::task::spawn_blocking(move || read_level_cache_path(&dir, &IconRef::new(&url, &ext)))
        .await
        .ok()
        .flatten()
}

async fn stale_cache_path(
    icons_dir: &Path,
    url: &str,
    ext: &str,
    cycle: &crate::db::AppIconCycle,
) -> Option<(PathBuf, String, bool)> {
    let (dir, url, ext, cycle) = (
        icons_dir.to_owned(),
        url.to_owned(),
        ext.to_owned(),
        cycle.clone(),
    );
    tokio::task::spawn_blocking(move || {
        read_any_cached_icon_file(&dir, &IconRef::new(&url, &ext), Some(&cycle))
    })
    .await
    .ok()
    .flatten()
}

async fn first_valid_file(
    dir: &Path,
    candidates: Vec<String>,
    fresh: bool,
) -> Option<(PathBuf, String)> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        candidates.into_iter().find_map(|name| {
            let path = dir.join(&name);
            ((!fresh || is_icon_file_fresh(&path)) && read_valid_image_file(&path).is_some())
                .then_some((path, name))
        })
    })
    .await
    .ok()
    .flatten()
}

/// 获取并缓存远程图标到本地磁盘绝对路径（7 天 TTL + SWR 兜底 + 匿名 SimpleIcons 兜底探测）。
/// 远端拉取与原子写盘统一经 `ICON_CACHE_FLIGHTS` 单飞并在阻塞线程池完成，DB 锁仅覆盖元数据短写。
pub async fn get_or_fetch_icon(
    state: &dyn CatalogHost,
    app_id: Option<String>,
    remote_url: String,
) -> crate::AppResult<IconHit> {
    let icons_dir = ensure_icons_dir_async(&state.icons_dir()).await;
    let client = new_configured_icon_client();
    get_or_fetch_icon_in(state, &icons_dir, &client, app_id, remote_url).await
}

pub(crate) async fn get_or_fetch_icon_in(
    state: &dyn CatalogHost,
    icons_dir: &Path,
    client: &reqwest::Client,
    app_id: Option<String>,
    remote_url: String,
) -> crate::AppResult<IconHit> {
    let url_trimmed = remote_url.trim();
    if url_trimmed.is_empty() {
        return Err("图标链接不能为空".into());
    }
    if url_trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        // 解码并验图 `data:image/...;base64,...` 载荷后原子落盘，统一返回本地路径。
        let bytes = decode_image_data_uri(url_trimmed)?;
        let dir = ensure_icons_dir_async(icons_dir).await;
        let key_url = url_trimmed.to_string();
        let written = bytes.len();
        let publish = state.catalog_ctx().icon_publication().await;
        let fname = super::cache::icon_blocking(move || {
            let _publish = publish;
            write_icon_file(&dir, None, &IconRef::new(&key_url, "png"), false, &bytes)
        })
        .await
        .ok_or("缓存图标任务未完成")?;
        if fname.is_empty() {
            return Err("缓存图标文件写入失败".into());
        }
        super::cache::note_icon_write(
            state.catalog_ctx(),
            state.signals(),
            state.db_handle(),
            icons_dir,
            written,
        );
        return Ok(IconHit {
            path: icons_dir.join(fname),
            level: None,
            source_url: url_trimmed.to_string(),
        });
    }

    let requested_ext = infer_ext_from_url(url_trimmed).unwrap_or("png");
    let raw_app_id = app_id.as_deref().map(str::trim).unwrap_or("");
    let canonical_id = crate::forge::canonical_lookup_id(raw_app_id);
    let is_cataloged = !canonical_id.is_empty() && state.catalog().is_cataloged(&canonical_id);

    let noncatalog_cycle_cached = if is_cataloged || canonical_id.is_empty() {
        None
    } else {
        state
            .db()
            .ok()
            .and_then(|db| db.get_icon_cycle(&canonical_id).ok().flatten())
    };
    if let Some(path) = split_cache_path(
        state,
        icons_dir,
        &IconRef::new(url_trimmed, requested_ext),
        is_cataloged,
        noncatalog_cycle_cached.as_ref(),
    )
    .await
    {
        return Ok(IconHit {
            path,
            level: if is_cataloged {
                Some(1)
            } else {
                noncatalog_cycle_cached.as_ref().map(|c| c.level)
            },
            source_url: url_trimmed.to_string(),
        });
    }

    // 经 ICON_CACHE_FLIGHTS 单飞下载 + 锁外原子写盘（spawn_blocking）。
    let shared_hit = cache_icon_url_shared_hit(
        state.catalog_ctx(),
        state.db_handle(),
        client,
        icons_dir,
        url_trimmed,
        is_cataloged,
    )
    .await;

    let (key_url_owned, hit): (String, CachedIconFlight) = match shared_hit {
        Some(h) => (url_trimmed.to_string(), h),
        None => {
            // SWR 兜底：无锁读取旧盘缓存。
            let dir_for_swr = icons_dir.to_path_buf();
            let url_for_swr = url_trimmed.to_string();
            let ext_for_swr = requested_ext.to_string();
            let cycle_for_swr = noncatalog_cycle_cached.clone();
            if let Ok(Some((stale_path, _, _))) = tokio::task::spawn_blocking(move || {
                read_any_cached_icon_file(
                    &dir_for_swr,
                    &IconRef::new(&url_for_swr, &ext_for_swr),
                    cycle_for_swr.as_ref(),
                )
            })
            .await
            {
                let level = if is_cataloged {
                    Some(1)
                } else {
                    noncatalog_cycle_cached.as_ref().map(|c| c.level)
                };
                return Ok(IconHit {
                    path: stale_path,
                    level,
                    source_url: url_trimmed.to_string(),
                });
            }
            let raw_id = app_id.as_deref().unwrap_or("");
            let mut probed: Option<(String, CachedIconFlight)> = None;
            if let Some(c) = crate::forge::RepositoryUrlParser::parse(raw_id) {
                let iconless = state
                    .db()
                    .is_ok_and(|db| super::is_known_iconless(&db, &c.owner, &c.repo));
                if !iconless && !c.owner.is_empty() && !c.repo.is_empty() {
                    if let Some(probed_url) = probe_anon_simple(client, &c.owner, &c.repo).await {
                        if let Some(h) = cache_icon_url_shared_hit(
                            state.catalog_ctx(),
                            state.db_handle(),
                            client,
                            icons_dir,
                            &probed_url,
                            is_cataloged,
                        )
                        .await
                        {
                            probed = Some((probed_url, h));
                        }
                    }
                }
            }
            match probed {
                Some(pair) => pair,
                None => {
                    return Err(format!("拉取远程图标失败 ({})", url_trimmed).into());
                }
            }
        }
    };

    let mut resolved_level = if is_cataloged {
        Some(1)
    } else {
        Some(level_for_detail_icon(&key_url_owned))
    };

    // 仅未收录且带合法 app_id 时短锁回写 app_icon_cycles（零磁盘 I/O）。
    if !is_cataloged && !canonical_id.is_empty() {
        let key_url = key_url_owned.trim();
        if let Ok(db) = state.db() {
            let mut cycle = load_or_new_cycle(&db, raw_app_id);
            cycle.is_cataloged = false;
            let source_level = cycle
                .level_for_known_url(key_url)
                .unwrap_or_else(|| level_for_detail_icon(key_url));
            merge_detail_icon(&mut cycle, source_level, key_url, false, crate::now_secs());
            adopt_probe_cache_file(&mut cycle, key_url, hit.filename.clone());
            resolved_level = Some(cycle.level);
            let _ = db.upsert_icon_cycle(&cycle);
        }
    }

    Ok(IconHit {
        path: icons_dir.join(&hit.filename),
        level: resolved_level,
        source_url: key_url_owned,
    })
}

async fn load_or_seed_cycle(
    state: &dyn CatalogHost,
    canonical_id: &str,
    owner: &str,
    repo: &str,
    is_cataloged: bool,
    catalog_item: Option<&crate::github::CatalogItem>,
    token: Option<&str>,
) -> crate::db::AppIconCycle {
    let existing = state
        .db()
        .ok()
        .and_then(|db| db.get_icon_cycle(canonical_id).ok().flatten());
    match existing {
        Some(mut c) => {
            ensure_cycle_levels(
                &mut c,
                state,
                owner,
                repo,
                canonical_id,
                is_cataloged,
                catalog_item,
                token,
            )
            .await;
            if !is_cataloged && c.level == 1 {
                c.level = first_available_level(&c).unwrap_or(2);
            }
            c
        }
        None => {
            let mut c = crate::db::AppIconCycle::new(canonical_id, owner, repo);
            c.is_cataloged = is_cataloged;
            ensure_cycle_levels(
                &mut c,
                state,
                owner,
                repo,
                canonical_id,
                is_cataloged,
                catalog_item,
                token,
            )
            .await;
            c.level = if is_cataloged {
                1
            } else {
                first_available_level(&c).unwrap_or(2)
            };
            c
        }
    }
}

fn seal_empty_level_selection(
    state: &dyn CatalogHost,
    canonical_id: &str,
    cycle: &mut crate::db::AppIconCycle,
) {
    seal_empty_selection(cycle);
    cycle.pinned = true;
    if let Ok(db) = state.db() {
        let _ = db.upsert_icon_cycle(cycle);
        let _ = db.sync_detail_icon(canonical_id, "");
        let _ = db.sync_repo_card_icon(canonical_id, "", true);
    }
}

/// 目标级别图标的本地落盘产物（命中缓存或经单飞下载在阻塞线程池落盘）。
struct CycleTargetAsset {
    path: PathBuf,
    filename: String,
}

async fn load_cycle_target_asset(
    state: &dyn CatalogHost,
    icons_dir: &Path,
    target_url: &str,
    is_cataloged: bool,
    client: &reqwest::Client,
) -> Result<CycleTargetAsset, String> {
    let inferred_ext = infer_ext_from_url(target_url).unwrap_or("png");
    let icon = IconRef::new(target_url, inferred_ext);
    if !is_cataloged {
        if let Some((path, filename)) = level_cache_path(icons_dir, target_url, inferred_ext).await
        {
            return Ok(CycleTargetAsset { path, filename });
        }
    } else {
        if let Some(path) = split_cache_path(state, icons_dir, &icon, true, None).await {
            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Ok(CycleTargetAsset { path, filename });
        }
    }
    // 下载与原子写盘在阻塞线程池完成，DB 锁仅覆盖元数据短写。
    let hit = cache_icon_url_shared_hit(
        state.catalog_ctx(),
        state.db_handle(),
        client,
        icons_dir,
        target_url,
        is_cataloged,
    )
    .await
    .filter(|h| !h.filename.is_empty())
    .ok_or_else(|| "图标下载或缓存写入失败".to_string())?;
    Ok(CycleTargetAsset {
        path: icons_dir.join(&hit.filename),
        filename: hit.filename,
    })
}

fn persist_manual_selection(
    state: &dyn CatalogHost,
    canonical_id: &str,
    cycle: &mut crate::db::AppIconCycle,
    next_level: i32,
    target_url: String,
    asset: CycleTargetAsset,
) -> IconCycleResult {
    let local_path = Some(asset.path);
    seal_cycle_selection(cycle, next_level, &target_url, asset.filename);
    cycle.pinned = true;
    if let Ok(db) = state.db() {
        let _ = db.upsert_icon_cycle(cycle);
        let sel = cycle.selected_url.trim();
        if !sel.starts_with("data:") {
            let _ = db.sync_detail_icon(canonical_id, sel);
            let _ = db.sync_repo_card_icon(canonical_id, sel, false);
        }
    }

    cycle_result(next_level, local_path, target_url, false)
}

/// 循环切换应用图标 (L1..=L5；收录应用恒 L1)。
pub async fn cycle_app_icon(
    state: &dyn CatalogHost,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    // 将探测状态放到堆上，避免多层 scope 和 IPC 包装在 Windows 小栈上搬运大型 Future。
    state
        .signals()
        .scope(Box::pin(cycle_app_icon_inner(state, app_id)))
        .await
}

async fn cycle_app_icon_inner(
    state: &dyn CatalogHost,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    let (canonical_id, repo_ref) = resolve_icon_coord(&app_id)?;
    let catalog_item = state.catalog().get_catalog_item(&canonical_id);
    if catalog_item.is_some() {
        return restore_or_fetch_icon_cycle(state, app_id).await;
    }
    let token = state.active_github_token();
    let icons_dir = ensure_icons_dir_async(&state.icons_dir()).await;

    let mut cycle = load_or_seed_cycle(
        state,
        &canonical_id,
        &repo_ref.owner,
        &repo_ref.repo,
        false,
        None,
        token.as_deref(),
    )
    .await;

    let next_level = next_cycle_level(cycle.level, &cycle);
    if next_level == 5 {
        seal_empty_level_selection(state, &canonical_id, &mut cycle);
        return Ok(empty_cycle_result(false));
    }

    let target_url = cycle
        .url_for_level(next_level)
        .unwrap_or("")
        .trim()
        .to_string();
    if target_url.is_empty() {
        return Err("目标级别无有效图标链接".into());
    }

    if let Ok(db) = state.db() {
        let _ = db.upsert_icon_cycle(&cycle);
    }

    let client = new_configured_icon_client();
    let _selection = state.catalog_ctx().icon_publication().await;
    let asset = load_cycle_target_asset(state, &icons_dir, &target_url, false, &client).await?;

    Ok(persist_manual_selection(
        state,
        &canonical_id,
        &mut cycle,
        next_level,
        target_url,
        asset,
    ))
}

fn restore_cycle_hit(
    state: &dyn CatalogHost,
    prior: &crate::db::AppIconCycle,
    level: i32,
    url: &str,
    filename: &str,
) {
    if let Ok(db) = state.db() {
        // Restore may normalize a legacy level; compare the old row before updating.
        let _ = db.with_immediate_transaction(|| {
            if db.get_icon_cycle(&prior.app_id)?.as_ref() == Some(prior) {
                db.set_icon_cycle_selected(&prior.app_id, level, url, filename)?;
            }
            Ok(())
        });
    }
}

/// 记录对应的展示来源和地址。
fn shown_source(cycle: &crate::db::AppIconCycle) -> (i32, String) {
    let level = if !cycle.is_cataloged && cycle.level == 1 {
        first_available_level(cycle).unwrap_or(2)
    } else {
        cycle.level
    };
    let url = cycle
        .url_for_level(level)
        .filter(|u| !u.trim().is_empty())
        .unwrap_or(&cycle.selected_url)
        .to_string();
    (level, url)
}

async fn restore_existing_cycle(
    state: &dyn CatalogHost,
    cycle: crate::db::AppIconCycle,
    is_cataloged: bool,
) -> crate::AppResult<IconCycleResult> {
    let icons_dir = ensure_icons_dir_async(&state.icons_dir()).await;

    if cycle.level == 5 {
        return Ok(empty_cycle_result(is_cataloged));
    }

    let (lvl, remote_url) = shown_source(&cycle);

    let inferred_ext = infer_ext_from_url(&remote_url).unwrap_or("png");

    if !cycle.cache_file.is_empty() {
        let now = crate::now_secs();
        if is_cycle_restore_fresh(&cycle, true, now) {
            if let Some((path, _)) =
                first_valid_file(&icons_dir, vec![cycle.cache_file.clone()], true).await
            {
                return Ok(cycle_result(lvl, Some(path), remote_url, is_cataloged));
            }
        }
    } else if !remote_url.is_empty() {
        if let Some((path, filename)) =
            level_cache_path(&icons_dir, &remote_url, inferred_ext).await
        {
            restore_cycle_hit(state, &cycle, lvl, &remote_url, &filename);
            return Ok(cycle_result(lvl, Some(path), remote_url, is_cataloged));
        }
    }

    if !remote_url.is_empty() {
        let client = new_configured_icon_client();
        if let Some(hit) = cache_icon_url_shared_hit(
            state.catalog_ctx(),
            state.db_handle(),
            &client,
            &icons_dir,
            &remote_url,
            is_cataloged,
        )
        .await
        {
            let filename = hit.filename;
            restore_cycle_hit(state, &cycle, lvl, &remote_url, &filename);
            let path = (!filename.is_empty()).then(|| icons_dir.join(&filename));
            return Ok(cycle_result(lvl, path, remote_url, is_cataloged));
        }

        if let Some((stale_path, fname, _)) =
            stale_cache_path(&icons_dir, &remote_url, inferred_ext, &cycle).await
        {
            if cycle.cache_file.trim().is_empty() {
                restore_cycle_hit(state, &cycle, lvl, &remote_url, &fname);
            }
            return Ok(cycle_result(
                lvl,
                Some(stale_path),
                remote_url,
                is_cataloged,
            ));
        }
    }

    Ok(cycle_result(lvl, None, remote_url, is_cataloged))
}

async fn restore_cataloged_default(
    state: &dyn CatalogHost,
    icons_dir: &Path,
    catalog_item: Option<&crate::github::CatalogItem>,
) -> crate::AppResult<IconCycleResult> {
    let default_url = catalog_item
        .map(|i| i.icon.trim().to_string())
        .unwrap_or_default();

    if !default_url.is_empty() {
        let icons_dir = ensure_icons_dir_async(icons_dir).await;
        let inferred_ext = infer_ext_from_url(&default_url).unwrap_or("png");
        let candidates = hash_icon_candidate_filenames(&IconRef::new(&default_url, inferred_ext));
        let mut hit_path = first_valid_file(&icons_dir, candidates.clone(), true)
            .await
            .map(|(path, _)| path);
        if hit_path.is_none() {
            let client = new_configured_icon_client();
            if let Some(hit) = cache_icon_url_shared_hit(
                state.catalog_ctx(),
                state.db_handle(),
                &client,
                &icons_dir,
                &default_url,
                true,
            )
            .await
            {
                if !hit.filename.is_empty() {
                    hit_path = Some(icons_dir.join(hit.filename));
                }
            } else {
                hit_path = first_valid_file(&icons_dir, candidates, false)
                    .await
                    .map(|(path, _)| path);
            }
        }
        if let Some(path) = hit_path {
            return Ok(cycle_result(1, Some(path), default_url, true));
        }
    }

    let lvl = if default_url.is_empty() { 5 } else { 1 };
    Ok(cycle_result(lvl, None, default_url, true))
}

async fn probe_uncataloged_first_cycle(
    state: &dyn CatalogHost,
    canonical_id: &str,
    owner: &str,
    repo: &str,
) -> crate::AppResult<IconCycleResult> {
    let icons_dir = ensure_icons_dir_async(&state.icons_dir()).await;
    let token = state.active_github_token();
    let mut temp_cycle = crate::db::AppIconCycle::new(canonical_id, owner, repo);
    temp_cycle.is_cataloged = false;
    ensure_cycle_levels(
        &mut temp_cycle,
        state,
        owner,
        repo,
        canonical_id,
        false,
        None,
        token.as_deref(),
    )
    .await;

    let Some(lvl) = first_available_level(&temp_cycle) else {
        return Ok(empty_cycle_result(false));
    };
    let remote_url = temp_cycle
        .url_for_level(lvl)
        .unwrap_or("")
        .trim()
        .to_string();
    let inferred_ext = infer_ext_from_url(&remote_url).unwrap_or("png");
    if let Some((hit_path, hit_fname)) =
        level_cache_path(&icons_dir, &remote_url, inferred_ext).await
    {
        seal_cycle_selection(&mut temp_cycle, lvl, &remote_url, hit_fname);
        if let Ok(db) = state.db() {
            let _ = db.upsert_icon_cycle(&temp_cycle);
        }
        return Ok(cycle_result(lvl, Some(hit_path), remote_url, false));
    }

    if !remote_url.is_empty() {
        let client = new_configured_icon_client();
        if let Some(hit) = cache_icon_url_shared_hit(
            state.catalog_ctx(),
            state.db_handle(),
            &client,
            &icons_dir,
            &remote_url,
            false,
        )
        .await
        {
            let fn_non = hit.filename;
            let path = (!fn_non.is_empty()).then(|| icons_dir.join(&fn_non));
            seal_cycle_selection(&mut temp_cycle, lvl, &remote_url, fn_non);
            if let Ok(db) = state.db() {
                let _ = db.upsert_icon_cycle(&temp_cycle);
            }
            return Ok(cycle_result(lvl, path, remote_url, false));
        }
    }

    temp_cycle.level = lvl;
    if let Ok(db) = state.db() {
        let _ = db.upsert_icon_cycle(&temp_cycle);
    }
    Ok(cycle_result(lvl, None, remote_url, false))
}

/// 本机记录的图标来源，不读图片也不联网。尚未确定来源时为 `None`。
pub fn saved_icon_source(
    state: &dyn CatalogHost,
    app_id: &str,
) -> crate::AppResult<Option<IconCycleResult>> {
    let (id, _) = resolve_icon_coord(app_id)?;
    let is_cataloged = state.catalog().get_catalog_item(&id).is_some();
    let cycle = state.db()?.get_icon_cycle(&id)?;
    Ok(cycle.map(|cycle| {
        let (level, url) = shown_source(&cycle);
        cycle_result(level, None, url, is_cataloged)
    }))
}

/// 恢复或探测应用当前图标轮换态（收录应用恒 L1 官方图）。
pub async fn restore_or_fetch_icon_cycle(
    state: &dyn CatalogHost,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    state
        .signals()
        .scope(Box::pin(restore_or_fetch_icon_cycle_inner(state, app_id)))
        .await
}

async fn restore_or_fetch_icon_cycle_inner(
    state: &dyn CatalogHost,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    let (canonical_id, repo_ref) = resolve_icon_coord(&app_id)?;
    let catalog_item = state.catalog().get_catalog_item(&canonical_id);
    let is_cataloged = catalog_item.is_some();

    let existing = state
        .db()
        .ok()
        .and_then(|db| db.get_icon_cycle(&canonical_id).ok().flatten());

    if is_cataloged {
        let default_url = catalog_item
            .as_ref()
            .map(|i| i.icon.trim().to_string())
            .unwrap_or_default();
        if let Some(mut cycle) = existing {
            if !cycle.is_cataloged
                || cycle.l1_url != default_url
                || (cycle.level != 1 && !default_url.is_empty())
            {
                cycle.is_cataloged = true;
                if cycle.l1_url != default_url {
                    cycle.cache_file = String::new();
                }
                cycle.l1_url = default_url.clone();
                cycle.selected_url = default_url.clone();
                cycle.level = if default_url.is_empty() { 5 } else { 1 };
                cycle.pinned = false;
                if let Ok(db) = state.db() {
                    let _ = db.upsert_icon_cycle(&cycle);
                }
            }
            return restore_existing_cycle(state, cycle, true).await;
        }
        return restore_cataloged_default(state, &state.icons_dir(), catalog_item.as_ref()).await;
    }

    if let Some(cycle) = existing {
        return restore_existing_cycle(state, cycle, false).await;
    }
    probe_uncataloged_first_cycle(state, &canonical_id, &repo_ref.owner, &repo_ref.repo).await
}

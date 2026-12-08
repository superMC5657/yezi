use crate::AppState;
use serde::{Deserialize, Serialize};

use super::cache::{
    bytes_to_data_uri, cache_icon_url_shared_hit, download_icon_bytes, ensure_icons_dir,
    hash_icon_candidate_filenames, is_icon_file_fresh, load_or_new_cycle, load_split_cached_bytes,
    new_configured_api_client, new_configured_icon_client, read_any_cached_icon_file,
    read_level_cache_file, read_valid_image_file_async, write_icon_file, CachedIconFlight, IconRef,
};
use super::cycle::{
    adopt_probe_cache_file, first_available_level, is_cycle_restore_fresh, is_fallback_for_level,
    merge_detail_icon, next_cycle_level, resolve_icon_coord, seal_cycle_selection,
    seal_empty_selection, source_for_level,
};
use super::fetch::{level_for_detail_icon, probe_anon_simple, probe_l2_simple, probe_l3_trees};
use super::image_sniff::infer_ext_from_url;

/// 图标轮换返回结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IconCycleResult {
    pub url: String,
    pub remote_url: String,
    pub level: i32,
    pub source: String,
    pub is_fallback: bool,
    pub total_levels: usize,
    pub is_cataloged: bool,
}

fn cycle_result(
    level: i32,
    url: String,
    remote_url: String,
    is_cataloged: bool,
) -> IconCycleResult {
    IconCycleResult {
        url,
        remote_url,
        level,
        source: source_for_level(level).to_string(),
        is_fallback: is_fallback_for_level(level),
        total_levels: 5,
        is_cataloged,
    }
}

fn empty_cycle_result(is_cataloged: bool) -> IconCycleResult {
    cycle_result(5, String::new(), String::new(), is_cataloged)
}

async fn probe_readme(
    api_client: &reqwest::Client,
    state: &AppState,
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
    let req = api_client.get(&readme_url).headers(headers);

    if let Ok(Ok(resp)) = tokio::time::timeout(
        crate::config::api_timeout_or(std::time::Duration::from_secs(8)),
        req.send(),
    )
    .await
    {
        if resp.status().is_success() {
            if let Ok(raw_readme) = resp.text().await {
                let logo = crate::github::CatalogService::extract_logo_from_readme(
                    &raw_readme,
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

    String::new()
}

#[allow(clippy::too_many_arguments)]
async fn ensure_cycle_levels(
    cycle: &mut crate::db::AppIconCycle,
    state: &AppState,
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

/// 获取并缓存远程图标为 M2 `data:` URI（7 天 TTL + SWR 兜底 + 匿名 SimpleIcons 兜底探测）。
/// 远端拉取与原子写盘统一经 `ICON_CACHE_FLIGHTS` 单飞并在阻塞线程池完成，DB 锁仅覆盖元数据短写。
pub async fn get_or_fetch_icon(
    state: &AppState,
    app_id: Option<String>,
    remote_url: String,
) -> crate::AppResult<String> {
    let icons_dir = ensure_icons_dir();
    let client = new_configured_icon_client();
    get_or_fetch_icon_in(state, &icons_dir, &client, app_id, remote_url).await
}

pub(crate) async fn get_or_fetch_icon_in(
    state: &AppState,
    icons_dir: &std::path::Path,
    client: &reqwest::Client,
    app_id: Option<String>,
    remote_url: String,
) -> crate::AppResult<String> {
    let url_trimmed = remote_url.trim();
    if url_trimmed.is_empty() {
        return Err("图标链接不能为空".into());
    }
    if url_trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        // 仅图片 data URI 直通，其余 `data:` 一律拒绝。
        if url_trimmed
            .get(..11)
            .is_some_and(|p| p.eq_ignore_ascii_case("data:image/"))
        {
            return Ok(url_trimmed.to_string());
        }
        return Err("图标 data URI 不是图片".into());
    }

    let requested_ext = infer_ext_from_url(url_trimmed).unwrap_or("png");
    let raw_app_id = app_id.as_deref().map(str::trim).unwrap_or("");
    let canonical_id = crate::forge::canonical_lookup_id(raw_app_id);
    let is_cataloged = !canonical_id.is_empty() && state.catalog.is_cataloged(&canonical_id);

    let mut noncatalog_cycle_cached: Option<crate::db::AppIconCycle> = None;
    if let Ok(db) = state.db() {
        let noncatalog_cycle = if is_cataloged || canonical_id.is_empty() {
            None
        } else {
            db.get_icon_cycle(&canonical_id).ok().flatten()
        };
        if let Some(bytes) = load_split_cached_bytes(
            icons_dir,
            &db,
            &IconRef::new(url_trimmed, requested_ext),
            is_cataloged,
            noncatalog_cycle.as_ref(),
        ) {
            return Ok(bytes_to_data_uri(&bytes));
        }
        noncatalog_cycle_cached = noncatalog_cycle;
    }

    // 经 ICON_CACHE_FLIGHTS 单飞下载 + 锁外原子写盘（spawn_blocking）。
    let shared_hit =
        cache_icon_url_shared_hit(&state.db, client, icons_dir, url_trimmed, is_cataloged).await;

    let (key_url_owned, hit): (String, CachedIconFlight) = match shared_hit {
        Some(h) => (url_trimmed.to_string(), h),
        None => {
            // SWR 兜底：无锁读取旧盘缓存。
            let dir_for_swr = icons_dir.to_path_buf();
            let url_for_swr = url_trimmed.to_string();
            let ext_for_swr = requested_ext.to_string();
            let cycle_for_swr = noncatalog_cycle_cached.clone();
            if let Ok(Some((stale_bytes, _, _))) = tokio::task::spawn_blocking(move || {
                read_any_cached_icon_file(
                    &dir_for_swr,
                    &IconRef::new(&url_for_swr, &ext_for_swr),
                    cycle_for_swr.as_ref(),
                )
            })
            .await
            {
                return Ok(bytes_to_data_uri(&stale_bytes));
            }
            let raw_id = app_id.as_deref().unwrap_or("");
            let mut probed: Option<(String, CachedIconFlight)> = None;
            if let Some(c) = crate::forge::RepositoryUrlParser::parse(raw_id) {
                if !c.owner.is_empty() && !c.repo.is_empty() {
                    if let Some(probed_url) = probe_anon_simple(client, &c.owner, &c.repo).await {
                        if let Some(h) = cache_icon_url_shared_hit(
                            &state.db,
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
            adopt_probe_cache_file(&mut cycle, key_url, hit.filename);
            let _ = db.upsert_icon_cycle(&cycle);
        }
    }

    Ok(bytes_to_data_uri(&hit.bytes))
}

async fn load_or_seed_cycle(
    state: &AppState,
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
    state: &AppState,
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

async fn load_cycle_target_bytes(
    state: &AppState,
    icons_dir: &std::path::Path,
    target_url: &str,
    is_cataloged: bool,
    client: &reqwest::Client,
) -> Result<Vec<u8>, String> {
    let inferred_ext = infer_ext_from_url(target_url).unwrap_or("png");
    let icon = IconRef::new(target_url, inferred_ext);
    let mut cached_bytes = if !is_cataloged {
        read_level_cache_file(icons_dir, &icon)
    } else {
        None
    };
    if cached_bytes.is_none() && is_cataloged {
        if let Ok(db) = state.db() {
            cached_bytes = load_split_cached_bytes(icons_dir, &db, &icon, true, None);
        }
    }
    match cached_bytes {
        Some(b) => Ok(b),
        None => download_icon_bytes(client, target_url).await,
    }
}

fn persist_manual_selection(
    state: &AppState,
    icons_dir: &std::path::Path,
    canonical_id: &str,
    cycle: &mut crate::db::AppIconCycle,
    next_level: i32,
    target_url: String,
    bytes: &[u8],
) -> IconCycleResult {
    let db_opt = state.db().ok();
    let inferred_ext = infer_ext_from_url(&target_url).unwrap_or("png");
    let icon = IconRef::new(&target_url, inferred_ext);
    let final_filename = write_icon_file(icons_dir, db_opt.as_deref(), &icon, false, bytes);

    seal_cycle_selection(cycle, next_level, &target_url, final_filename);
    cycle.pinned = true;
    if let Some(db) = db_opt.as_ref() {
        let _ = db.upsert_icon_cycle(cycle);
        let sel = cycle.selected_url.trim();
        if !sel.starts_with("data:") {
            let _ = db.sync_detail_icon(canonical_id, sel);
            let _ = db.sync_repo_card_icon(canonical_id, sel, false);
        }
    }

    cycle_result(next_level, bytes_to_data_uri(bytes), target_url, false)
}

/// 循环切换应用图标 (L1..=L5；收录应用恒 L1)。
pub async fn cycle_app_icon(state: &AppState, app_id: String) -> crate::AppResult<IconCycleResult> {
    let (canonical_id, repo_ref) = resolve_icon_coord(&app_id)?;
    let catalog_item = state.catalog.get_catalog_item(&canonical_id);
    if catalog_item.is_some() {
        return restore_or_fetch_icon_cycle(state, app_id).await;
    }
    let token = state.active_github_token();
    let icons_dir = ensure_icons_dir();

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
    let bytes = load_cycle_target_bytes(state, &icons_dir, &target_url, false, &client).await?;

    Ok(persist_manual_selection(
        state,
        &icons_dir,
        &canonical_id,
        &mut cycle,
        next_level,
        target_url,
        &bytes,
    ))
}

async fn restore_existing_cycle(
    state: &AppState,
    canonical_id: &str,
    cycle: crate::db::AppIconCycle,
    is_cataloged: bool,
) -> crate::AppResult<IconCycleResult> {
    let icons_dir = crate::get_app_config_dir().join("icons");

    if cycle.level == 5 {
        return Ok(empty_cycle_result(is_cataloged));
    }

    let lvl = if !cycle.is_cataloged && cycle.level == 1 {
        first_available_level(&cycle).unwrap_or(2)
    } else {
        cycle.level
    };
    let remote_url = cycle
        .url_for_level(lvl)
        .filter(|u| !u.trim().is_empty())
        .unwrap_or(&cycle.selected_url)
        .to_string();

    let inferred_ext = infer_ext_from_url(&remote_url).unwrap_or("png");

    if !cycle.cache_file.is_empty() {
        let now = crate::now_secs();
        let cache_path = icons_dir.join(&cycle.cache_file);
        let file_fresh = is_icon_file_fresh(&cache_path);
        if is_cycle_restore_fresh(&cycle, file_fresh, now) {
            if let Some(bytes) = read_valid_image_file_async(cache_path).await {
                return Ok(cycle_result(
                    lvl,
                    bytes_to_data_uri(&bytes),
                    remote_url,
                    is_cataloged,
                ));
            }
        }
    } else if !remote_url.is_empty() {
        for fname in hash_icon_candidate_filenames(&IconRef::new(&remote_url, inferred_ext)) {
            let p = icons_dir.join(&fname);
            if !is_icon_file_fresh(&p) {
                continue;
            }
            if let Some(bytes) = read_valid_image_file_async(p).await {
                if let Ok(db) = state.db() {
                    let _ = db.set_icon_cycle_selected(canonical_id, lvl, &remote_url, &fname);
                }
                return Ok(cycle_result(
                    lvl,
                    bytes_to_data_uri(&bytes),
                    remote_url,
                    is_cataloged,
                ));
            }
        }
    }

    if !remote_url.is_empty() {
        let client = new_configured_icon_client();
        if let Ok(bytes) = download_icon_bytes(&client, &remote_url).await {
            let icon = IconRef::new(&remote_url, inferred_ext);
            let filename = write_icon_file(
                &icons_dir,
                state.db().ok().as_deref(),
                &icon,
                is_cataloged,
                &bytes,
            );
            if let Ok(db) = state.db() {
                let _ = db.set_icon_cycle_selected(canonical_id, lvl, &remote_url, &filename);
            }
            return Ok(cycle_result(
                lvl,
                bytes_to_data_uri(&bytes),
                remote_url,
                is_cataloged,
            ));
        }

        if let Some((stale_bytes, fname, _)) = read_any_cached_icon_file(
            &icons_dir,
            &IconRef::new(&remote_url, inferred_ext),
            Some(&cycle),
        ) {
            if cycle.cache_file.trim().is_empty() {
                if let Ok(db) = state.db() {
                    let _ = db.set_icon_cycle_selected(canonical_id, lvl, &remote_url, &fname);
                }
            }
            return Ok(cycle_result(
                lvl,
                bytes_to_data_uri(&stale_bytes),
                remote_url,
                is_cataloged,
            ));
        }
    }

    Ok(cycle_result(lvl, String::new(), remote_url, is_cataloged))
}

async fn restore_cataloged_default(
    catalog_item: Option<&crate::github::CatalogItem>,
) -> crate::AppResult<IconCycleResult> {
    let icons_dir = crate::get_app_config_dir().join("icons");
    let default_url = catalog_item
        .map(|i| i.icon.trim().to_string())
        .unwrap_or_default();

    if !default_url.is_empty() {
        let inferred_ext = infer_ext_from_url(&default_url).unwrap_or("png");
        let candidates = hash_icon_candidate_filenames(&IconRef::new(&default_url, inferred_ext));
        let mut hit_bytes: Option<Vec<u8>> = None;
        for fname in &candidates {
            let p = icons_dir.join(fname);
            if !is_icon_file_fresh(&p) {
                continue;
            }
            if let Some(b) = read_valid_image_file_async(p).await {
                hit_bytes = Some(b);
                break;
            }
        }
        if hit_bytes.is_none() {
            let client = new_configured_icon_client();
            if let Ok(b) = download_icon_bytes(&client, &default_url).await {
                let icon = IconRef::new(&default_url, inferred_ext);
                let _ = write_icon_file(&icons_dir, None, &icon, true, &b);
                hit_bytes = Some(b);
            } else {
                for fname in &candidates {
                    let p = icons_dir.join(fname);
                    if let Some(b) = read_valid_image_file_async(p).await {
                        hit_bytes = Some(b);
                        break;
                    }
                }
            }
        }
        if let Some(bytes) = hit_bytes {
            return Ok(cycle_result(
                1,
                bytes_to_data_uri(&bytes),
                default_url,
                true,
            ));
        }
    }

    let lvl = if default_url.is_empty() { 5 } else { 1 };
    Ok(cycle_result(lvl, String::new(), default_url, true))
}

async fn probe_uncataloged_first_cycle(
    state: &AppState,
    canonical_id: &str,
    owner: &str,
    repo: &str,
) -> crate::AppResult<IconCycleResult> {
    let icons_dir = crate::get_app_config_dir().join("icons");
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
    let icon = IconRef::new(&remote_url, inferred_ext);
    if let Some(bytes) = read_level_cache_file(&icons_dir, &icon) {
        let mut hit_fname = String::new();
        if !remote_url.trim().is_empty() {
            for c in hash_icon_candidate_filenames(&icon) {
                let p = icons_dir.join(&c);
                if is_icon_file_fresh(&p) && p.is_file() {
                    hit_fname = c;
                    break;
                }
            }
        }
        seal_cycle_selection(&mut temp_cycle, lvl, &remote_url, hit_fname);
        if let Ok(db) = state.db() {
            let _ = db.upsert_icon_cycle(&temp_cycle);
        }
        return Ok(cycle_result(
            lvl,
            bytes_to_data_uri(&bytes),
            remote_url,
            false,
        ));
    }

    if !remote_url.is_empty() {
        let client = new_configured_icon_client();
        if let Ok(bytes) = download_icon_bytes(&client, &remote_url).await {
            let fn_non =
                write_icon_file(&icons_dir, state.db().ok().as_deref(), &icon, false, &bytes);
            seal_cycle_selection(&mut temp_cycle, lvl, &remote_url, fn_non);
            if let Ok(db) = state.db() {
                let _ = db.upsert_icon_cycle(&temp_cycle);
            }
            return Ok(cycle_result(
                lvl,
                bytes_to_data_uri(&bytes),
                remote_url,
                false,
            ));
        }
    }

    temp_cycle.level = lvl;
    if let Ok(db) = state.db() {
        let _ = db.upsert_icon_cycle(&temp_cycle);
    }
    Ok(cycle_result(lvl, String::new(), remote_url, false))
}

/// 恢复或探测应用当前图标轮换态（收录应用恒 L1 官方图）。
pub async fn restore_or_fetch_icon_cycle(
    state: &AppState,
    app_id: String,
) -> crate::AppResult<IconCycleResult> {
    let (canonical_id, repo_ref) = resolve_icon_coord(&app_id)?;
    let catalog_item = state.catalog.get_catalog_item(&canonical_id);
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
            return restore_existing_cycle(state, &canonical_id, cycle, true).await;
        }
        return restore_cataloged_default(catalog_item.as_ref()).await;
    }

    if let Some(cycle) = existing {
        return restore_existing_cycle(state, &canonical_id, cycle, false).await;
    }
    probe_uncataloged_first_cycle(state, &canonical_id, &repo_ref.owner, &repo_ref.repo).await
}

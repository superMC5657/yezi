//! 广场投稿只读预检：坐标解析、重复性、许可范围、Release 产物与图标可用性。

use super::{
    canonical_id, sanitize_icon, LaunchpadPreflightResult, PreflightCheckItem, PreflightCheckKey,
    PreflightCheckStatus,
};
use crate::{
    license_probe::{Assessment, Confidence, Failure},
    CatalogHost,
};

/// 解析投稿输入坐标（支持 `owner/repo`、`@owner/repo`、短前缀或完整 Forge URL）。
pub fn parse_preflight_coord(repo_url: &str) -> Option<(crate::forge::UniversalRepoCoord, String)> {
    let trimmed = repo_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized =
        if trimmed.starts_with('@') && !trimmed.contains("://") && !trimmed.contains(':') {
            trimmed.trim_start_matches('@').trim()
        } else {
            trimmed
        };
    let coord = crate::forge::RepositoryUrlParser::parse(normalized)?;
    let canon = canonical_id(&coord.to_app_id())?;
    Some((coord, canon))
}

/// 无法解析仓库坐标时的固定预检失败响应。
pub fn invalid_coord_preflight_result(raw_input: &str) -> LaunchpadPreflightResult {
    let trimmed = raw_input.trim();
    let detail = if trimmed.is_empty() {
        "请输入公开仓库地址或 owner/repo".to_string()
    } else {
        format!("无法识别仓库地址：{trimmed}（支持 GitHub / Codeberg / Gitea / GitLab 公开仓库）")
    };
    LaunchpadPreflightResult {
        expires_at: 0,
        ok: false,
        canonical_id: String::new(),
        forge: String::new(),
        forge_host: String::new(),
        owner: String::new(),
        repo: String::new(),
        repo_name: String::new(),
        description: String::new(),
        homepage: None,
        license: String::new(),
        latest_version: String::new(),
        platforms: Vec::new(),
        installable_asset_count: 0,
        has_checksum_manifest: false,
        resolved_icon_url: String::new(),
        stars: 0,
        forks: 0,
        maker_avatar_url: String::new(),
        already_in_launchpad: false,
        already_in_catalog: false,
        checks: vec![PreflightCheckItem {
            key: PreflightCheckKey::Coord,
            status: PreflightCheckStatus::Fail,
            detail,
        }],
    }
}

/// 检查 Release 资产中是否包含 SHA-256 校验清单文件。
pub fn has_checksum_manifest_asset(assets: &[crate::models::ReleaseAsset]) -> bool {
    assets.iter().any(|a| {
        crate::release_assets::is_checksum_manifest_asset(&a.name.trim().to_ascii_lowercase())
    })
}

/// 图标预检探测结果（与网络层解耦，供纯函数决议汇总）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreflightIconOutcome {
    CustomValid(String),
    CustomInvalidScheme(String),
    CustomUnreachableFallback(Option<String>),
    AutoProbed(Option<String>),
}

/// `evaluate_launchpad_preflight` 的纯输入上下文，封装各步探测到的元数据。
pub struct LaunchpadPreflightInput<'a> {
    pub coord: &'a crate::forge::UniversalRepoCoord,
    pub canonical_id: &'a str,
    pub already_in_launchpad: bool,
    pub already_in_catalog: bool,
    pub repo_res: Result<&'a crate::forge::ForgeRepoInfo, &'a str>,
    pub release_res: Result<&'a crate::forge::ForgeReleaseInfo, &'a str>,
    pub icon_outcome: PreflightIconOutcome,
    pub allowed_licenses: &'a [String],
}

/// 汇总仓库信息、许可范围、Release 产物与图标探测结果，输出投稿预检结构。
pub fn evaluate_launchpad_preflight(
    input: LaunchpadPreflightInput<'_>,
) -> LaunchpadPreflightResult {
    // 纯输入调用方直接提供已核对的许可。联网路径还需区分正文缺失与声明冲突。
    let license = input.repo_res.ok().and_then(|repo| repo.license.clone());
    evaluate_with_license(
        input,
        license
            .map(|license| Assessment {
                license,
                confidence: Confidence::Verified,
            })
            .ok_or(Failure::Missing),
    )
}

pub(super) fn evaluate_with_license(
    input: LaunchpadPreflightInput<'_>,
    evidence: crate::license_probe::Evidence,
) -> LaunchpadPreflightResult {
    let LaunchpadPreflightInput {
        coord,
        canonical_id,
        already_in_launchpad,
        already_in_catalog,
        repo_res,
        release_res,
        icon_outcome,
        allowed_licenses,
    } = input;
    let mut ok = true;
    let mut checks = Vec::with_capacity(5);

    match repo_res {
        Ok(_) => checks.push(PreflightCheckItem {
            key: PreflightCheckKey::Coord,
            status: PreflightCheckStatus::Pass,
            detail: format!("仓库可达：{canonical_id}（{}）", coord.host),
        }),
        Err(err) => {
            ok = false;
            checks.push(PreflightCheckItem {
                key: PreflightCheckKey::Coord,
                status: PreflightCheckStatus::Fail,
                detail: format!("无法访问公开仓库 {canonical_id}：{err}"),
            });
        }
    }

    let dup_item = match (already_in_launchpad, already_in_catalog) {
        (true, true) => PreflightCheckItem {
            key: PreflightCheckKey::Duplicate,
            status: PreflightCheckStatus::Warn,
            detail: "已在精选库与广场中，再次提交会更新广场资料".to_string(),
        },
        (true, false) => PreflightCheckItem {
            key: PreflightCheckKey::Duplicate,
            status: PreflightCheckStatus::Warn,
            detail: "已在广场上架，再次提交会更新现有资料".to_string(),
        },
        (false, true) => PreflightCheckItem {
            key: PreflightCheckKey::Duplicate,
            status: PreflightCheckStatus::Warn,
            detail: "已在精选库，仍可补充广场曝光或直接完善目录".to_string(),
        },
        (false, false) => PreflightCheckItem {
            key: PreflightCheckKey::Duplicate,
            status: PreflightCheckStatus::Pass,
            detail: "未在广场或精选目录发现重复条目".to_string(),
        },
    };
    checks.push(dup_item);

    let raw = evidence
        .as_ref()
        .map(|a| a.license.as_str())
        .unwrap_or_default()
        .trim();
    let review = yezi_model::license::no_claude_id(raw);
    let license = review
        .or_else(|| yezi_model::license::osi_name(raw))
        .unwrap_or(raw);
    let (status, detail) = if repo_res.is_err() {
        (
            PreflightCheckStatus::Fail,
            "仓库不可达，无法核验开源协议".to_owned(),
        )
    } else if let Err(reason) = evidence.as_ref() {
        (
            PreflightCheckStatus::Fail,
            match reason {
                Failure::Read(error) => error.to_string(),
                Failure::Closed => {
                    "仓库明确声明闭源、专有、拒绝授权或限制用途，无法投稿".to_owned()
                }
                Failure::Missing => "未检测到明确的仓库许可，请核对 LICENSE 文件".to_owned(),
                Failure::Invalid => "许可文件不是可核对的纯文本".to_owned(),
                Failure::Conflict => {
                    "仓库许可声明冲突、缺少基础授权或含不支持的许可，请核对 LICENSE".to_owned()
                }
            },
        )
    } else if yezi_model::is_placeholder_license(license) {
        (
            PreflightCheckStatus::Fail,
            "未检测到明确的仓库许可，请核对 LICENSE 文件".to_owned(),
        )
    } else if !yezi_model::license::is_allowed_license(license, allowed_licenses) {
        (
            PreflightCheckStatus::Fail,
            format!("协议 {license} 不在 YeZi 支持的投稿许可名单内"),
        )
    } else if review.is_some() {
        (
            PreflightCheckStatus::Warn,
            format!("{license} 属于 No-Claude 特殊许可，投稿后需维护者人工复核 LICENSE 原文"),
        )
    } else if matches!(
        &evidence,
        Ok(Assessment {
            confidence: Confidence::MissingText,
            ..
        })
    ) {
        (
            PreflightCheckStatus::Warn,
            format!("仅取得仓库许可标识 {license}，未获取 LICENSE 正文，投稿后需人工复核"),
        )
    } else if matches!(
        &evidence,
        Ok(Assessment {
            confidence: Confidence::Uncertain,
            ..
        })
    ) {
        (
            PreflightCheckStatus::Warn,
            format!("{license} 存在多项许可、未核实的正文或附加限制，投稿后需人工复核全部许可文件"),
        )
    } else {
        (
            PreflightCheckStatus::Pass,
            format!("投稿许可校验通过：{license}"),
        )
    };
    ok &= status != PreflightCheckStatus::Fail;
    checks.push(PreflightCheckItem {
        key: PreflightCheckKey::License,
        status,
        detail,
    });

    let (latest_version, platforms, installable_asset_count, has_checksum_manifest) =
        match release_res {
            Ok(rel) => {
                let tag = rel.tag_name.trim().to_string();
                let size_gate = crate::release_assets::size_gate_for_forge(coord.forge);
                let (plats, count) =
                    crate::release_assets::platforms_and_valid_count(&rel.assets, size_gate);
                let has_chk = has_checksum_manifest_asset(&rel.assets);
                if tag.is_empty() || count == 0 || plats.is_empty() {
                    ok = false;
                    checks.push(PreflightCheckItem {
                        key: PreflightCheckKey::Release,
                        status: PreflightCheckStatus::Fail,
                        detail: "最新 Release 缺少 >1 MiB 的可安装二进制资产（纯源码包或占位包不予上架）".to_string(),
                    });
                } else if !has_chk {
                    checks.push(PreflightCheckItem {
                        key: PreflightCheckKey::Release,
                        status: PreflightCheckStatus::Warn,
                        detail: format!(
                            "{tag} 含 {count} 个可安装资产（{}），未检测到 SHA-256 校验清单",
                            plats.join(", ")
                        ),
                    });
                } else {
                    checks.push(PreflightCheckItem {
                        key: PreflightCheckKey::Release,
                        status: PreflightCheckStatus::Pass,
                        detail: format!(
                            "{tag} 含 {count} 个可安装资产（{}）与校验清单",
                            plats.join(", ")
                        ),
                    });
                }
                (tag, plats, count, has_chk)
            }
            Err(err) => {
                ok = false;
                checks.push(PreflightCheckItem {
                    key: PreflightCheckKey::Release,
                    status: PreflightCheckStatus::Fail,
                    detail: format!("未获取到最新 Release：{err}"),
                });
                (String::new(), Vec::new(), 0, false)
            }
        };

    let resolved_icon_url = match icon_outcome {
        PreflightIconOutcome::CustomValid(url) => {
            let clean = sanitize_icon(&url);
            checks.push(PreflightCheckItem {
                key: PreflightCheckKey::Icon,
                status: PreflightCheckStatus::Pass,
                detail: "自定义 https:// 图标首包验图通过".to_string(),
            });
            clean
        }
        PreflightIconOutcome::CustomInvalidScheme(reason) => {
            ok = false;
            checks.push(PreflightCheckItem {
                key: PreflightCheckKey::Icon,
                status: PreflightCheckStatus::Fail,
                detail: reason,
            });
            String::new()
        }
        PreflightIconOutcome::CustomUnreachableFallback(fallback) => {
            let clean = fallback.as_deref().map(sanitize_icon).unwrap_or_default();
            let detail = if clean.is_empty() {
                "自定义图标直链不可用且未探测到仓库图标，将使用默认首字母图标".to_string()
            } else {
                "自定义图标直链不可用或非有效图片，已回落自动探测图标".to_string()
            };
            checks.push(PreflightCheckItem {
                key: PreflightCheckKey::Icon,
                status: PreflightCheckStatus::Warn,
                detail,
            });
            clean
        }
        PreflightIconOutcome::AutoProbed(probed) => {
            let clean = probed.as_deref().map(sanitize_icon).unwrap_or_default();
            if clean.is_empty() {
                checks.push(PreflightCheckItem {
                    key: PreflightCheckKey::Icon,
                    status: PreflightCheckStatus::Warn,
                    detail: "将使用默认首字母图标，建议补充图标直链或仓库 logo".to_string(),
                });
            } else {
                checks.push(PreflightCheckItem {
                    key: PreflightCheckKey::Icon,
                    status: PreflightCheckStatus::Pass,
                    detail: "已自动探测到仓库图标".to_string(),
                });
            }
            clean
        }
    };

    let repo_info = repo_res.ok();
    let repo_name = repo_info
        .map(|r| r.name.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| coord.repo.clone());
    let description = repo_info
        .and_then(|r| r.description.as_deref())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let homepage = repo_info
        .and_then(|r| r.homepage.as_deref())
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .map(str::to_string);
    let maker_avatar_url = repo_info
        .and_then(|r| r.owner_avatar_url.as_deref())
        .map(sanitize_icon)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if coord.forge == crate::forge::ForgeType::GitHub {
                format!(
                    "https://github.com/{}.png",
                    urlencoding::encode(&coord.owner)
                )
            } else {
                String::new()
            }
        });

    LaunchpadPreflightResult {
        expires_at: crate::now_secs() + crate::db::launchpad::LAUNCHPAD_SNAPSHOT_RETENTION_SECS,
        ok,
        canonical_id: canonical_id.to_string(),
        forge: coord.forge.as_str().to_string(),
        forge_host: coord.host.clone(),
        owner: coord.owner.clone(),
        repo: coord.repo.clone(),
        repo_name,
        description,
        homepage,
        license: license.to_owned(),
        latest_version,
        platforms,
        installable_asset_count,
        has_checksum_manifest,
        resolved_icon_url,
        stars: repo_info.map(|r| r.stars).unwrap_or(0),
        forks: repo_info.map(|r| r.forks).unwrap_or(0),
        maker_avatar_url,
        already_in_launchpad,
        already_in_catalog,
        checks,
    }
}

/// D8 首包验图通过则采用自定义 https 图标；否则（或未提供）自动探测仓库图标。
pub(crate) async fn resolve_preflight_icon(
    icon_client: &reqwest::Client,
    api_client: &reqwest::Client,
    coord: &crate::forge::UniversalRepoCoord,
    github_token: Option<&str>,
    custom_icon_url: Option<&str>,
) -> PreflightIconOutcome {
    let auto_probe = || async {
        if coord.forge == crate::forge::ForgeType::GitHub {
            let slow_headers = github_token.filter(|t| !t.trim().is_empty()).map(|t| {
                crate::forge::http::preset_headers(
                    crate::forge::http::ApiPreset::GithubApi,
                    Some(t),
                    crate::forge::http::AuthScheme::Bearer,
                )
            });
            crate::icons::probe_single_live(
                icon_client,
                api_client,
                slow_headers.as_ref(),
                &coord.owner,
                &coord.repo,
            )
            .await
            .ok()
            .flatten()
            .map(|(url, _)| url)
        } else {
            crate::icons::probe_l2_simple(icon_client, &coord.owner, &coord.repo).await
        }
    };

    let custom_raw = custom_icon_url.map(str::trim).unwrap_or("");
    if custom_raw.is_empty() {
        return PreflightIconOutcome::AutoProbed(auto_probe().await);
    }
    let clean_https = sanitize_icon(custom_raw);
    if clean_https.is_empty() || custom_raw.chars().any(char::is_whitespace) {
        return PreflightIconOutcome::CustomInvalidScheme(
            "自定义图标直链仅支持无空白的 https:// 链接（拒绝 http:// 与 data:）".to_string(),
        );
    }
    if crate::icons::verify_custom_icon_d8(icon_client, &clean_https).await {
        PreflightIconOutcome::CustomValid(clean_https)
    } else {
        PreflightIconOutcome::CustomUnreachableFallback(auto_probe().await)
    }
}

/// 应用内投稿预检（只读）：并发探测仓库、最新 Release 与图标后汇总为预检结果。
pub async fn preflight_submission(
    state: &dyn CatalogHost,
    repo_url: &str,
    custom_icon_url: Option<&str>,
) -> Result<LaunchpadPreflightResult, String> {
    let Some((coord, canonical_id)) = parse_preflight_coord(repo_url) else {
        return Ok(invalid_coord_preflight_result(repo_url));
    };

    let cfg = crate::config::get_project_config();
    let source_url = cfg.launchpad.default_source_url.trim().to_string();
    let (github_token, host_token) = {
        let db = state.db()?;
        let host_tok = crate::oauth::resolve_host_token(
            &db,
            coord.forge,
            &coord.host,
            state.github_token_slot(),
        );
        let gh_tok = crate::oauth::resolve_github_token(&db, state.github_token_slot());
        (gh_tok, host_tok)
    };

    let icon_client = crate::forge::http::new_icon_client()?;
    let api_client = crate::forge::http::new_api_client()?;

    let token_ref = host_token.as_deref();
    let ((repo_res, evidence), release_res, icon_outcome) = tokio::join!(
        async {
            let result = crate::forge::ForgeRegistry::fetch_repo(&coord, token_ref).await;
            let evidence = match &result {
                Ok(repo) => crate::license_probe::launchpad(&coord, token_ref, repo).await,
                Err(_) => Err(Failure::Missing),
            };
            (result, evidence)
        },
        crate::forge::ForgeRegistry::fetch_latest_release(&coord, token_ref),
        resolve_preflight_icon(
            &icon_client,
            &api_client,
            &coord,
            github_token.as_deref(),
            custom_icon_url,
        ),
    );

    if let Ok(ref repo_info) = repo_res {
        if coord.forge == crate::forge::ForgeType::GitHub {
            crate::icons::remember_repo_default_branch(
                &coord.owner,
                &coord.repo,
                &repo_info.default_branch,
                token_ref,
            );
        }
    }

    // 仓库探测期间可能刷新了清单，汇总时再取当前条目。
    let listed = {
        let db = state.db()?;
        super::feed::snapshot_item(&db, &source_url, &canonical_id)
    };
    Ok(evaluate_with_license(
        LaunchpadPreflightInput {
            coord: &coord,
            canonical_id: &canonical_id,
            already_in_launchpad: listed.is_some(),
            already_in_catalog: state.catalog().is_cataloged(&canonical_id),
            repo_res: repo_res.as_ref().map_err(|e| e.message.as_str()),
            release_res: release_res.as_ref().map_err(|e| e.message.as_str()),
            icon_outcome,
            allowed_licenses: &cfg.license_gate.allowed,
        },
        evidence,
    ))
}

#[cfg(test)]
mod tests {
    use super::parse_preflight_coord;
    use crate::db::Database;
    use crate::launchpad::feed::{load_launchpad_manifest, snapshot_item};
    use crate::test_support::{dead_addr, serve, Reply};
    use std::sync::Mutex;

    const PROJECTS: &str = include_str!("../../../../tests/fixtures/launchpad-projects.json");
    const EXPORTED: &[u8] =
        include_bytes!("../../../../tests/fixtures/launchpad-projects-feed.json");

    #[tokio::test]
    async fn launchpad_project_export_survives_direct_mirror_and_offline_reads() {
        let projects: Vec<serde_json::Value> = serde_json::from_str(PROJECTS).unwrap();
        let count = projects.iter().filter(|row| !row["id"].is_null()).count();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for mirrored in [false, true] {
            let db = Mutex::new(Database::open_in_memory().unwrap());
            let served = std::sync::atomic::AtomicBool::new(false);
            let server = serve(move |_| {
                if served.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    Reply::ok("offline")
                } else {
                    Reply::ok(EXPORTED)
                }
            })
            .await;
            let url = if mirrored {
                format!("http://{}/launchpad.json", dead_addr())
            } else {
                format!("{}/launchpad.json", server.base)
            };
            for offline in [false, true] {
                let prefix = (mirrored && !offline).then_some(server.base.as_str());
                let response = load_launchpad_manifest(&db, &client, &url, prefix, false)
                    .await
                    .unwrap();
                assert_eq!(response.is_stale, offline);
                assert_eq!(response.manifest.items.len(), count);
                for row in &projects {
                    let parsed = parse_preflight_coord(row["url"].as_str().unwrap());
                    let Some(id) = row["id"].as_str() else {
                        assert!(parsed.is_none());
                        continue;
                    };
                    let (coord, canonical) = parsed.unwrap();
                    assert_eq!(id, canonical);
                    let item = snapshot_item(&db.lock().unwrap(), &url, id).unwrap();
                    assert_eq!(item.forge_host, coord.host);
                    assert_eq!(item.owner, coord.owner);
                    assert_eq!(item.repo, coord.repo);
                    let binding = (
                        item.discussion_number,
                        item.discussion_node_id.as_deref(),
                        item.discussion_comments_count,
                        item.discussion_upvotes,
                    );
                    assert_eq!(item.discussion_repo, "superMC5657/yezi-launchpad");
                    assert_eq!(
                        item.discussion_url,
                        format!(
                            "https://github.com/{}/discussions/{}",
                            item.discussion_repo, item.discussion_number
                        )
                    );
                    match id {
                        "team/tool" => assert_eq!(binding, (1, Some("D_old_1"), 21, 32)),
                        "gitlab:team/tool" => assert_eq!(binding, (2, None, 0, 0)),
                        "gitlab:team/sub/tool" => assert_eq!(binding, (3, None, 0, 0)),
                        "gitlab:team/sub/group/tool" => {
                            assert_eq!(binding, (11, Some("D_11"), 0, 0))
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

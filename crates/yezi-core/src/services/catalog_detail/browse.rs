use super::{detail_service, AppState, DetailSources};
use crate::models::{AppCore, AppDetail, ReleaseStatus};
use crate::{AppResult, FetchErrorKind};
use serde::Serialize;

pub(in crate::services) mod apk;
pub(in crate::services) mod files;
pub(in crate::services) mod mapping;
mod readme;
pub use apk::{AndroidDevice, ApkChoices};
pub use files::{DigestBasis, ReleaseFile, ReleaseFiles};
pub(in crate::services) use readme::read_readme;
pub use readme::ReadmePage;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowseMode {
    Cached,
    Normal,
    Refresh,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BrowseStatus {
    Uncached,
    Empty,
    Available,
    Unavailable,
}

/// 当前设备能对本版发布做什么。详情页和列表行使用同一结论。
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BrowseAction {
    /// 有适用于此设备的 APK。能否安装还取决于应用版本和系统授权。
    Apk,
    /// 没有适用的 APK，文件仍可导出。
    Export,
}

/// 与发布无关的项目资料。尚未读到详情时来自收录目录或本机卡片缓存。
#[derive(Debug, Default, Serialize)]
pub struct ProjectFacts {
    pub name: String,
    pub owner: String,
    pub repo: String,
    pub forge: String,
    pub forge_host: String,
    pub homepage: Option<String>,
    pub license: String,
    pub stars: u64,
    pub forks: u64,
    pub category: String,
    pub verified: bool,
    pub cataloged: bool,
    pub source: Option<String>,
    pub alternatives: Vec<String>,
    pub platforms: Vec<String>,
}

impl From<AppCore> for ProjectFacts {
    fn from(core: AppCore) -> Self {
        Self {
            name: core.name,
            owner: core.owner,
            repo: core.repo,
            forge: core.forge.unwrap_or_else(|| "github".into()),
            forge_host: core.forge_host.unwrap_or_else(|| "github.com".into()),
            homepage: core.homepage,
            license: core.license,
            stars: core.stars,
            forks: core.forks,
            category: core.category,
            verified: core.is_verified,
            cataloged: core.is_cataloged == Some(true),
            source: core.source,
            alternatives: core.alternatives,
            platforms: core.platforms,
        }
    }
}

/// 不含 README、资产地址或安装凭据；日期只取自对应的发布记录。
#[derive(Debug, Serialize)]
pub struct BrowseDetail {
    pub app_id: String,
    pub project: Option<ProjectFacts>,
    pub release_repo: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_en: Option<String>,
    pub catalog_version: Option<String>,
    pub catalog_released_at: Option<String>,
    pub version: Option<String>,
    pub released_at: Option<String>,
    pub changelog: String,
    pub status: BrowseStatus,
    /// 只有完整的发布资产清单能确认是否含 APK，不代表适用于当前设备。
    pub has_apk: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apk: Option<ApkChoices>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<ReleaseFiles>,
    /// 没有设备事实、详情过期、信息不完整或仓库私有时没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<BrowseAction>,
    pub is_stale: bool,
    pub cached_at: Option<i64>,
    /// 本次没有读到新详情的原因。此时内容来自本机，`cached_at` 是它的保存时间。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<FetchErrorKind>,
}

/// 一次查询的条数上限，与卡片批量读取一致。
const ACTION_BATCH: usize = 128;

pub(crate) async fn cached_actions(
    state: std::sync::Arc<AppState>,
    ids: Vec<String>,
    device: Option<AndroidDevice>,
) -> AppResult<Vec<Option<BrowseAction>>> {
    if ids.len() > ACTION_BATCH {
        return Err(crate::AppError::invalid_input("一次查询的应用过多"));
    }
    let Some(device) = device else {
        return Ok(vec![None; ids.len()]);
    };
    tokio::task::spawn_blocking(move || {
        ids.iter()
            .map(|id| {
                let Ok(id) = crate::services::require_app_id(id) else {
                    return Ok(None);
                };
                let Some(detail) = detail_service::cached_app_detail(&*state, &id)? else {
                    return Ok(None);
                };
                let repo = state.db()?.release_source(&id)?;
                // 其他托管源没有发布记录，构建资产由详情自带。
                if detail
                    .release
                    .as_ref()
                    .is_some_and(|row| !row.repo.eq_ignore_ascii_case(&repo))
                {
                    return Ok(None);
                }
                let apk = apk::project(&state, &id, &repo, &detail, device.clone())?;
                let files =
                    files::inventory(&state, &id, &repo, &detail)?.map(|inventory| inventory.view);
                Ok(usable_action(&detail, Some(&apk), files.as_ref()))
            })
            .collect()
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))?
}

fn usable_action(
    detail: &AppDetail,
    apk: Option<&ApkChoices>,
    files: Option<&ReleaseFiles>,
) -> Option<BrowseAction> {
    let apk = apk.filter(|apk| !apk.abis.is_empty())?;
    if detail.is_stale == Some(true) || files::release_repo_private(detail) {
        return None;
    }
    if !apk.incomplete && !apk.candidates.is_empty() {
        return Some(BrowseAction::Apk);
    }
    files
        .filter(|list| !list.incomplete && list.files.iter().any(|file| file.key.is_some()))
        .map(|_| BrowseAction::Export)
}

pub(crate) async fn browse_detail(
    state: &AppState,
    app_id: &str,
    mode: BrowseMode,
) -> AppResult<BrowseDetail> {
    browse_from(state, app_id, mode, DetailSources::default(), None).await
}

pub(crate) async fn browse_android_detail(
    state: &AppState,
    app_id: &str,
    mode: BrowseMode,
    device: Option<AndroidDevice>,
) -> AppResult<BrowseDetail> {
    browse_from(
        state,
        app_id,
        mode,
        DetailSources::default(),
        Some(device.unwrap_or_default()),
    )
    .await
}

async fn browse_from(
    state: &AppState,
    app_id: &str,
    mode: BrowseMode,
    sources: DetailSources<'_>,
    device: Option<AndroidDevice>,
) -> AppResult<BrowseDetail> {
    let app_id = crate::services::require_app_id(app_id)?;
    let (detail, failure) = if mode == BrowseMode::Cached {
        (detail_service::cached_app_detail(state, &app_id)?, None)
    } else {
        let fetched = state
            .scope(Box::pin(detail_service::resolve_release_detail(
                state,
                sources,
                &app_id,
                mode == BrowseMode::Refresh,
            )))
            .await?;
        (Some(fetched.detail), fetched.failure)
    };
    let release_repo = state.db()?.release_source(&app_id)?;
    // 换仓时保留项目正文，但清除所有发布字段；该行不能代表新仓的发布缓存。
    let Some(detail) = detail.filter(|row| {
        row.release.is_some()
            || row
                .core
                .forge
                .as_deref()
                .is_some_and(|forge| forge != "github")
    }) else {
        if mode != BrowseMode::Cached {
            return Err(crate::FetchFailure::new(
                failure.unwrap_or(FetchErrorKind::Unavailable),
                "暂时无法获取发布信息",
            )
            .into());
        }
        let item = state.catalog.get_catalog_item(&app_id);
        if let Some(row) = &item {
            if !row
                .effective_release_repo()?
                .eq_ignore_ascii_case(&release_repo)
            {
                return Err(crate::AppError::ReleaseChanged);
            }
        }
        let project = crate::repositories::card_hydrator::cached_summaries(
            state,
            std::slice::from_ref(&app_id),
        )
        .await?
        .pop()
        .flatten()
        .map(|row| row.core.into());
        return Ok(BrowseDetail {
            project,
            files: None,
            action: None,
            catalog_version: item
                .as_ref()
                .filter(|row| crate::github::CatalogItem::is_concrete_version(&row.default_version))
                .map(|row| row.default_version.clone()),
            catalog_released_at: item.as_ref().and_then(|row| row.released_at.clone()),
            description_en: item.as_ref().and_then(|row| row.description_en.clone()),
            description: item.map(|row| row.description).unwrap_or_default(),
            app_id,
            release_repo,
            version: None,
            released_at: None,
            changelog: String::new(),
            status: BrowseStatus::Uncached,
            has_apk: None,
            apk: None,
            is_stale: false,
            cached_at: None,
            failure: None,
        });
    };

    let release = detail.release.as_ref();
    if !release
        .map_or(&app_id, |record| &record.repo)
        .eq_ignore_ascii_case(&release_repo)
    {
        return Err(crate::AppError::ReleaseChanged);
    }
    let stale = detail.is_stale == Some(true);
    let has_version = detail.has_confirmed_release()
        || (release.is_none() && !detail.core.latest_version.trim().is_empty());
    let status = if stale {
        BrowseStatus::Unavailable
    } else if has_version {
        BrowseStatus::Available
    } else if release.is_some_and(|record| record.status == ReleaseStatus::Empty) {
        BrowseStatus::Empty
    } else {
        BrowseStatus::Unavailable
    };
    let has_apk = (status == BrowseStatus::Available).then(|| {
        detail
            .releases
            .iter()
            .any(|asset| asset.kind == yezi_model::AssetKind::Apk.as_str())
    });
    let apk = device
        .filter(|_| status != BrowseStatus::Empty)
        .map(|device| apk::project(state, &app_id, &release_repo, &detail, device))
        .transpose()?;
    let files = (status != BrowseStatus::Empty)
        .then(|| files::inventory(state, &app_id, &release_repo, &detail))
        .transpose()?
        .flatten()
        .map(|inventory| inventory.view);
    let action = usable_action(&detail, apk.as_ref(), files.as_ref());
    // The desktop display can omit small configuration APKs retained in the raw inventory.
    let has_apk = match &apk {
        Some(choices) if choices.incomplete => None,
        Some(_) => release.map(|record| {
            record
                .asset_ids
                .keys()
                .any(|name| name.to_ascii_lowercase().ends_with(".apk"))
        }),
        None => has_apk,
    };
    let mut core = detail.core;
    let version = has_version.then(|| std::mem::take(&mut core.latest_version));
    Ok(BrowseDetail {
        action,
        apk,
        files,
        app_id,
        release_repo,
        description: std::mem::take(&mut core.description),
        description_en: core.description_en.take(),
        project: Some(core.into()),
        catalog_version: None,
        catalog_released_at: None,
        version,
        released_at: detail
            .release
            .filter(|_| has_version)
            .and_then(|record| record.date),
        changelog: if has_version {
            detail.changelog
        } else {
            String::new()
        },
        status,
        has_apk,
        is_stale: stale,
        cached_at: detail.cached_at,
        failure,
    })
}

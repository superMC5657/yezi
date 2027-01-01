use super::{detail_service, AppState, DetailSources};
use crate::models::ReleaseStatus;
use crate::AppResult;
use serde::Serialize;

pub(in crate::services) mod apk;
pub(in crate::services) mod mapping;
pub use apk::{AndroidDevice, ApkChoices};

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

/// 浏览不需要 README、资产地址或安装凭据；日期只取自对应的发布记录。
#[derive(Debug, Serialize)]
pub struct BrowseDetail {
    pub app_id: String,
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
    pub is_stale: bool,
    pub cached_at: Option<i64>,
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
    let detail = if mode == BrowseMode::Cached {
        detail_service::cached_app_detail(state, &app_id)?
    } else {
        Some(
            state
                .scope(Box::pin(detail_service::resolve_release_detail(
                    state,
                    sources,
                    &app_id,
                    mode == BrowseMode::Refresh,
                )))
                .await?,
        )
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
            return Err("暂时无法获取发布信息".into());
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
        return Ok(BrowseDetail {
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
    Ok(BrowseDetail {
        apk,
        app_id,
        release_repo,
        description: detail.core.description,
        description_en: detail.core.description_en,
        catalog_version: None,
        catalog_released_at: None,
        version: has_version.then_some(detail.core.latest_version),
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
    })
}

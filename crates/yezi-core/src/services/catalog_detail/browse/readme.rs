//! 移动端连续阅读的正文。先给出本机正文，再按有效期重验，读不全时说明原因。
use super::{detail_service, AppState, BrowseMode, DetailSources};
use crate::models::ReadmeVariant;
use crate::{AppResult, FetchErrorKind};
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct ReadmePage {
    pub app_id: String,
    pub owner: String,
    pub repo: String,
    pub host: String,
    pub variants: Vec<ReadmeVariant>,
    /// 本次没有读到、仍显示本机正文的语言。各语言的读取时间见 [`ReadmeVariant::read_at`]。
    pub kept: Vec<String>,
    /// 本次没有读到或没有读全的原因。两者皆空表示仓库没有 README。
    pub failure: Option<FetchErrorKind>,
    /// 尚未联网确认，不能据此判断仓库没有 README。
    pub unchecked: bool,
    /// 目前只读取 GitHub 的 README，其他托管源的正文要到源码仓查看。
    pub unsupported: bool,
}

pub(crate) async fn read_readme(
    state: &AppState,
    app_id: &str,
    mode: BrowseMode,
    budget: Duration,
) -> AppResult<ReadmePage> {
    read_from(state, app_id, mode, budget, DetailSources::default()).await
}

pub(super) async fn read_from(
    state: &AppState,
    app_id: &str,
    mode: BrowseMode,
    budget: Duration,
    sources: DetailSources<'_>,
) -> AppResult<ReadmePage> {
    let app_id = crate::services::require_app_id(app_id)?;
    let coord = crate::forge::RepositoryUrlParser::parse(&app_id);
    let github = coord
        .as_ref()
        .is_none_or(|coord| coord.forge == crate::forge::ForgeType::GitHub);
    let (owner, repo) = match state.catalog.get_repo_coordinates(&app_id) {
        Ok(row) => (row.owner, row.repo),
        Err(_) => coord
            .as_ref()
            .map(|coord| (coord.owner.clone(), coord.repo.clone()))
            .ok_or_else(|| crate::AppError::invalid_input("无法识别的应用标识"))?,
    };
    let mut page = ReadmePage {
        host: coord.map_or_else(|| "github.com".into(), |coord| coord.host),
        app_id,
        owner,
        repo,
        variants: Vec::new(),
        kept: Vec::new(),
        failure: None,
        unchecked: github && mode == BrowseMode::Cached,
        unsupported: !github,
    };
    if !github {
        return Ok(page);
    }
    if mode != BrowseMode::Cached {
        let refresh = mode == BrowseMode::Refresh;
        let request = state.scope(Box::pin(detail_service::resolve_readme(
            state,
            sources,
            &page.app_id,
            refresh,
        )));
        match tokio::time::timeout(budget, request).await {
            Ok(fetched) => {
                let fetched = fetched?;
                page.variants = fetched.variants;
                page.failure = fetched.failure;
            }
            Err(_) => page.failure = Some(FetchErrorKind::Timeout),
        }
        if page.failure.is_none() {
            return Ok(page);
        }
    }
    if let Some(stored) = detail_service::cached_readme(state, &page.app_id)? {
        // 新读到的语言优先，缺失的语言用本机正文补齐。
        let fresh = !page.variants.is_empty();
        for variant in stored {
            if page.variants.iter().all(|row| row.lang != variant.lang)
                && !(fresh && variant.lang.is_empty())
            {
                if page.failure.is_some() {
                    page.kept.push(variant.lang.clone());
                }
                page.variants.push(variant);
            }
        }
        page.variants.sort_by(|a, b| b.lang.cmp(&a.lang));
    }
    Ok(page)
}

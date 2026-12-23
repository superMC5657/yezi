//! 趋势榜单行构造：名次与涨星行内标签、目录卡复用与未收录仓库降级摘要。

use std::collections::HashSet;

use gpui::{App, ElementId, Entity};
use yezi_core::models::{AppCore, AppSummary};
use yezi_core::trends::models::TrendBoardId;

use crate::components::{AppCard, AppCardVariant};
use crate::i18n::{t_args, Locale};
use crate::stores::app_store::AppStore;
use crate::stores::selectors::{annotate_is_cataloged, LocalAliasStatus};

use super::trend_session::DisplayTrendItem;

/// 根据榜单返回涨星文案（当且仅当 `stars_gained` 为 `Some(n)` 且 `n > 0` 时返回 `Some`）。
pub fn format_stars_gained(
    locale: Locale,
    board: TrendBoardId,
    stars_gained: Option<u64>,
) -> Option<String> {
    let n = stars_gained.filter(|&v| v > 0)?;
    let key = match board {
        TrendBoardId::Daily => "trends.stars_gained_today",
        TrendBoardId::Monthly => "trends.stars_gained_month",
        TrendBoardId::Weekly | TrendBoardId::New | TrendBoardId::Rising | TrendBoardId::Healthy => {
            "trends.stars_gained_week"
        }
    };
    let count_str = crate::components::format_stars(n);
    Some(t_args(locale, key, &[("count", &count_str)]))
}

/// 未充实榜单条目降级为未收录摘要，供 [`AppCard`] 复用详情 / 作者主页 / 收藏 / 关注 / 收录操作。
pub fn bare_trend_to_summary(entry: &DisplayTrendItem) -> AppSummary {
    AppSummary {
        core: AppCore {
            id: entry.item.id.clone(),
            name: entry.item.name.clone(),
            description_en: None,
            owner: entry.item.owner.clone(),
            repo: entry.item.repo.clone(),
            icon: String::new(),
            icon_bg: String::new(),
            description: entry.item.description.clone().unwrap_or_default(),
            stars: entry.item.stars,
            forks: entry.item.forks.unwrap_or(0),
            license: String::new(),
            latest_version: String::new(),
            category: String::new(),
            category_name: String::new(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: entry.item.url.clone(),
            platforms: Vec::new(),
            is_cataloged: Some(false),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    }
}

/// 名次与涨星合成的行内标签文本（如 `#1 · +128 today`）。
pub fn trend_rank_label(entry: &DisplayTrendItem, board: TrendBoardId, locale: Locale) -> String {
    match format_stars_gained(locale, board, entry.item.stars_gained) {
        Some(gained) => format!("#{} · {gained}", entry.rank),
        None => format!("#{}", entry.rank),
    }
}

/// 解析趋势行展示摘要：目录 / 充实摘要经 `annotate_is_cataloged` 标注收录态（本地库命中盖 `source=local`，
/// 官方已验证行保持蓝标优先），未充实条目降级为未收录摘要。
pub fn resolve_trend_summary(
    entry: &DisplayTrendItem,
    catalog_ids: &HashSet<String>,
    local_lookup: &LocalAliasStatus,
) -> AppSummary {
    entry
        .best_summary()
        .map(|app| annotate_is_cataloged(app, catalog_ids, local_lookup))
        .unwrap_or_else(|| bare_trend_to_summary(entry))
}

/// 构造单条趋势行：摘要经 [`resolve_trend_summary`] 解析；
/// 统一复用 [`AppCard`] 紧凑行（详情、作者主页、收藏、关注与收录按钮），涨星以行内标签呈现。
pub fn build_trend_card(
    entry: &DisplayTrendItem,
    board: TrendBoardId,
    locale: Locale,
    app_store: &Entity<AppStore>,
    cx: &App,
) -> AppCard {
    let store = app_store.read(cx);
    let summary = resolve_trend_summary(
        entry,
        store.catalog.catalog_id_set(),
        store.catalog.local_alias_status(),
    );
    let store_move = app_store.clone();
    let is_uncataloged_enriched = entry.catalog_app.is_none() && entry.enriched_app.is_some();
    let fallback_url = entry.item.url.clone();
    let mut card = AppCard::new(
        ElementId::Name(format!("trend-row-{}-{}", entry.rank, entry.lower_id).into()),
        summary,
    )
    .variant(AppCardVariant::CompactRow)
    .on_move_in(move |app, _, cx| {
        store_move.update(cx, |s, cx| s.move_in_to_draft(app.clone(), cx));
    })
    .bind_app_store(app_store.clone(), cx);
    if let Some(gain) = format_stars_gained(locale, board, entry.item.stars_gained) {
        card = card.trend_gain_text(gain);
    }
    if is_uncataloged_enriched {
        if let Some(url) = fallback_url {
            card = card.on_quick_install(move |_, _, cx| {
                crate::utils::external::open_external_url(&url, cx);
            });
        }
    }
    if entry.best_summary().is_none() {
        // 无富卡时以本榜补全进度为准，失败后仅本行临时显示 Other。
        card.platform_loading(entry.enrichment_loading)
    } else {
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{resolve_verified_badge_variant, VerifiedBadgeVariant};
    use yezi_core::trends::models::TrendRepoItem;

    fn summary(id: &str, is_verified: bool, status: Option<&str>) -> AppSummary {
        let (owner, repo) = id.split_once('/').unwrap();
        let mut s = bare_trend_to_summary(&entry(id, None, None));
        s.core.owner = owner.to_string();
        s.core.repo = repo.to_string();
        s.core.is_verified = is_verified;
        s.core.status = status.map(str::to_string);
        s
    }

    fn entry(
        id: &str,
        catalog_app: Option<AppSummary>,
        enriched_app: Option<AppSummary>,
    ) -> DisplayTrendItem {
        let (owner, repo) = id.split_once('/').unwrap();
        DisplayTrendItem {
            rank: 1,
            item: TrendRepoItem {
                id: id.to_string(),
                name: repo.to_string(),
                owner: owner.to_string(),
                repo: repo.to_string(),
                stars: 100,
                stars_gained: Some(10),
                forks: None,
                description: None,
                url: None,
            },
            lower_id: id.to_ascii_lowercase(),
            catalog_app,
            enriched_app,
            enrichment_loading: false,
        }
    }

    fn badge(app: &AppSummary) -> Option<VerifiedBadgeVariant> {
        resolve_verified_badge_variant(
            app.core.is_verified,
            app.core.source.as_deref(),
            app.core.status.as_deref(),
        )
    }

    #[test]
    fn trend_row_local_badge_follows_local_library_hits_with_verified_priority() {
        let catalog_ids = HashSet::new();
        let local = vec![
            summary("acme/atlas", false, Some("collected")),
            summary("acme/draft", false, Some("draft")),
            summary("acme/verified", false, Some("submitted")),
        ];

        // 充实摘要命中本地库：盖 `source=local` 并显示本地收录徽标；无关行无标。
        let atlas = resolve_trend_summary(
            &entry("acme/atlas", None, Some(summary("acme/atlas", false, None))),
            &catalog_ids,
            &crate::stores::selectors::build_local_alias_status(&local),
        );
        assert_eq!(atlas.core.source.as_deref(), Some("local"));
        assert_eq!(atlas.core.is_cataloged, Some(true));
        assert_eq!(badge(&atlas), Some(VerifiedBadgeVariant::Local));
        let void = resolve_trend_summary(
            &entry("acme/void", None, Some(summary("acme/void", false, None))),
            &catalog_ids,
            &crate::stores::selectors::build_local_alias_status(&local),
        );
        assert_eq!(badge(&void), None);

        // 本地库尚未就绪（空）时不标，就绪后同一行补标。
        let pending = entry("acme/atlas", None, Some(summary("acme/atlas", false, None)));
        assert_eq!(
            badge(&resolve_trend_summary(
                &pending,
                &catalog_ids,
                &LocalAliasStatus::new()
            )),
            None
        );
        assert_eq!(
            badge(&resolve_trend_summary(
                &pending,
                &catalog_ids,
                &crate::stores::selectors::build_local_alias_status(&local)
            )),
            Some(VerifiedBadgeVariant::Local)
        );

        // 草稿不属于本地库：不显示本地收录徽标。
        let draft = resolve_trend_summary(
            &entry("acme/draft", None, Some(summary("acme/draft", false, None))),
            &catalog_ids,
            &crate::stores::selectors::build_local_alias_status(&local),
        );
        assert_eq!(badge(&draft), None);

        // 官方已验证的目录行即便同仓命中本地库，也只显示蓝标。
        let verified = resolve_trend_summary(
            &entry(
                "acme/verified",
                Some(summary("acme/verified", true, None)),
                None,
            ),
            &catalog_ids,
            &crate::stores::selectors::build_local_alias_status(&local),
        );
        assert_eq!(badge(&verified), Some(VerifiedBadgeVariant::Verified));

        // 未充实裸行降级为未收录摘要，不带任何认证徽标。
        let bare = resolve_trend_summary(
            &entry("acme/bare", None, None),
            &catalog_ids,
            &crate::stores::selectors::build_local_alias_status(&local),
        );
        assert_eq!(bare.core.is_cataloged, Some(false));
        assert_eq!(badge(&bare), None);
    }
}

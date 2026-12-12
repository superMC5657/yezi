//! 本地推荐引擎：核心纯算法归口 `yezi-recommend`，此处叠加 GitHub 信号同步（`sync`）与全链路评测测试。

#[cfg(test)]
mod eval_tests;
mod sync;
#[cfg(test)]
mod tests;

pub use yezi_recommend::{
    assemble_featured_page, explain_similarity_reasons, extract_affinity_tokens, featured,
    feed_jitter01, feed_stars_forks_base, infer_categories_from_repo, is_github_affinity_enabled,
    is_local_affinity_enabled, keyword_relevance, profile, score, seed_similarity_with_idf,
    similarity, similarity_from_tokens, similarity_tokens, text, top_signal_languages,
    AffinityCatalog, AffinitySources, CatalogIdf, FeaturedInput, FeaturedPage, FeaturedPick,
    FeaturedShelf, ProfileState, Reason, SeedRef, SeedRelation, ShelfKind, SimilarityTokens,
    SliceCatalog, UserAffinityProfile, FEED_JITTER_HALF, KEYWORD_RELEVANCE_MIN, MAX_REASONS,
    SETTING_ENABLE_GITHUB_AFFINITY, SETTING_ENABLE_LOCAL_AFFINITY, SHELF_SIZE,
};

pub(crate) use sync::spawn_github_affinity_sync;
pub use sync::{
    affinity_owner_repos_page_endpoint, affinity_starred_page_endpoint, should_sync_affinity,
    sync_github_affinity_signals_bg, AFFINITY_SYNC_COOLDOWN_SECS, AFFINITY_SYNC_MAX_PAGES,
    SETTING_AFFINITY_GITHUB_SYNCED_AT, SETTING_AFFINITY_STARRED_FORMAT_UPGRADED, STARRED_ACCEPT,
};

/// 判断距上次同步是否已超过冷却窗口（6 小时），用于应用启动时跨周期保鲜检查。
pub fn should_sync_affinity_on_startup(last_synced_at: Option<i64>, now_secs: i64) -> bool {
    match last_synced_at {
        None => true,
        Some(ts) if ts <= 0 => true,
        Some(ts) => now_secs.saturating_sub(ts) >= AFFINITY_SYNC_COOLDOWN_SECS,
    }
}

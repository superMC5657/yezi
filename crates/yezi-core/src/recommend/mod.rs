//! 本地推荐引擎：双语文本底座、亲和度画像、关键词相似度、精选页货架组装与 GitHub 信号同步。

#[cfg(test)]
mod eval_tests;
mod featured;
mod profile;
mod score;
mod similarity;
mod sync;
#[cfg(test)]
mod tests;
mod text;

use crate::db::{Database, RawAffinitySignals};
use std::collections::HashMap;

pub use featured::{
    assemble_featured_page, FeaturedInput, FeaturedPage, FeaturedPick, FeaturedShelf, ProfileState,
    ShelfKind, SHELF_SIZE,
};
pub use profile::{
    extract_affinity_tokens, infer_categories_from_repo, AffinityCatalog, Reason, SeedRef,
    SeedRelation, SliceCatalog, UserAffinityProfile, MAX_REASONS,
};
pub use score::{feed_jitter01, feed_stars_forks_base, FEED_JITTER_HALF};
pub use similarity::{
    explain_similarity_reasons, keyword_relevance, seed_similarity_with_idf, SimilarityTokens,
    KEYWORD_RELEVANCE_MIN,
};
pub(crate) use similarity::{similarity_from_tokens, similarity_tokens};
pub(crate) use sync::spawn_github_affinity_sync;
pub use sync::{
    affinity_owner_repos_page_endpoint, affinity_starred_page_endpoint, should_sync_affinity,
    sync_github_affinity_signals_bg, AFFINITY_SYNC_COOLDOWN_SECS, AFFINITY_SYNC_MAX_PAGES,
    SETTING_AFFINITY_GITHUB_SYNCED_AT, SETTING_AFFINITY_STARRED_FORMAT_UPGRADED, STARRED_ACCEPT,
};
pub use text::CatalogIdf;

/// 设置项键：推荐画像是否使用本地应用信息（收藏、版本关注、已安装、浏览、搜索；默认 `"true"`）。
pub const SETTING_ENABLE_LOCAL_AFFINITY: &str = "enable_local_affinity";

/// 设置项键：推荐画像是否使用 GitHub 用户信息（Star、Fork、自有仓库；默认 `"true"`）。
/// 关闭时同时停止 GitHub 画像信号的启动、登录与手动同步（判断在 `sync_github_affinity_signals_bg`）。
pub const SETTING_ENABLE_GITHUB_AFFINITY: &str = "enable_github_affinity";

/// 布尔设置开关：缺省或非 `"false"` / `"0"` 为开启。
fn is_switch_on(db: &Database, key: &str) -> bool {
    !matches!(
        db.get_setting(key)
            .ok()
            .flatten()
            .map(|s| s.trim().to_ascii_lowercase()),
        Some(v) if v == "false" || v == "0"
    )
}

/// 本地应用信息信号源开关。
pub fn is_local_affinity_enabled(db: &Database) -> bool {
    is_switch_on(db, SETTING_ENABLE_LOCAL_AFFINITY)
}

/// GitHub 用户信息信号源开关。
pub fn is_github_affinity_enabled(db: &Database) -> bool {
    is_switch_on(db, SETTING_ENABLE_GITHUB_AFFINITY)
}

/// 推荐画像启用的信号源；任一开启即为个性化推荐，全部关闭回到编辑精选。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffinitySources {
    pub local: bool,
    pub github: bool,
}

impl AffinitySources {
    pub const ALL: Self = Self {
        local: true,
        github: true,
    };

    pub fn load(db: &Database) -> Self {
        Self {
            local: is_local_affinity_enabled(db),
            github: is_github_affinity_enabled(db),
        }
    }

    pub fn any(self) -> bool {
        self.local || self.github
    }
}

/// 判断距上次同步是否已超过冷却窗口（6 小时），用于应用启动时跨周期保鲜检查。
pub fn should_sync_affinity_on_startup(last_synced_at: Option<i64>, now_secs: i64) -> bool {
    match last_synced_at {
        None => true,
        Some(ts) if ts <= 0 => true,
        Some(ts) => now_secs.saturating_sub(ts) >= AFFINITY_SYNC_COOLDOWN_SECS,
    }
}

/// 统计信号仓库中最常出现的 Top N 编程语言（用于设置页隐私数据看板展示）。
pub fn top_signal_languages(raw: &RawAffinitySignals, limit: usize) -> Vec<String> {
    let mut counts: HashMap<String, (String, usize)> = HashMap::new();
    for sig in &raw.repo_signals {
        let lang = sig.language.trim();
        if lang.is_empty() {
            continue;
        }
        let key = lang.to_lowercase();
        let entry = counts.entry(key).or_insert_with(|| (lang.to_string(), 0));
        entry.1 += 1;
    }
    let mut list: Vec<(String, usize)> = counts.into_values().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter().take(limit).map(|(lang, _)| lang).collect()
}

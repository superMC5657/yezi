use super::super::models::CatalogItem;
use super::super::CatalogService;
use super::{MergedOrigin, SimilarAppMatch, SimilarAppSeed, SimilarAppsPlan};
use crate::models::AppSummary;
use crate::recommend::feed_stars_forks_base;

/// 启发式搜索匹配打分权重常量
const SEARCH_SCORE_EXACT_MATCH: i32 = 100;
const SEARCH_SCORE_PREFIX_MATCH: i32 = 60;
const SEARCH_SCORE_NAME_CONTAINS: i32 = 40;
const SEARCH_SCORE_ALTERNATIVE_MATCH: i32 = 38;
const SEARCH_SCORE_ALIAS_CONTAINS: i32 = 35;
const SEARCH_SCORE_OWNER_OR_REPO_CONTAINS: i32 = 30;
const SEARCH_SCORE_DESCRIPTION_CONTAINS: i32 = 20;

/// 目录项对小写查询词 `q` 的关键词匹配分（0 = 未命中）；按优先级逐级小写化，命中即停。
fn search_score(item: &CatalogItem, q: &str) -> i32 {
    let name_lower = item.name.to_lowercase();
    if name_lower == q || item.id.to_lowercase() == q {
        return SEARCH_SCORE_EXACT_MATCH;
    }
    if name_lower.starts_with(q) {
        return SEARCH_SCORE_PREFIX_MATCH;
    }
    if name_lower.contains(q) {
        return SEARCH_SCORE_NAME_CONTAINS;
    }
    if crate::github::alternatives::resolved_alternatives(item)
        .iter()
        .any(|a| a.to_lowercase().contains(q))
    {
        return SEARCH_SCORE_ALTERNATIVE_MATCH;
    }
    if item.aliases.iter().any(|a| a.to_lowercase().contains(q)) {
        return SEARCH_SCORE_ALIAS_CONTAINS;
    }
    if item.owner.to_lowercase().contains(q) || item.repo.to_lowercase().contains(q) {
        return SEARCH_SCORE_OWNER_OR_REPO_CONTAINS;
    }
    // 单字符查询不触发简介模糊匹配，避免大量单字母噪点泛滥。
    if q.chars().count() >= 2
        && (item.description.to_lowercase().contains(q)
            || item
                .description_en
                .as_deref()
                .is_some_and(|en| en.to_lowercase().contains(q)))
    {
        return SEARCH_SCORE_DESCRIPTION_CONTAINS;
    }
    0
}

/// 分类过滤口径（大小写不敏感，`category` 或 `category_name` 任一相等）。
pub fn category_matches(item: &CatalogItem, cat_lower: &str) -> bool {
    item.category.to_lowercase() == cat_lower || item.category_name.to_lowercase() == cat_lower
}

/// 详情页相似项目的最低相似度；相似度由关键词相关度主导（见 `recommend::similarity_from_tokens`）。
const SIMILAR_MIN_SIMILARITY: f64 = 0.20;
/// 星数 + Fork 基线在排序里只作同等相关度下的轻微偏好（2 个数量级星数差约合 0.03 相似度）。
const SIMILAR_POPULARITY_TIEBREAK: f64 = 0.005;
const SIMILAR_DEFAULT_LIMIT: usize = 4;
const SIMILAR_MIN_LIMIT: usize = 1;
const SIMILAR_MAX_LIMIT: usize = 8;

/// 构造未收录应用临时 `AppSummary` 种子，供详情页相似项目打分使用。
fn build_external_seed_summary(seed: &SimilarAppSeed<'_>) -> AppSummary {
    let (parsed_owner, parsed_repo) = crate::forge::RepositoryUrlParser::parse(seed.clean_id)
        .map(|c| (c.owner, c.repo))
        .or_else(|| {
            seed.clean_id
                .split_once('/')
                .map(|(o, r)| (o.to_string(), r.to_string()))
        })
        .unwrap_or_else(|| (String::new(), seed.clean_id.to_string()));
    let owner = seed
        .owner
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(parsed_owner);
    let name = seed
        .name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| parsed_repo.clone());
    let category = seed
        .category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .unwrap_or_default();
    let description = seed
        .description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default();
    let description_en = seed
        .description_en
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    AppSummary {
        core: crate::models::AppCore {
            id: seed.clean_id.to_string(),
            name,
            description_en,
            owner,
            repo: parsed_repo,
            icon: String::new(),
            icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
            description,
            stars: 0,
            forks: 0,
            license: String::new(),
            latest_version: String::new(),
            category,
            category_name: String::new(),
            is_verified: false,
            forge: None,
            forge_host: None,
            homepage: None,
            platforms: Vec::new(),
            is_cataloged: Some(false),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: crate::github::alternatives::resolved_alternatives_for(
                &[],
                seed.clean_id,
            ),
        },
    }
}

impl CatalogService {
    /// 本地合并目录搜索（空查询按 stars 降序，命中分类名返回全分类，否则按关键词匹配分排序）。
    pub fn search_local_catalog(&self, query: &str) -> Vec<AppSummary> {
        self.search_local_catalog_filtered(query, |_| true)
    }

    /// 分类词命中以完整目录为准，再按当前可见范围投影，避免筛掉整类后回退成关键词搜索。
    pub fn search_local_catalog_filtered(
        &self,
        query: &str,
        include: impl Fn(&CatalogItem) -> bool,
    ) -> Vec<AppSummary> {
        let mut q = query.trim().to_lowercase();
        // 仓库链接按规范坐标匹配，离线时也能定位已收录项目。
        if q.contains('/') {
            q = crate::forge::canonical_app_id(&q).unwrap_or(q);
        }
        let store = self.read_store();
        let by_stars_desc = |mut rows: Vec<AppSummary>| {
            rows.sort_by_key(|b| std::cmp::Reverse(b.core.stars));
            rows
        };

        if q.is_empty() {
            return by_stars_desc(
                store
                    .merged()
                    .filter(|(item, _)| include(item))
                    .map(|(item, origin)| Self::project_merged_summary(item, origin))
                    .collect(),
            );
        }

        let mut category_hits: Vec<(&CatalogItem, MergedOrigin)> = Vec::new();
        let mut keyword_hits: Vec<(i32, &CatalogItem, MergedOrigin)> = Vec::new();
        for (item, origin) in store.merged() {
            if category_matches(item, &q) {
                category_hits.push((item, origin));
            }
            // 分类命中即整体走分类分支，之后不必再算关键词分。
            if category_hits.is_empty() {
                let score = search_score(item, &q);
                if score > 0 {
                    keyword_hits.push((score, item, origin));
                }
            }
        }

        if !category_hits.is_empty() {
            return by_stars_desc(
                category_hits
                    .into_iter()
                    .filter(|(item, _)| include(item))
                    .map(|(item, origin)| Self::project_merged_summary(item, origin))
                    .collect(),
            );
        }

        keyword_hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.stars.cmp(&a.1.stars)));
        keyword_hits
            .into_iter()
            .filter(|(_, item, _)| include(item))
            .map(|(_, item, origin)| Self::project_merged_summary(item, origin))
            .collect()
    }

    /// 基于读锁内 `CatalogStore::derived()`（IDF + 别名）计算相似开源项目（零网络）。
    pub fn find_similar_apps(
        &self,
        seed: &SimilarAppSeed<'_>,
        hidden_ids: &std::collections::HashSet<String>,
        limit: Option<usize>,
    ) -> SimilarAppsPlan {
        let store = self.read_store();
        let derived = store.derived();
        let clean_lower = seed.clean_id.to_lowercase();

        let seed_summary = if let Some(item) = store.get(&clean_lower) {
            item.to_summary()
        } else {
            build_external_seed_summary(seed)
        };
        let target_alternatives = seed_summary.core.alternatives.clone();

        let seed_tokens =
            crate::recommend::similarity_tokens(&seed_summary, Some(&*derived.aliases));

        let prepared_seed = seed_tokens.prepare(&derived.idf);

        let cap = limit
            .unwrap_or(SIMILAR_DEFAULT_LIMIT)
            .clamp(SIMILAR_MIN_LIMIT, SIMILAR_MAX_LIMIT);

        struct Candidate {
            rank: f64,
            stars: u64,
            similarity: f64,
            app: AppSummary,
            tokens: crate::recommend::similarity::SimilarityTokens,
        }
        let mut scored: Vec<Candidate> = Vec::with_capacity(cap);
        for (item, origin) in store.merged() {
            let item_lower = item.id.to_lowercase();
            if item_lower == clean_lower || hidden_ids.contains(&item_lower) {
                continue;
            }
            let cand_summary = Self::project_merged_summary(item, origin);
            let cand_tokens =
                crate::recommend::similarity_tokens(&cand_summary, Some(&*derived.aliases));
            let sim = prepared_seed.score(&cand_tokens.prepare(&derived.idf));
            if sim < SIMILAR_MIN_SIMILARITY {
                continue;
            }
            let rank =
                sim + SIMILAR_POPULARITY_TIEBREAK * feed_stars_forks_base(item.stars, item.forks);
            // 只保留前 cap 项的全文词元供解释使用。相等时排在已有项之后，与稳定排序一致。
            let pos = scored.partition_point(|kept| {
                rank.partial_cmp(&kept.rank)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| item.stars.cmp(&kept.stars))
                    .then_with(|| kept.app.core.id.cmp(&cand_summary.core.id))
                    .is_le()
            });
            if pos < cap {
                if scored.len() == cap {
                    scored.pop();
                }
                scored.insert(
                    pos,
                    Candidate {
                        rank,
                        stars: item.stars,
                        similarity: sim,
                        app: cand_summary,
                        tokens: cand_tokens,
                    },
                );
            }
        }

        let items = scored
            .into_iter()
            .map(|candidate| {
                let reasons = crate::recommend::similarity::explain_similarity_from_tokens(
                    &seed_tokens,
                    &candidate.app,
                    &derived.idf,
                    &candidate.tokens,
                );
                SimilarAppMatch {
                    app: candidate.app,
                    similarity: candidate.similarity,
                    reasons,
                }
            })
            .collect();

        SimilarAppsPlan {
            target_id: seed.clean_id.to_string(),
            target_alternatives,
            items,
        }
    }
}

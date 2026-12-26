//! 精选页货架组装纯函数：输入合并目录与本地画像，输出整页结构。

use super::score::{feed_jitter01, feed_stars_forks_base, FEED_JITTER_HALF};
use super::{Reason, SeedRelation, SimilarityTokens, UserAffinityProfile, MAX_REASONS};
use serde::Serialize;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use yezi_model::models::AppSummary;

/// hero 条目数（1 大 2 小）。
pub const HERO_SIZE: usize = 3;
/// 货架条目数。
pub const SHELF_SIZE: usize = 4;
/// 货架最少条目数：不足则整排不出。
pub const SHELF_MIN: usize = 3;
/// `because_you` 候选与种子的最低相似度。
pub const SEED_SIMILARITY_MIN: f64 = 0.28;
/// hero 附带种子理由的最低相似度。
const HERO_SEED_REASON_MIN: f64 = 0.45;
/// 画像分类权重低于此值视为「较少接触」，优先进入探索货架。
pub const EXPLORE_WEIGHT_MAX: f64 = 0.15;
/// 「本月新入库」窗口（天）。
pub const FRESH_WINDOW_DAYS: i64 = 30;
/// 画像信号数达到此值进入 `rich`。
pub const RICH_SIGNAL_MIN: usize = 5;
/// 精选货架采样的抖动半幅（全幅 2.30，约等于 10 倍星数的竞争窗口），让头部随访问种子轮换。
pub const SHELF_JITTER_HALF: f64 = 1.15;
/// 星数低于此值的长尾应用只用窄幅抖动，避免靠极端随机数登上 hero。
pub const SHELF_WIDE_JITTER_MIN_STARS: u64 = 500;
/// 探索货架在每个分类内的精品池大小（按纯质量分取前 N，再按访问种子挑 1 款）。
pub const EXPLORE_PER_CAT_POOL: usize = 5;
/// hero 在每个分类内的候选池：得分前 N 名里按访问种子挑 1 款，
/// 画像把整个分类抬高时头部不会被同一款星数最高的应用长期占住。
pub const HERO_POOL: usize = 5;
/// 分类精选的候选池：得分前 N 名里按访问种子抽 `SHELF_SIZE` 个。
pub const CATEGORY_PICK_POOL: usize = 8;
/// hero 与分类精选抽样的种子盐，与得分抖动的种子错开。
const HERO_PICK_SALT: u64 = 0x9e37_79b9_7f4a_7c15;
const CATEGORY_PICK_SALT: u64 = 0xc2b2_ae3d_27d4_eb4f;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileState {
    Off,
    Cold,
    Warm,
    Rich,
}

impl ProfileState {
    fn personalized(self) -> bool {
        matches!(self, Self::Warm | Self::Rich)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfKind {
    BecauseYou,
    CategoryPick,
    Explore,
    Fresh,
}

impl ShelfKind {
    /// 页面自上而下的展示位次，与组装去重顺序无关。
    fn display_rank(self) -> u8 {
        match self {
            Self::BecauseYou => 0,
            Self::CategoryPick => 1,
            Self::Explore => 2,
            Self::Fresh => 3,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FeaturedPick {
    pub app: AppSummary,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeaturedShelf {
    pub kind: ShelfKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_relation: Option<SeedRelation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub items: Vec<FeaturedPick>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeaturedPage {
    pub profile_state: ProfileState,
    pub hero: Vec<FeaturedPick>,
    pub shelves: Vec<FeaturedShelf>,
}

/// 组装输入。
pub struct FeaturedInput<'a> {
    /// 合并目录全量（远端 + 本地收录），用于候选与种子查找。
    pub all: Vec<AppSummary>,
    /// App 层平台筛选后的可见 id（小写）；`None` 表示不限制。
    pub allowed_ids: Option<&'a HashSet<String>>,
    /// 隐藏规则命中的 id（小写）。
    pub hidden_ids: &'a HashSet<String>,
    /// 本地画像（关闭个性化时也传入，用于排除已知应用与负反馈）。
    pub profile: Option<&'a UserAffinityProfile>,
    pub enabled: bool,
    pub visit_seed: u64,
    pub now_secs: i64,
}

pub fn resolve_profile_state(enabled: bool, profile: Option<&UserAffinityProfile>) -> ProfileState {
    if !enabled {
        return ProfileState::Off;
    }
    match profile {
        Some(p) if p.has_signals && p.signal_count >= RICH_SIGNAL_MIN => ProfileState::Rich,
        Some(p) if p.has_signals && p.signal_count > 0 => ProfileState::Warm,
        _ => ProfileState::Cold,
    }
}

struct Scored<'a> {
    app: &'a AppSummary,
    id: String,
    category: String,
    affinity: Option<super::profile::AffinityBreakdown>,
    score: f64,
    /// 纯星数 + Fork 质量分（无抖动）。
    base: f64,
}

/// 货架采样质量。
struct ShelfQuality {
    /// 纯星数 + Fork 质量基线。
    base: f64,
    /// 基线 + 按访问种子的确定性抖动（长尾应用只用窄幅抖动）。
    sampled: f64,
}

fn shelf_quality(app: &AppSummary, id: &str, visit_seed: u64) -> ShelfQuality {
    let base = feed_stars_forks_base(app.core.stars, app.core.forks);
    let half = if app.core.stars >= SHELF_WIDE_JITTER_MIN_STARS {
        SHELF_JITTER_HALF
    } else {
        FEED_JITTER_HALF
    };
    let jitter = (feed_jitter01(id, visit_seed) - 0.5) * half * 2.0;
    ShelfQuality {
        base,
        sampled: base + jitter,
    }
}

/// 分类顺序中把「少推这类」挪走：其余分类足够 `want` 个时直接丢弃，否则排在队尾兜底。
fn demote_dismissed(order: Vec<String>, dismissed: &HashSet<String>, want: usize) -> Vec<String> {
    let (kept, demoted): (Vec<String>, Vec<String>) =
        order.into_iter().partition(|c| !dismissed.contains(c));
    if kept.len() >= want {
        kept
    } else {
        kept.into_iter().chain(demoted).collect()
    }
}

pub fn assemble_featured_page(input: FeaturedInput<'_>) -> FeaturedPage {
    let state = resolve_profile_state(input.enabled, input.profile);
    let personalized = state.personalized();
    let profile = input.profile;
    // 个性化状态下参与打分与解释的画像；关闭个性化或冷启动时为 None
    let personal = profile.filter(|_| personalized);
    let visit_seed = input.visit_seed;
    let empty: HashSet<String> = HashSet::new();
    let dismissed_cats = profile.map(|p| &p.dismissed_categories).unwrap_or(&empty);
    let is_dismissed_category = |cat: &str| dismissed_cats.contains(cat);
    let mut by_id: HashMap<String, &AppSummary> = HashMap::with_capacity(input.all.len());

    // 已安装 / 已收藏 / 已关注与「不感兴趣」的应用都不进推荐货架（仍可作为种子被查找）
    let excluded = |id: &str| -> bool {
        profile
            .map(|p| {
                p.installed_ids.contains(id)
                    || p.explicit_local_ids.contains(id)
                    || p.dismissed_app_ids.contains(id)
            })
            .unwrap_or(false)
    };
    let mut ranked: Vec<Scored> = Vec::new();
    for app in &input.all {
        let id = app.core.id.to_lowercase();
        if let std::collections::hash_map::Entry::Vacant(e) = by_id.entry(id.clone()) {
            e.insert(app);
        } else {
            continue;
        }
        if input.hidden_ids.contains(&id)
            || input.allowed_ids.map(|s| !s.contains(&id)).unwrap_or(false)
            || excluded(&id)
        {
            continue;
        }
        let quality = shelf_quality(app, &id, visit_seed);
        let category = app.core.category.trim().to_lowercase();
        let affinity = personal.map(|p| p.breakdown_with_keys(app, &id, &category));
        ranked.push(Scored {
            score: quality.sampled + affinity.as_ref().map(|b| b.boost()).unwrap_or(0.0),
            affinity,
            category,
            id,
            base: quality.base,
            app,
        });
    }
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.app.core.id.cmp(&b.app.core.id))
    });

    let mut used: HashSet<&str> = HashSet::new();
    let explain = |s: &Scored| -> Vec<Reason> {
        personal
            .zip(s.affinity.as_ref())
            .map(|(p, b)| p.explain_breakdown(s.app, &s.category, b))
            .unwrap_or_default()
    };

    // 种子相似度词元：每个种子与每个候选各只分词一次，在 hero 与 because_you 间复用。
    let seeds = profile.map(|p| p.seeds.as_slice()).unwrap_or(&[]);
    let seed_tokens: HashMap<&str, SimilarityTokens> = match personal {
        Some(p) => seeds
            .iter()
            .filter_map(|sr| Some((sr.id.as_str(), p.similarity_tokens(by_id.get(&sr.id)?))))
            .collect(),
        None => HashMap::new(),
    };
    let cand_tokens: Vec<OnceCell<SimilarityTokens>> =
        ranked.iter().map(|_| OnceCell::new()).collect();
    let seed_prepared: HashMap<_, _> = seed_tokens
        .iter()
        .filter_map(|(id, tokens)| Some((*id, tokens.prepare(&personal?.idf))))
        .collect();
    let prepared: Vec<OnceCell<_>> = ranked.iter().map(|_| OnceCell::new()).collect();
    let candidate = |p: &UserAffinityProfile, i: usize| {
        cand_tokens[i].get_or_init(|| p.similarity_tokens(ranked[i].app))
    };
    let similarity = |p: &UserAffinityProfile, seed_id: &str, i: usize| {
        let seed = seed_prepared.get(seed_id)?;
        let cand = prepared[i].get_or_init(|| candidate(p, i).prepare(&p.idf));
        Some(seed.score(cand))
    };

    // hero：分类互斥，分类先后由该分类最高分决定；分类内从前 HERO_POOL 名里按访问种子挑一款。
    //      「少推这类」分类只在其余分类凑不满时补位
    let mut hero: Vec<FeaturedPick> = Vec::new();
    let mut hero_cats: HashSet<String> = HashSet::new();
    for allow_dismissed in [false, true] {
        for leader in ranked.iter() {
            if hero.len() >= HERO_SIZE {
                break;
            }
            let cat = &leader.category;
            if (!allow_dismissed && is_dismissed_category(cat)) || hero_cats.contains(cat) {
                continue;
            }
            let pool = category_pool(&ranked, cat, HERO_POOL, |_| true);
            let Some(idx) = sample_indices(&ranked, &pool, 1, visit_seed ^ HERO_PICK_SALT)
                .into_iter()
                .next()
            else {
                continue;
            };
            let s = &ranked[idx];
            hero_cats.insert(cat.clone());
            let mut reasons = Vec::new();
            if let Some(p) = personal {
                if let Some((seed_ref, _)) = seeds
                    .iter()
                    .filter_map(|sr| {
                        let sim = similarity(p, &sr.id, idx)?;
                        (sim >= HERO_SEED_REASON_MIN).then_some((sr, sim))
                    })
                    .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                {
                    reasons.push(Reason::Seed {
                        seed_id: seed_ref.id.clone(),
                        relation: seed_ref.relation,
                    });
                }
            }
            reasons.extend(explain(s));
            reasons.truncate(MAX_REASONS);
            used.insert(s.id.as_str());
            hero.push(FeaturedPick {
                app: s.app.clone(),
                reasons,
            });
        }
    }

    let mut shelves: Vec<FeaturedShelf> = Vec::new();
    let max_score = ranked
        .iter()
        .map(|s| s.score)
        .fold(f64::MIN, f64::max)
        .max(1e-9);

    // because_you
    let mut seed_cats: HashSet<String> = HashSet::new();
    let mut because_count = 0usize;
    if let Some(p) = personal {
        let want = if state == ProfileState::Rich { 2 } else { 1 };
        // 被「少推这类」的分类不作为种子分类，也不出现在 because_you 候选里
        let live_seeds: Vec<_> = p
            .top_seeds(usize::MAX)
            .into_iter()
            .filter(|s| !is_dismissed_category(&s.category))
            .take(want + 2)
            .collect();
        for seed_ref in live_seeds {
            if because_count >= want {
                break;
            }
            let Some(seed) = seed_tokens.get(seed_ref.id.as_str()) else {
                continue;
            };
            let mut cands: Vec<(f64, usize)> = ranked
                .iter()
                .enumerate()
                .filter(|(_, s)| !is_dismissed_category(&s.category))
                .filter(|(_, s)| !used.contains(s.id.as_str()))
                .filter(|(_, s)| !s.app.core.id.eq_ignore_ascii_case(&seed_ref.id))
                .filter_map(|(idx, s)| {
                    let sim = similarity(p, &seed_ref.id, idx)?;
                    (sim >= SEED_SIMILARITY_MIN)
                        .then_some((0.6 * sim + 0.4 * s.score / max_score, idx))
                })
                .collect();
            cands.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| ranked[a.1].app.core.id.cmp(&ranked[b.1].app.core.id))
            });
            if cands.len() < SHELF_MIN {
                continue;
            }
            let items: Vec<FeaturedPick> = cands
                .into_iter()
                .take(SHELF_SIZE)
                .map(|(_, i)| {
                    let s = &ranked[i];
                    used.insert(s.id.as_str());
                    let reason = explain(s)
                        .into_iter()
                        .find(|r| matches!(r, Reason::Owner { .. } | Reason::Keywords { .. }))
                        .unwrap_or_else(|| p.shared_seed_reason(seed, candidate(p, i)));
                    FeaturedPick {
                        app: s.app.clone(),
                        reasons: vec![reason],
                    }
                })
                .collect();
            seed_cats.insert(seed_ref.category.clone());
            because_count += 1;
            shelves.push(FeaturedShelf {
                kind: ShelfKind::BecauseYou,
                seed_id: Some(seed_ref.id.clone()),
                seed_relation: Some(seed_ref.relation),
                category: None,
                items,
            });
        }
    }

    // fresh（非 rich，或 rich 但 because_you 不足 2 排时补位）
    if state != ProfileState::Rich || because_count < 2 {
        let cutoff = date_string_days_ago(input.now_secs, FRESH_WINDOW_DAYS);
        let mut fresh: Vec<&Scored> = ranked
            .iter()
            .filter(|s| !is_dismissed_category(&s.category))
            .filter(|s| !used.contains(s.id.as_str()))
            .filter(|s| {
                s.app
                    .core
                    .added_at
                    .as_deref()
                    .map(|d| d >= cutoff.as_str())
                    .unwrap_or(false)
            })
            .collect();
        fresh.sort_by(|a, b| {
            b.app
                .core
                .stars
                .cmp(&a.app.core.stars)
                .then_with(|| a.app.core.id.cmp(&b.app.core.id))
        });
        if fresh.len() >= SHELF_MIN {
            let items: Vec<FeaturedPick> = fresh
                .into_iter()
                .take(SHELF_SIZE)
                .map(|s| {
                    used.insert(s.id.as_str());
                    FeaturedPick {
                        app: s.app.clone(),
                        reasons: vec![Reason::Fresh {
                            added_at: s.app.core.added_at.clone().unwrap_or_default(),
                        }],
                    }
                })
                .collect();
            shelves.push(FeaturedShelf {
                kind: ShelfKind::Fresh,
                seed_id: None,
                seed_relation: None,
                category: None,
                items,
            });
        }
    }

    // category_pick
    let want_cats = match state {
        ProfileState::Warm => 1,
        _ => 2,
    };
    let category_order: Vec<String> = if personalized {
        profile
            .map(|p| {
                p.top_categories(4)
                    .into_iter()
                    .map(|(c, _)| c)
                    .filter(|c| !seed_cats.contains(c))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        rotated_categories(&ranked, visit_seed)
    };
    // 个性化分类只来自画像，被抑制分类直接剔除；无画像轮换池在其余分类不足时才用它兜底
    let category_order = if personalized {
        category_order
            .into_iter()
            .filter(|c| !is_dismissed_category(c))
            .collect()
    } else {
        demote_dismissed(category_order, dismissed_cats, want_cats)
    };
    let mut picked_cats = 0;
    for cat in &category_order {
        if picked_cats >= want_cats {
            break;
        }
        // 分类内前 CATEGORY_PICK_POOL 名按访问种子抽 SHELF_SIZE 个，展示仍按得分先后
        let pool = category_pool(&ranked, cat, CATEGORY_PICK_POOL, |s| {
            !used.contains(s.id.as_str())
        });
        let picked = sample_indices(&ranked, &pool, SHELF_SIZE, visit_seed ^ CATEGORY_PICK_SALT);
        if picked.len() < SHELF_MIN {
            continue;
        }
        let items: Vec<FeaturedPick> = picked
            .into_iter()
            .map(|i| &ranked[i])
            .map(|s| {
                used.insert(s.id.as_str());
                let mut reasons = explain(s);
                reasons.retain(|r| !matches!(r, Reason::Category { .. }));
                reasons.truncate(1);
                FeaturedPick {
                    app: s.app.clone(),
                    reasons,
                }
            })
            .collect();
        picked_cats += 1;
        shelves.push(FeaturedShelf {
            kind: ShelfKind::CategoryPick,
            seed_id: None,
            seed_relation: None,
            category: Some(cat.clone()),
            items,
        });
    }

    // explore（仅 rich）：SHELF_SIZE 个不同分类各出 1 款代表作（分类质量前 N 的精品池里按访问种子挑）。
    // 分类先取少接触分类（按访问种子轮换先后）；不足 SHELF_SIZE 个时，按画像权重从低到高补其余分类
    if let (ProfileState::Rich, Some(p)) = (state, profile) {
        let weight = |cat: &str| p.category_weights.get(cat).copied().unwrap_or(0.0);
        let mut pools: HashMap<String, Vec<&Scored>> = HashMap::new();
        for s in &ranked {
            let cat = &s.category;
            if cat.is_empty() || is_dismissed_category(cat) || used.contains(s.id.as_str()) {
                continue;
            }
            pools.entry(cat.clone()).or_default().push(s);
        }
        let (mut unexplored, mut familiar): (Vec<String>, Vec<String>) = pools
            .keys()
            .cloned()
            .partition(|cat| weight(cat) < EXPLORE_WEIGHT_MAX);
        unexplored.sort_by(|a, b| jitter_order(a, b, visit_seed).then_with(|| a.cmp(b)));
        familiar.sort_by(|a, b| {
            weight(a)
                .partial_cmp(&weight(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(b))
        });
        let picks: Vec<(String, &Scored)> = unexplored
            .into_iter()
            .chain(familiar)
            .take(SHELF_SIZE)
            .filter_map(|cat| {
                let mut pool = pools.remove(&cat)?;
                pool.sort_by(|a, b| {
                    b.base
                        .partial_cmp(&a.base)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.app.core.id.cmp(&b.app.core.id))
                });
                pool.truncate(EXPLORE_PER_CAT_POOL);
                let pick = pool.into_iter().max_by(|a, b| {
                    jitter_order(&a.app.core.id, &b.app.core.id, visit_seed)
                        .then_with(|| b.app.core.id.cmp(&a.app.core.id))
                })?;
                Some((cat, pick))
            })
            .collect();
        let items: Vec<FeaturedPick> = picks
            .into_iter()
            .map(|(cat, s)| FeaturedPick {
                app: s.app.clone(),
                reasons: vec![Reason::Explore { category: cat }],
            })
            .collect();
        if items.len() >= SHELF_MIN {
            shelves.push(FeaturedShelf {
                kind: ShelfKind::Explore,
                seed_id: None,
                seed_relation: None,
                category: None,
                items,
            });
        }
    }

    // 组装按去重优先级进行，输出按展示位次排列（稳定排序，同类货架保持组装先后）。
    shelves.sort_by_key(|s| s.kind.display_rank());

    FeaturedPage {
        profile_state: state,
        hero,
        shelves,
    }
}

/// 两个键按种子抖动值升序比较（相等时由调用方决定次序）。
fn jitter_order(a: &str, b: &str, seed: u64) -> std::cmp::Ordering {
    feed_jitter01(a, seed)
        .partial_cmp(&feed_jitter01(b, seed))
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// `cat` 分类里满足 `keep` 的得分前 `n` 名（`ranked` 下标，按得分降序）。
fn category_pool(
    ranked: &[Scored<'_>],
    cat: &str,
    n: usize,
    keep: impl Fn(&Scored<'_>) -> bool,
) -> Vec<usize> {
    ranked
        .iter()
        .enumerate()
        .filter(|(_, s)| s.app.core.category.trim().eq_ignore_ascii_case(cat) && keep(s))
        .map(|(i, _)| i)
        .take(n)
        .collect()
}

/// 从 `pool`（`ranked` 下标，按得分降序）里按种子确定性抽 `n` 个，结果仍按得分先后排列。
fn sample_indices(ranked: &[Scored<'_>], pool: &[usize], n: usize, seed: u64) -> Vec<usize> {
    let mut drawn: Vec<usize> = pool.to_vec();
    drawn.sort_by(|&a, &b| {
        jitter_order(&ranked[b].app.core.id, &ranked[a].app.core.id, seed).then_with(|| a.cmp(&b))
    });
    drawn.truncate(n);
    drawn.sort_unstable();
    drawn
}

/// 无画像时的分类轮换：候选中出现的分类按访问种子抖动排序。
fn rotated_categories(ranked: &[Scored<'_>], visit_seed: u64) -> Vec<String> {
    let mut cats: Vec<String> = ranked
        .iter()
        .map(|s| &s.category)
        .filter(|c| !c.is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .cloned()
        .collect();
    cats.sort_by(|a, b| jitter_order(a, b, visit_seed).then_with(|| a.cmp(b)));
    cats
}

/// `now_secs` 往前 `days` 天的 UTC 日期，格式 `YYYY-MM-DD`（与 `added_at` 可直接按字符串比较）。
fn date_string_days_ago(now_secs: i64, days: i64) -> String {
    let ts = now_secs.saturating_sub(days * 86400);
    match time::OffsetDateTime::from_unix_timestamp(ts) {
        Ok(dt) => {
            let d = dt.date();
            format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
        }
        Err(_) => String::from("0000-00-00"),
    }
}

#[cfg(test)]
#[path = "featured_tests.rs"]
mod tests;

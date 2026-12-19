use super::similarity::{
    seed_similarity_with_idf, shared_high_idf_keywords, similarity_from_tokens, similarity_tokens,
    SimilarityTokens,
};
use super::text::{self, CatalogIdf};
use super::AffinitySources;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use yezi_db::{
    FeedbackScope, RawAffinitySignals, RepoRelation, UncatalogedSignalBrief, UserRepoSignal,
};
use yezi_model::catalog_models::CatalogItem;
use yezi_model::models::AppSummary;

/// 推荐种子与用户的关系（推荐理由「因为你 X 了 Y」中的 X）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedRelation {
    Favorite,
    Installed,
    Watched,
    Starred,
    Forked,
    Owned,
}

/// 画像中的一个推荐种子：命中目录、用户与之有显式关系的应用。
#[derive(Debug, Clone, PartialEq)]
pub struct SeedRef {
    pub id: String,
    pub relation: SeedRelation,
    /// 基准权重 × 时间衰减，用于挑选近期最强的种子。
    pub strength: f64,
    pub category: String,
}

/// 推荐理由（与打分同源，见 `affinity_explain`）。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    Seed {
        seed_id: String,
        relation: SeedRelation,
    },
    Category {
        category: String,
    },
    Owner {
        owner: String,
    },
    Keywords {
        tokens: Vec<String>,
    },
    Fresh {
        added_at: String,
    },
    Explore {
        category: String,
    },
}

/// 用户本地亲和度画像（内存中由 `RawAffinitySignals` 实时聚合）。
#[derive(Debug, Clone, Default)]
pub struct UserAffinityProfile {
    pub has_signals: bool,
    pub category_weights: HashMap<String, f64>,
    pub owner_weights: HashMap<String, f64>,
    pub token_weights: HashMap<String, f64>,
    /// 已收藏 / 关注 / Star / 已安装的应用：推荐时让位推新。
    pub known_ids: HashSet<String>,
    /// 参与聚合的信号条数（画像状态分档与隐私看板使用）。
    pub signal_count: usize,
    /// 已安装应用：不进精选页推荐区块。
    pub installed_ids: HashSet<String>,
    /// 应用内显式关系（收藏 ∪ 关注 ∪ 已安装），不受信号源开关影响：精选货架硬排除。
    pub explicit_local_ids: HashSet<String>,
    /// 有效期内被标记「不感兴趣」的应用。
    pub dismissed_app_ids: HashSet<String>,
    /// 有效期内被标记「少推这类」的分类 key。
    pub dismissed_categories: HashSet<String>,
    /// 推荐种子，按 `strength` 降序、同 id 只保留最强关系。
    pub seeds: Vec<SeedRef>,
    /// 构建画像时目录的逆文档频率（与目录共享，目录不变时不重算）。
    pub idf: Arc<CatalogIdf>,
    /// 目录条目别名（小写 id → aliases），供种子相似度使用。
    pub aliases: Arc<HashMap<String, Vec<String>>>,
}

/// 画像构建所需的目录只读视图：按小写 id 点查、按小写仓库名反查上游，
/// 以及目录级 IDF 与别名（实现方可缓存，画像只持有 `Arc`）。
pub trait AffinityCatalog {
    fn item(&self, id_lower: &str) -> Option<&CatalogItem>;
    /// 仓库名相同的目录条目中星数最高者；并列取目录顺序中最后一条。
    fn top_by_repo_name(&self, repo_lower: &str) -> Option<&CatalogItem>;
    fn idf(&self) -> Arc<CatalogIdf>;
    fn aliases(&self) -> Arc<HashMap<String, Vec<String>>>;
}

/// 基于目录切片现建索引的视图（单测与一次性调用；常驻目录走 `CatalogService::build_affinity_profile`）。
pub struct SliceCatalog<'a> {
    by_id: HashMap<String, &'a CatalogItem>,
    by_repo_name: HashMap<String, Vec<&'a CatalogItem>>,
    idf: Arc<CatalogIdf>,
    aliases: Arc<HashMap<String, Vec<String>>>,
}

impl<'a> SliceCatalog<'a> {
    pub fn new(catalog: &'a [CatalogItem]) -> Self {
        let mut by_id: HashMap<String, &CatalogItem> = HashMap::with_capacity(catalog.len());
        let mut by_repo_name: HashMap<String, Vec<&CatalogItem>> = HashMap::new();
        let mut aliases: HashMap<String, Vec<String>> = HashMap::new();
        for item in catalog {
            let id = item.id.to_lowercase();
            if !item.aliases.is_empty() {
                aliases.insert(id.clone(), item.aliases.clone());
            }
            by_id.insert(id, item);
            by_repo_name
                .entry(item.repo.to_lowercase())
                .or_default()
                .push(item);
        }
        Self {
            by_id,
            by_repo_name,
            idf: Arc::new(CatalogIdf::from_catalog(catalog)),
            aliases: Arc::new(aliases),
        }
    }
}

impl AffinityCatalog for SliceCatalog<'_> {
    fn item(&self, id_lower: &str) -> Option<&CatalogItem> {
        self.by_id.get(id_lower).copied()
    }

    fn top_by_repo_name(&self, repo_lower: &str) -> Option<&CatalogItem> {
        self.by_repo_name
            .get(repo_lower)
            .and_then(|list| list.iter().max_by_key(|c| c.stars).copied())
    }

    fn idf(&self) -> Arc<CatalogIdf> {
        self.idf.clone()
    }

    fn aliases(&self) -> Arc<HashMap<String, Vec<String>>> {
        self.aliases.clone()
    }
}

/// 各信号的时间衰减半衰期（天）。
const DECAY_HALF_LIFE_DAYS: f64 = 30.0;
pub const SHORT_DECAY_HALF_LIFE_DAYS: f64 = 7.0;
/// 浏览历史单应用权重模型参数：基准权重 0.6，5 分钟突发防抖，log2 上限系数 3.5（封顶 2.1）。
const VIEW_BASE_WEIGHT: f64 = 0.6;
const VIEW_BURST_DEBOUNCE_SECS: i64 = 300;
const VIEW_LOG_CAP: f64 = 3.5;

/// 本地通道与 GitHub 通道都有信号时的融合系数。
const LOCAL_CHANNEL_SHARE: f64 = 0.65;
const GITHUB_CHANNEL_SHARE: f64 = 0.35;
/// 软饱和归一化的置信尺度。
const CAT_TAU: f64 = 2.2;
const OWNER_TAU: f64 = 2.5;
const TOKEN_TAU: f64 = 2.0;
/// 兴趣种子分类的最低权重。
const INTEREST_SEED_FLOOR: f64 = 0.75;
/// 「少推这类」分类在打分时的抑制量。
const DISMISSED_CATEGORY_PENALTY: f64 = 1.5;
/// 已知应用（收藏 / 关注 / Star / 已装）在主信息流中的让位量。
const KNOWN_PENALTY: f64 = 1.2;
/// 关键词前 3 名的单调加权系数。
const TOKEN_RANK_COEFFS: [f64; 3] = [0.60, 0.25, 0.15];

/// 计算同一应用多次浏览的衰减对数权重：`0.6 * min(log2(1 + c_eff), 3.5)`。
/// 5 分钟窗口内的连续浏览只计一次；其余每次按 7 天半衰期衰减后求和得到 `c_eff`。
pub fn compute_effective_view_weight(timestamps: &[i64], now_secs: i64) -> f64 {
    if timestamps.is_empty() {
        return 0.0;
    }
    let mut sorted = timestamps.to_vec();
    sorted.sort_unstable();

    let mut c_eff = 0.0_f64;
    let mut last_kept: Option<i64> = None;
    for ts in sorted {
        if let Some(prev) = last_kept {
            if ts - prev < VIEW_BURST_DEBOUNCE_SECS {
                continue;
            }
        }
        last_kept = Some(ts);
        c_eff += time_decay_with(ts, now_secs, SHORT_DECAY_HALF_LIFE_DAYS, 0.0);
    }
    if c_eff <= 0.0 {
        return 0.0;
    }
    let factor = (1.0 + c_eff).log2().min(VIEW_LOG_CAP);
    VIEW_BASE_WEIGHT * factor
}

/// 30 天半衰期时间衰减函数，保底系数 `0.25`。
pub fn time_decay(timestamp: i64, now_secs: i64) -> f64 {
    time_decay_with(timestamp, now_secs, DECAY_HALF_LIFE_DAYS, 0.25)
}

/// 指定半衰期与保底系数的时间衰减。
pub fn time_decay_with(timestamp: i64, now_secs: i64, half_life_days: f64, floor: f64) -> f64 {
    if timestamp <= 0 || now_secs <= timestamp {
        return 1.0;
    }
    let dt = (now_secs - timestamp) as f64;
    let half_life = half_life_days * 86400.0;
    let lambda = std::f64::consts::LN_2 / half_life;
    (-lambda * dt).exp().max(floor)
}

/// 分项亲和度（`affinity_boost` 与 `affinity_explain` 共用）。
pub(crate) struct AffinityBreakdown {
    cat: f64,
    owner: f64,
    tok: f64,
    /// 命中的关键词（按 `用户词权重 × IDF` 降序，至多 3 个）。
    matched_tokens: Vec<String>,
    cat_penalty: f64,
    known_penalty: f64,
}

impl AffinityBreakdown {
    pub(crate) fn boost(&self) -> f64 {
        3.2 * self.cat + 1.8 * self.owner + 1.8 * self.tok - self.cat_penalty - self.known_penalty
    }
}

/// 推荐理由的最低分项贡献：低于此值的分项不作为理由展示。
const REASON_MIN_CONTRIBUTION: f64 = 0.25;
/// 单个推荐条目最多展示的理由数。
pub const MAX_REASONS: usize = 2;

/// 目录外 GitHub 仓库的可信度系数：`0.7 + 0.3 * (1 - exp(-stars / 50))`。
/// 压低零星空壳仓库，不放大高星头部。
fn uncataloged_repo_credibility(stars: u64) -> f64 {
    0.7 + 0.3 * (1.0 - (-(stars as f64) / 50.0).exp())
}

/// 软饱和归一化：`W(k) = (v_k / max_v) * (1 - exp(-v_k / tau))`
fn normalize_soft_saturated(raw: HashMap<String, f64>, tau: f64) -> HashMap<String, f64> {
    let max_v = raw.values().copied().fold(0.0_f64, f64::max);
    if max_v <= 1e-9 {
        return HashMap::new();
    }
    raw.into_iter()
        .filter_map(|(k, v)| {
            if v <= 1e-9 {
                None
            } else {
                let rel = (v / max_v).clamp(0.0, 1.0);
                let conf = 1.0 - (-v / tau).exp();
                Some((k, (rel * conf).clamp(0.0, 1.0)))
            }
        })
        .collect()
}

/// 按维度融合两个通道：两侧都有值时 `0.65 * local + 0.35 * github`，否则取有值的一侧。
fn fuse_channels(
    local: HashMap<String, f64>,
    github: HashMap<String, f64>,
) -> HashMap<String, f64> {
    if local.is_empty() {
        return github;
    }
    if github.is_empty() {
        return local;
    }
    let mut out: HashMap<String, f64> = HashMap::with_capacity(local.len() + github.len());
    for (k, v) in &local {
        *out.entry(k.clone()).or_insert(0.0) += LOCAL_CHANNEL_SHARE * v;
    }
    for (k, v) in &github {
        *out.entry(k.clone()).or_insert(0.0) += GITHUB_CHANNEL_SHARE * v;
    }
    out
}

/// 从文本中提取画像词元（中英双语，见 `text::extract_tokens`）。
pub fn extract_affinity_tokens(text: &str) -> Vec<String> {
    text::extract_tokens(text)
}

/// 将目录外仓库按 `language`、`description` 与 `full_name` 映射到标准分类
/// （词边界匹配，见 `text::infer_categories`）。
pub fn infer_categories_from_repo(
    language: &str,
    description: &str,
    full_name: &str,
) -> Vec<(&'static str, f64)> {
    text::infer_categories(language, description, full_name)
}

/// 单个信号通道（本地应用信息或 GitHub 用户信息）的原始累加器。
#[derive(Default)]
struct ChannelAcc {
    raw_cat: HashMap<String, f64>,
    raw_owner: HashMap<String, f64>,
    raw_tokens: HashMap<String, f64>,
}

impl ChannelAcc {
    fn add_category(&mut self, cat: &str, w: f64) {
        let key = cat.trim().to_lowercase();
        if !key.is_empty() && w > 0.0 {
            *self.raw_cat.entry(key).or_insert(0.0) += w;
        }
    }

    fn add_owner(&mut self, owner: &str, w: f64) {
        let key = owner.trim().to_lowercase();
        if !key.is_empty() && w > 0.0 {
            *self.raw_owner.entry(key).or_insert(0.0) += w;
        }
    }

    /// 词元权重乘以目录 IDF，泛化词贡献被压低。
    fn add_token_list(&mut self, tokens: Vec<String>, w: f64, idf: &CatalogIdf) {
        for tok in tokens {
            let tw = w * idf.weight(&tok);
            *self.raw_tokens.entry(tok).or_insert(0.0) += tw;
        }
    }

    fn add_tokens(&mut self, text: &str, w: f64, idf: &CatalogIdf) {
        self.add_token_list(extract_affinity_tokens(text), w, idf);
    }

    fn add_catalog_item(&mut self, item: &CatalogItem, w: f64, idf: &CatalogIdf) {
        self.add_category(&item.category, w);
        self.add_owner(&item.owner, w);
        self.add_token_list(text::extract_catalog_item_tokens(item), w, idf);
    }

    /// 未命中目录的本地应用：优先用 `app_details` 概要，否则只凭 `owner/repo`。
    fn add_uncataloged_app(
        &mut self,
        id_lower: &str,
        brief: Option<&UncatalogedSignalBrief>,
        w: f64,
        idf: &CatalogIdf,
    ) {
        let (owner_part, repo_part) = id_lower.split_once('/').unwrap_or(("", id_lower));
        match brief {
            Some(b) => {
                let text = text::app_text(
                    &b.name,
                    &b.repo,
                    &b.description,
                    b.description_en.as_deref(),
                    &[],
                );
                let cat = b.category.trim().to_lowercase();
                if text::is_standard_category(&cat) {
                    self.add_category(&cat, w);
                } else {
                    for (c, conf) in infer_categories_from_repo("", &text, id_lower) {
                        self.add_category(c, w * conf);
                    }
                }
                let owner = if b.owner.trim().is_empty() {
                    owner_part
                } else {
                    b.owner.as_str()
                };
                self.add_owner(owner, w);
                self.add_tokens(&text, w, idf);
            }
            None => {
                for (c, conf) in infer_categories_from_repo("", "", id_lower) {
                    self.add_category(c, w * conf);
                }
                self.add_owner(owner_part, w);
                self.add_tokens(repo_part, w, idf);
            }
        }
    }

    fn normalize(self) -> ChannelWeights {
        ChannelWeights {
            category: normalize_soft_saturated(self.raw_cat, CAT_TAU),
            owner: normalize_soft_saturated(self.raw_owner, OWNER_TAU),
            token: normalize_soft_saturated(self.raw_tokens, TOKEN_TAU),
        }
    }
}

/// 一个通道归一化后的分类、作者、词元权重（均在 `[0, 1]`）。
struct ChannelWeights {
    category: HashMap<String, f64>,
    owner: HashMap<String, f64>,
    token: HashMap<String, f64>,
}

impl ChannelWeights {
    /// 按维度融合本地与 GitHub 两个通道（见 `fuse_channels`）。
    fn fuse(local: Self, github: Self) -> Self {
        Self {
            category: fuse_channels(local.category, github.category),
            owner: fuse_channels(local.owner, github.owner),
            token: fuse_channels(local.token, github.token),
        }
    }
}

/// 跨通道共享的画像状态：已知集合、信号计数与推荐种子。
#[derive(Default)]
struct ProfileAcc {
    local: ChannelAcc,
    github: ChannelAcc,
    known_ids: HashSet<String>,
    signal_count: usize,
    seeds: HashMap<String, SeedRef>,
}

impl ProfileAcc {
    fn add_seed(&mut self, item: &CatalogItem, relation: SeedRelation, strength: f64) {
        let id = item.id.to_lowercase();
        let replace = self
            .seeds
            .get(&id)
            .map(|s| strength > s.strength)
            .unwrap_or(true);
        if replace {
            self.seeds.insert(
                id.clone(),
                SeedRef {
                    id,
                    relation,
                    strength,
                    category: item.category.trim().to_lowercase(),
                },
            );
        }
    }
}

impl UserAffinityProfile {
    /// 从本地信号快照与当前收录库实时聚合用户亲和度画像（全部信号源）。
    pub fn from_signals(raw: &RawAffinitySignals, catalog: &[CatalogItem], now_secs: i64) -> Self {
        Self::from_signals_with_sources(raw, catalog, now_secs, AffinitySources::ALL)
    }

    /// 按 `sources` 开关聚合用户亲和度画像；已安装/显式关系与负反馈始终加载以排除已知与屏蔽项。
    pub fn from_signals_with_sources(
        raw: &RawAffinitySignals,
        catalog: &[CatalogItem],
        now_secs: i64,
        sources: AffinitySources,
    ) -> Self {
        Self::from_catalog(raw, &SliceCatalog::new(catalog), now_secs, sources)
    }

    /// 与 `from_signals_with_sources` 同一算法，目录经只读视图按需点查，
    /// IDF 与别名直接复用视图提供的共享实例。
    pub fn from_catalog<C: AffinityCatalog + ?Sized>(
        raw: &RawAffinitySignals,
        catalog: &C,
        now_secs: i64,
        sources: AffinitySources,
    ) -> Self {
        let empty_pairs: Vec<(String, i64)> = Vec::new();
        let empty_repo: Vec<UserRepoSignal> = Vec::new();
        let (favorites, watched, installed, views, searches) = if sources.local {
            (
                &raw.favorites,
                &raw.watched,
                &raw.installed,
                &raw.views,
                &raw.searches,
            )
        } else {
            (
                &empty_pairs,
                &empty_pairs,
                &empty_pairs,
                &empty_pairs,
                &empty_pairs,
            )
        };
        let (repo_signals, user_stars) = if sources.github {
            (&raw.repo_signals, &raw.user_stars)
        } else {
            (&empty_repo, &empty_pairs)
        };

        let idf = catalog.idf();
        let aliases = catalog.aliases();

        let lower_ids = |pairs: &[(String, i64)]| -> Vec<String> {
            pairs
                .iter()
                .map(|(id, _)| id.trim().to_lowercase())
                .filter(|id| !id.is_empty())
                .collect()
        };
        let installed_ids: HashSet<String> = lower_ids(&raw.installed).into_iter().collect();
        let explicit_local_ids: HashSet<String> = lower_ids(&raw.favorites)
            .into_iter()
            .chain(lower_ids(&raw.watched))
            .chain(installed_ids.iter().cloned())
            .collect();

        let mut acc = ProfileAcc::default();

        // 1. 本地显式关系：收藏 4.0、关注 3.5、已安装 3.2，30 天半衰期
        let explicit = [
            (favorites, 4.0, SeedRelation::Favorite),
            (watched, 3.5, SeedRelation::Watched),
            (installed, 3.2, SeedRelation::Installed),
        ];
        for (pairs, base_w, relation) in explicit {
            for (app_id, ts) in pairs {
                let id_lower = app_id.trim().to_lowercase();
                if id_lower.is_empty() {
                    continue;
                }
                let decay = time_decay(*ts, now_secs);
                let w = base_w * decay;
                acc.known_ids.insert(id_lower.clone());
                acc.signal_count += 1;
                if let Some(item) = catalog.item(&id_lower) {
                    acc.local.add_catalog_item(item, w, &idf);
                    acc.add_seed(item, relation, w);
                } else {
                    let brief = raw.uncataloged_briefs.get(&id_lower);
                    acc.local.add_uncataloged_app(&id_lower, brief, w, &idf);
                }
            }
        }

        // 2. 浏览历史：同应用去抖合并后按时间衰减求有效次数，再做 log2(1 + c_eff)
        // 加权并封顶（<= 2.1）；不计入已知，按去重应用数计入 signal_count。
        let mut views_by_app: HashMap<String, Vec<i64>> = HashMap::new();
        for (app_id, ts) in views {
            let id_lower = app_id.trim().to_lowercase();
            if !id_lower.is_empty() {
                views_by_app.entry(id_lower).or_default().push(*ts);
            }
        }
        let mut view_ids: Vec<&String> = views_by_app.keys().collect();
        view_ids.sort();
        for id_lower in view_ids {
            let w = compute_effective_view_weight(&views_by_app[id_lower], now_secs);
            if w <= 1e-9 {
                continue;
            }
            acc.signal_count += 1;
            match catalog.item(id_lower) {
                Some(item) => acc.local.add_catalog_item(item, w, &idf),
                None => {
                    let brief = raw.uncataloged_briefs.get(id_lower);
                    acc.local.add_uncataloged_app(id_lower, brief, w, &idf);
                }
            }
        }

        // 3. 搜索词：基准权重 0.4，7 天半衰期，只进关键词词袋
        for (query, ts) in searches {
            if extract_affinity_tokens(query).is_empty() {
                continue;
            }
            acc.signal_count += 1;
            let w = 0.4 * time_decay_with(*ts, now_secs, SHORT_DECAY_HALF_LIFE_DAYS, 0.0);
            acc.local.add_tokens(query, w, &idf);
        }

        // 4. GitHub 仓库信号：forked 3.8、starred 3.0、owned 2.4
        let mut starred_in_repo_signals: HashSet<String> = HashSet::new();
        for sig in repo_signals {
            let full_lower = sig.full_name.trim().to_lowercase();
            if full_lower.is_empty() {
                continue;
            }
            let rel_kind = sig.relation_kind();
            let base_w = match rel_kind {
                Some(RepoRelation::Forked) => 3.8,
                Some(RepoRelation::Starred) => {
                    starred_in_repo_signals.insert(full_lower.clone());
                    3.0
                }
                Some(RepoRelation::Owned) => 2.4,
                None => 2.0,
            };
            let decay = time_decay(sig.updated_at, now_secs);
            acc.signal_count += 1;

            // 精确匹配目录；Fork 仓库 (<user>/<repo>) 额外按 <repo> 反查上游条目
            let matched_cat_item: Option<&CatalogItem> = catalog.item(&full_lower).or_else(|| {
                if rel_kind == Some(RepoRelation::Forked) {
                    let (_, repo_part) = full_lower.split_once('/')?;
                    catalog.top_by_repo_name(repo_part)
                } else {
                    None
                }
            });

            if let Some(item) = matched_cat_item {
                let w = base_w * decay;
                acc.known_ids.insert(item.id.to_lowercase());
                acc.github.add_catalog_item(item, w, &idf);
                let relation = match rel_kind {
                    Some(RepoRelation::Forked) => Some(SeedRelation::Forked),
                    Some(RepoRelation::Starred) => Some(SeedRelation::Starred),
                    Some(RepoRelation::Owned) => Some(SeedRelation::Owned),
                    None => None,
                };
                if let Some(relation) = relation {
                    acc.add_seed(item, relation, w);
                }
            } else {
                let w = base_w * decay * uncataloged_repo_credibility(sig.stars);
                for (cat, conf) in
                    infer_categories_from_repo(&sig.language, &sig.description, &full_lower)
                {
                    acc.github.add_category(cat, w * conf);
                }
                let (owner, repo_part) = full_lower.split_once('/').unwrap_or(("", &full_lower));
                if rel_kind == Some(RepoRelation::Starred) {
                    acc.github.add_owner(owner, w * 0.6);
                }
                acc.github.add_tokens(
                    &format!("{} {}", repo_part, sig.description),
                    w * 0.85,
                    &idf,
                );
            }
        }

        // 5. 应用内 Star 表：补充未在 repo_signals 出现的星标记录，基准权重 3.0
        for (full_name, ts) in user_stars {
            let full_lower = full_name.trim().to_lowercase();
            if full_lower.is_empty() || starred_in_repo_signals.contains(&full_lower) {
                continue;
            }
            let w = 3.0 * time_decay(*ts, now_secs);
            acc.known_ids.insert(full_lower.clone());
            if let Some(item) = catalog.item(&full_lower) {
                acc.signal_count += 1;
                acc.github.add_catalog_item(item, w, &idf);
                acc.add_seed(item, SeedRelation::Starred, w);
            } else if let Some((owner, repo)) = full_lower.split_once('/') {
                acc.signal_count += 1;
                acc.github.add_owner(owner, w * 0.6);
                acc.github.add_tokens(repo, w * 0.7, &idf);
            }
        }

        // 6. 兴趣种子：显式分类先验，不衰减
        let interest_cats: Vec<String> = raw
            .interest_seeds
            .iter()
            .map(|c| c.trim().to_lowercase())
            .filter(|c| !c.is_empty())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        acc.signal_count += interest_cats.len();

        let mut dismissed_app_ids: HashSet<String> = HashSet::new();
        let mut dismissed_categories: HashSet<String> = HashSet::new();
        for fb in &raw.feedback {
            let key = fb.target.trim().to_lowercase();
            match fb.scope {
                FeedbackScope::App => dismissed_app_ids.insert(key),
                FeedbackScope::Category => dismissed_categories.insert(key),
            };
        }

        if acc.signal_count == 0 {
            return Self {
                installed_ids,
                explicit_local_ids,
                dismissed_app_ids,
                dismissed_categories,
                known_ids: acc.known_ids,
                idf,
                aliases,
                ..Self::default()
            };
        }

        let ChannelWeights {
            category: mut category_weights,
            owner: owner_weights,
            token: token_weights,
        } = ChannelWeights::fuse(acc.local.normalize(), acc.github.normalize());

        for cat in interest_cats {
            let w = category_weights.entry(cat).or_insert(0.0);
            *w = w
                .max(INTEREST_SEED_FLOOR)
                .max(1.0 - (1.0 - *w) * 0.4)
                .min(1.0);
        }
        for cat in &dismissed_categories {
            if let Some(w) = category_weights.get_mut(cat) {
                *w *= 0.5;
            }
        }

        let has_signals =
            !category_weights.is_empty() || !owner_weights.is_empty() || !token_weights.is_empty();

        let mut seeds: Vec<SeedRef> = acc.seeds.into_values().collect();
        seeds.sort_by(|a, b| {
            b.strength
                .partial_cmp(&a.strength)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });

        Self {
            has_signals,
            category_weights,
            owner_weights,
            token_weights,
            known_ids: acc.known_ids,
            signal_count: acc.signal_count,
            installed_ids,
            explicit_local_ids,
            dismissed_app_ids,
            dismissed_categories,
            seeds,
            idf,
            aliases,
        }
    }

    /// 近期最强的推荐种子，分类互不相同。
    pub fn top_seeds(&self, limit: usize) -> Vec<SeedRef> {
        let mut used: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        for seed in &self.seeds {
            if out.len() >= limit {
                break;
            }
            if seed.category.is_empty() || !used.insert(seed.category.as_str()) {
                continue;
            }
            out.push(seed.clone());
        }
        out
    }

    /// 计算候选应用相对于当前用户画像的动态亲和度增益：
    /// `3.2 * P_cat + 1.8 * P_owner + 1.8 * P_tok - 1.5 * I(少推这类) - 1.2 * I(已知)`
    pub fn affinity_boost(&self, app: &AppSummary) -> f64 {
        if !self.has_signals {
            return 0.0;
        }
        self.breakdown(app).boost()
    }

    /// 推荐理由：取 `affinity_boost` 中贡献最大的分类 / 作者 / 关键词分项（贡献低于 0.25 的不出），
    /// 至多 `MAX_REASONS` 条。
    pub fn affinity_explain(&self, app: &AppSummary) -> Vec<Reason> {
        if !self.has_signals {
            return Vec::new();
        }
        let cat = app.core.category.trim().to_lowercase();
        let b = self.breakdown_with_keys(app, &app.core.id.to_lowercase(), &cat);
        self.explain_breakdown(app, &cat, &b)
    }

    pub(crate) fn explain_breakdown(
        &self,
        app: &AppSummary,
        category: &str,
        b: &AffinityBreakdown,
    ) -> Vec<Reason> {
        let mut parts: Vec<(f64, Reason)> = Vec::with_capacity(3);
        if 3.2 * b.cat >= REASON_MIN_CONTRIBUTION {
            parts.push((
                3.2 * b.cat,
                Reason::Category {
                    category: category.to_string(),
                },
            ));
        }
        if 1.8 * b.owner >= REASON_MIN_CONTRIBUTION {
            parts.push((
                1.8 * b.owner,
                Reason::Owner {
                    owner: app.core.owner.trim().to_string(),
                },
            ));
        }
        // 画像只有词袋信号（如仅有搜索历史）时，命中的关键词是唯一可解释来源，不受贡献门槛限制
        let tok_is_sole_source =
            self.category_weights.is_empty() && self.owner_weights.is_empty() && b.tok > 0.0;
        if (1.8 * b.tok >= REASON_MIN_CONTRIBUTION || tok_is_sole_source)
            && !b.matched_tokens.is_empty()
        {
            parts.push((
                1.8 * b.tok,
                Reason::Keywords {
                    tokens: b.matched_tokens.clone(),
                },
            ));
        }
        // 稳定排序：同贡献时保持分类 → 作者 → 关键词的固定顺序
        parts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        parts
            .into_iter()
            .take(MAX_REASONS)
            .map(|(_, r)| r)
            .collect()
    }

    fn breakdown(&self, app: &AppSummary) -> AffinityBreakdown {
        self.breakdown_with_keys(
            app,
            &app.core.id.to_lowercase(),
            &app.core.category.trim().to_lowercase(),
        )
    }

    pub(crate) fn breakdown_with_keys(
        &self,
        app: &AppSummary,
        id: &str,
        cat_key: &str,
    ) -> AffinityBreakdown {
        let is_known = self.known_ids.contains(id);
        let cat_score = self.category_weights.get(cat_key).copied().unwrap_or(0.0);

        let owner_key = app.core.owner.trim().to_lowercase();
        // 开发者权重用于发掘同一开发者的其他未收藏作品；已收藏/已关注条目自身不重复享受同作者自激励
        let owner_score = if is_known {
            0.0
        } else {
            self.owner_weights.get(&owner_key).copied().unwrap_or(0.0)
        };

        // 候选文本不含别名（spec §3.3：name + repo + 中英简介）
        let mut matched: Vec<(String, f64)> = text::extract_summary_tokens(app, &[])
            .into_iter()
            .filter_map(|t| {
                let w = self.token_weights.get(&t).copied()? * self.idf.weight(&t);
                (w > 1e-9).then_some((t, w))
            })
            .collect();
        matched.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        matched.truncate(TOKEN_RANK_COEFFS.len());
        // 固定系数加权：多命中一个偏好词只会加分，分数随命中集合单调不减
        let raw_tok_score = matched
            .iter()
            .zip(TOKEN_RANK_COEFFS)
            .map(|((_, s), c)| s * c)
            .sum::<f64>()
            .clamp(0.0, 1.0);
        let matched_tokens: Vec<String> = matched.into_iter().map(|(t, _)| t).collect();
        let tok_score = if is_known {
            raw_tok_score * 0.4
        } else {
            raw_tok_score
        };

        AffinityBreakdown {
            cat: cat_score,
            owner: owner_score,
            tok: tok_score,
            matched_tokens,
            cat_penalty: if self.dismissed_categories.contains(cat_key) {
                DISMISSED_CATEGORY_PENALTY
            } else {
                0.0
            },
            known_penalty: if is_known { KNOWN_PENALTY } else { 0.0 },
        }
    }

    /// 返回按归一化权重降序排列的 Top N 偏好分类。
    pub fn top_categories(&self, limit: usize) -> Vec<(String, f64)> {
        let mut list: Vec<(String, f64)> = self
            .category_weights
            .iter()
            .map(|(k, v)| (k.clone(), (*v * 100.0).round() / 100.0))
            .collect();
        list.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        list.truncate(limit);
        list
    }

    /// 以画像构建时的目录 IDF 与别名计算种子相似度。
    pub fn seed_similarity(&self, seed: &AppSummary, candidate: &AppSummary) -> f64 {
        seed_similarity_with_idf(seed, candidate, Some(&*self.idf), Some(&*self.aliases))
    }

    /// 种子相似度使用的词元（见 [`SimilarityTokens`]）；同一应用参与多次比较时
    /// 由调用方预提取一次，再交给 `seed_similarity_with_tokens`。
    pub fn similarity_tokens(&self, app: &AppSummary) -> SimilarityTokens {
        similarity_tokens(app, Some(&*self.aliases))
    }

    /// 以预提取词元计算种子相似度，结果与 `seed_similarity` 逐位一致。
    pub fn seed_similarity_with_tokens(
        &self,
        seed: &SimilarityTokens,
        candidate: &SimilarityTokens,
    ) -> f64 {
        similarity_from_tokens(seed, candidate, &self.idf)
    }

    /// `because_you` 条目的单条理由：优先画像给出的作者 / 关键词理由，其次种子与候选
    /// 共同的高 IDF 词元，都没有时回退到分类。
    pub fn seed_shelf_reason(&self, seed: &AppSummary, candidate: &AppSummary) -> Reason {
        if let Some(r) = self
            .affinity_explain(candidate)
            .into_iter()
            .find(|r| matches!(r, Reason::Owner { .. } | Reason::Keywords { .. }))
        {
            return r;
        }
        self.shared_seed_reason(
            &self.similarity_tokens(seed),
            &self.similarity_tokens(candidate),
        )
    }

    pub(crate) fn shared_seed_reason(
        &self,
        seed: &SimilarityTokens,
        candidate: &SimilarityTokens,
    ) -> Reason {
        let shared = shared_high_idf_keywords(seed, candidate, &self.idf);
        if !shared.is_empty() {
            return Reason::Keywords { tokens: shared };
        }
        Reason::Category {
            category: candidate.category.clone(),
        }
    }
}

use super::profile::Reason;
use super::text::{self, CatalogIdf};
use std::collections::{HashMap, HashSet};
use yezi_model::models::AppSummary;

/// 共享关键词作为理由展示时的最低 IDF（整条别名 / 平替短语不受此限）。
const SHARED_TOKEN_MIN_IDF: f64 = 0.5;
/// 理由里最多展示的共享关键词数。
const SHARED_KEYWORDS_MAX: usize = 3;

/// 一个应用参与相似度计算的全部输入（由 [`similarity_tokens`] 提取）。
///
/// - `text`：名称、仓库、别名与中英简介的全文词元。
/// - `cjk_chains`：全文里每段连续汉字的双字词元链（不去重），供理由把双字词元拼回原词。
/// - `keywords`：目录别名与开源平替元数据（人工策展的关键词）的分词结果。
/// - `phrases`：整条别名 / 平替短语（小写、空白折叠），两侧出现同一短语是最强的同赛道证据。
/// - `category` / `owner`：去空白、小写后的分类与作者，用于同分类 / 同作者加分。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimilarityTokens {
    pub text: Vec<String>,
    pub cjk_chains: Vec<Vec<String>>,
    pub keywords: Vec<String>,
    pub phrases: Vec<String>,
    pub category: String,
    pub owner: String,
}

impl SimilarityTokens {
    pub fn same_category(&self, other: &Self) -> bool {
        !self.category.is_empty() && self.category == other.category
    }

    pub fn same_owner(&self, other: &Self) -> bool {
        !self.owner.is_empty() && self.owner == other.owner
    }
}

/// 两侧都有策展关键词时，关键词相关度里别名词元余弦、短语命中与全文余弦的占比。
const RELEVANCE_ALIAS_SHARE: f64 = 0.35;
const RELEVANCE_PHRASE_SHARE: f64 = 0.30;
const RELEVANCE_TEXT_SHARE: f64 = 0.35;
/// 命中几条短语即视为短语命中满分。
const PHRASE_FULL_HITS: f64 = 1.5;
/// 关键词相关度低于该值视为没有同赛道证据：相似度记 0，同分类、同作者不能单独成立。
pub const KEYWORD_RELEVANCE_MIN: f64 = 0.15;
/// 相似度 = 关键词相关度 × 占比 + 同分类 / 同作者加分（仅在关键词相关度达标后叠加）。
const SIM_KEYWORD_SHARE: f64 = 0.80;
pub const SIM_CATEGORY_BONUS: f64 = 0.12;
const SIM_OWNER_BONUS: f64 = 0.08;

fn normalize_phrase(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_cjk_token(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| !c.is_ascii())
}

/// `longer` 是否包含 `shorter`：纯汉字短语按子串匹配；含 ASCII 的短语要求两端不紧邻
/// ASCII 字母数字（`编辑器` ⊂ `vim编辑器`、`editor` ⊂ `code editor`、`rust` ⊂ `rust编辑器`，
/// 但 `go` ⊄ `google`）。
pub fn phrase_contains(longer: &str, shorter: &str) -> bool {
    if shorter.chars().count() < 2 {
        return false;
    }
    if is_cjk_token(shorter) {
        return longer.contains(shorter);
    }
    let bounded = |c: Option<char>| c.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true);
    longer.match_indices(shorter).any(|(i, m)| {
        bounded(longer[..i].chars().next_back()) && bounded(longer[i + m.len()..].chars().next())
    })
}

/// 两侧命中的短语（按 `b` 的顺序）：同一短语，或一侧短语被另一侧短语按词边界包含。
fn shared_phrases<'a>(a: &SimilarityTokens, b: &'a SimilarityTokens) -> Vec<&'a str> {
    b.phrases
        .iter()
        .map(String::as_str)
        .filter(|pb| {
            a.phrases
                .iter()
                .any(|pa| pa == pb || phrase_contains(pa, pb) || phrase_contains(pb, pa))
        })
        .collect()
}

/// 关键词相关度（0–1）：两侧都有策展关键词时
/// `0.35·别名词元余弦 + 0.30·min(1, 短语命中数 / 1.5) + 0.35·全文余弦`，否则退化为全文余弦。
/// 余弦均按目录 IDF 加权。
pub fn keyword_relevance(a: &SimilarityTokens, b: &SimilarityTokens, idf: &CatalogIdf) -> f64 {
    a.prepare(idf).relevance(&b.prepare(idf))
}

pub struct PreparedSimilarity<'a> {
    raw: &'a SimilarityTokens,
    text: text::PreparedTokens<'a>,
    keywords: text::PreparedTokens<'a>,
}

impl SimilarityTokens {
    pub fn prepare<'a>(&'a self, idf: &CatalogIdf) -> PreparedSimilarity<'a> {
        PreparedSimilarity {
            raw: self,
            text: idf.prepare(&self.text),
            keywords: idf.prepare(&self.keywords),
        }
    }
}

impl PreparedSimilarity<'_> {
    fn relevance(&self, other: &Self) -> f64 {
        let text = self.text.cosine(&other.text);
        if self.raw.keywords.is_empty() || other.raw.keywords.is_empty() {
            return text;
        }
        let alias = self.keywords.cosine(&other.keywords);
        let phrase = (shared_phrases(self.raw, other.raw).len() as f64 / PHRASE_FULL_HITS).min(1.0);
        RELEVANCE_ALIAS_SHARE * alias
            + RELEVANCE_PHRASE_SHARE * phrase
            + RELEVANCE_TEXT_SHARE * text
    }

    pub fn score(&self, other: &Self) -> f64 {
        let relevance = self.relevance(other);
        if relevance < KEYWORD_RELEVANCE_MIN {
            return 0.0;
        }
        let mut sim = SIM_KEYWORD_SHARE * relevance;
        if self.raw.same_category(other.raw) {
            sim += SIM_CATEGORY_BONUS;
        }
        if self.raw.same_owner(other.raw) {
            sim += SIM_OWNER_BONUS;
        }
        sim
    }
}

/// 种子与候选的共享关键词（最多 3 个），供推荐理由展示：
/// 先列两侧命中的别名 / 平替短语，再列共享的高 IDF 词元（按 IDF 降序）；
/// 汉字词元按候选全文里的双字链拼回原词（见 [`stitched_shared_cjk_terms`]），
/// 已被所列短语按词边界覆盖的词元不再重复。
pub fn shared_high_idf_keywords(
    seed: &SimilarityTokens,
    candidate: &SimilarityTokens,
    idf: &CatalogIdf,
) -> Vec<String> {
    let mut out: Vec<String> = shared_phrases(seed, candidate)
        .into_iter()
        .take(SHARED_KEYWORDS_MAX)
        .map(str::to_string)
        .collect();
    if out.len() >= SHARED_KEYWORDS_MAX {
        return out;
    }

    let seed_toks: HashSet<&str> = seed.text.iter().map(String::as_str).collect();
    let mut terms: Vec<(String, f64)> = candidate
        .text
        .iter()
        .filter(|t| !is_cjk_token(t) && seed_toks.contains(t.as_str()))
        .map(|t| (t.clone(), idf.weight(t)))
        .collect();
    terms.extend(stitched_shared_cjk_terms(
        &candidate.cjk_chains,
        &seed_toks,
        idf,
    ));
    let covered = |s: &str| out.iter().any(|p| p == s || phrase_contains(p, s));
    let mut ranked: Vec<(String, f64)> = terms
        .into_iter()
        .filter(|(s, w)| *w >= SHARED_TOKEN_MIN_IDF && !covered(s))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    for (s, _) in ranked {
        if out.len() >= SHARED_KEYWORDS_MAX {
            break;
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// 候选双字链里连续命中种子词元的片段拼回原词（`编程`+`程智`+`智能`+`能体` → `编程智能体`），
/// 权重取片段内最高 IDF；被更长片段包含的片段（如别名里单独出现的 `智能`）不再单列。
fn stitched_shared_cjk_terms(
    chains: &[Vec<String>],
    seed_toks: &HashSet<&str>,
    idf: &CatalogIdf,
) -> Vec<(String, f64)> {
    let mut spans: Vec<(String, f64)> = Vec::new();
    let mut push = |span: &mut String, w: &mut f64| {
        if span.is_empty() {
            return;
        }
        let s = std::mem::take(span);
        match spans.iter_mut().find(|(t, _)| *t == s) {
            Some((_, sw)) => *sw = sw.max(*w),
            None => spans.push((s, *w)),
        }
        *w = 0.0;
    };
    for chain in chains {
        let (mut span, mut w) = (String::new(), 0.0_f64);
        for bigram in chain {
            if !seed_toks.contains(bigram.as_str()) {
                push(&mut span, &mut w);
                continue;
            }
            if span.is_empty() {
                span.push_str(bigram);
            } else {
                span.extend(bigram.chars().skip(1));
            }
            w = w.max(idf.weight(bigram));
        }
        push(&mut span, &mut w);
    }
    let longer_exists = |s: &str| {
        spans
            .iter()
            .any(|(o, _)| o.chars().count() > s.chars().count() && o.contains(s))
    };
    spans
        .iter()
        .filter(|(s, _)| !longer_exists(s))
        .cloned()
        .collect()
}

/// 无状态可解释相似理由生成（供详情页 `get_similar_apps` 复用）：
/// 按同作者 → 共享关键词 → 同分类顺序收集理由。
pub fn explain_similarity_reasons(
    seed_tokens: &SimilarityTokens,
    candidate: &AppSummary,
    idf: &CatalogIdf,
    aliases_map: Option<&HashMap<String, Vec<String>>>,
) -> Vec<Reason> {
    let cand_tokens = similarity_tokens(candidate, aliases_map);
    explain_similarity_from_tokens(seed_tokens, candidate, idf, &cand_tokens)
}

pub fn explain_similarity_from_tokens(
    seed_tokens: &SimilarityTokens,
    candidate: &AppSummary,
    idf: &CatalogIdf,
    cand_tokens: &SimilarityTokens,
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    if seed_tokens.same_owner(cand_tokens) {
        reasons.push(Reason::Owner {
            owner: candidate.core.owner.trim().to_string(),
        });
    }
    let kw = shared_high_idf_keywords(seed_tokens, cand_tokens, idf);
    if !kw.is_empty() {
        reasons.push(Reason::Keywords { tokens: kw });
    }
    if seed_tokens.same_category(cand_tokens) {
        reasons.push(Reason::Category {
            category: cand_tokens.category.clone(),
        });
    }
    reasons
}

/// 提取应用的相似度词元：全文取名称、仓库、别名与中英简介；关键词取目录别名与开源平替元数据。
pub fn similarity_tokens(
    app: &AppSummary,
    aliases_map: Option<&HashMap<String, Vec<String>>>,
) -> SimilarityTokens {
    let aliases = aliases_map
        .and_then(|m| m.get(&app.core.id.to_lowercase()))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let curated = || {
        aliases
            .iter()
            .chain(app.core.alternatives.iter())
            .map(String::as_str)
    };
    let mut phrases: Vec<String> = Vec::new();
    for raw in curated() {
        let p = normalize_phrase(raw);
        if p.chars().count() >= 2 && !phrases.contains(&p) {
            phrases.push(p);
        }
    }
    let (text, cjk_chains) = text::summary_tokens_and_chains(app, aliases);
    SimilarityTokens {
        text,
        cjk_chains,
        keywords: text::extract_tokens_from_parts(curated()),
        phrases,
        category: app.core.category.trim().to_lowercase(),
        owner: app.core.owner.trim().to_lowercase(),
    }
}

/// 候选应用与推荐种子的相似度（关键词优先）：
/// 关键词相关度 `r` 低于 `KEYWORD_RELEVANCE_MIN` 时为 0；
/// 否则 `0.80·r + 0.12·I(同分类) + 0.08·I(同作者)`。
/// 不传 `idf` 时所有词等权。
pub fn seed_similarity_with_idf(
    seed: &AppSummary,
    candidate: &AppSummary,
    idf: Option<&CatalogIdf>,
    aliases_map: Option<&HashMap<String, Vec<String>>>,
) -> f64 {
    let default_idf = CatalogIdf::default();
    let idf = idf.unwrap_or(&default_idf);
    similarity_from_tokens(
        &similarity_tokens(seed, aliases_map),
        &similarity_tokens(candidate, aliases_map),
        idf,
    )
}

/// 种子相似度公式本体（见 `seed_similarity_with_idf`），词元由调用方给出。
pub fn similarity_from_tokens(
    seed: &SimilarityTokens,
    candidate: &SimilarityTokens,
    idf: &CatalogIdf,
) -> f64 {
    seed.prepare(idf).score(&candidate.prepare(idf))
}

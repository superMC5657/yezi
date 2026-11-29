/// 启发式搜索匹配打分权重常量
pub const SEARCH_SCORE_EXACT_MATCH: i32 = 100;
pub const SEARCH_SCORE_PREFIX_MATCH: i32 = 60;
pub const SEARCH_SCORE_NAME_CONTAINS: i32 = 40;
pub const SEARCH_SCORE_ALTERNATIVE_MATCH: i32 = 38;
pub const SEARCH_SCORE_ALIAS_CONTAINS: i32 = 35;
pub const SEARCH_SCORE_OWNER_OR_REPO_CONTAINS: i32 = 30;
pub const SEARCH_SCORE_DESCRIPTION_CONTAINS: i32 = 20;

/// 精选货架低星档的质量分抖动半幅（总摆动 2 * HALF）。
pub const FEED_JITTER_HALF: f64 = 0.15;

/// FNV-1a 64 确定性哈希（std 默认 SipHash 随机种子跨进程不稳定，此处必须确定性）。
fn fnv1a64_with_seed(id: &str, seed: u64) -> u64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut h = OFFSET ^ seed;
    for b in id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(PRIME);
    }
    // 最终雪崩强化低位区分度
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    h
}

/// 纯函数：给定 id+seed 的确定性抖动，归一到 [0,1)：同一 (id, seed) 必得同一抖动，换 seed 即换一批。
/// id 统一小写归一后再哈希。
pub fn feed_jitter01(id: &str, seed: u64) -> f64 {
    let lower = id.to_lowercase();
    let h = fnv1a64_with_seed(&lower, seed);
    // 除以 2^64 归一到 [0,1)。
    (h as f64) / 18446744073709551616.0
}

/// 纯函数：星数基线 `ln(stars+1)`（单调性与 stars 一致，取对数压缩头部差距）。
pub fn feed_stars_base(stars: u64) -> f64 {
    ((stars as f64) + 1.0).ln()
}

/// 纯函数：星数 + Fork 双因子质量基线 `ln(stars+1) + 0.25 * ln(forks+1)`。
/// 当 `forks == 0` 时退化为 `feed_stars_base(stars)`。
pub fn feed_stars_forks_base(stars: u64, forks: u64) -> f64 {
    feed_stars_base(stars) + 0.25 * ((forks as f64) + 1.0).ln()
}

/// 纯函数：分页切片（分类页 / 最新入库页分页复用，边界守好）。
/// 返回 (page_items, total, has_more)，has_more = (offset+limit) < total（saturating）。
pub fn paginate_feed<T: Clone>(items: &[T], limit: usize, offset: usize) -> (Vec<T>, usize, bool) {
    let total = items.len();
    if offset >= total {
        return (Vec::new(), total, false);
    }
    let end = offset.saturating_add(limit).min(total);
    let page = items[offset..end].to_vec();
    let has_more = offset.saturating_add(limit) < total;
    (page, total, has_more)
}

/// 纯函数：可选分页切片（本地搜索 `limit/offset=None=全量` 语义 SSOT）。
/// None=全量，Some 切 slice，越界守好。
pub fn paginate_optional<T: Clone>(
    items: Vec<T>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Vec<T> {
    match (limit, offset) {
        (None, None) => items,
        _ => {
            let off = offset.unwrap_or(0);
            if off >= items.len() {
                return Vec::new();
            }
            let end = match limit {
                Some(l) => off.saturating_add(l).min(items.len()),
                None => items.len(),
            };
            items[off..end].to_vec()
        }
    }
}

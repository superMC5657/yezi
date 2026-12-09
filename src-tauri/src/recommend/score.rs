//! 推荐质量基线与确定性访问种子抖动。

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
fn feed_stars_base(stars: u64) -> f64 {
    ((stars as f64) + 1.0).ln()
}

/// 纯函数：星数 + Fork 双因子质量基线 `ln(stars+1) + 0.25 * ln(forks+1)`。
/// 当 `forks == 0` 时退化为 `feed_stars_base(stars)`。
pub fn feed_stars_forks_base(stars: u64, forks: u64) -> f64 {
    feed_stars_base(stars) + 0.25 * ((forks as f64) + 1.0).ln()
}

//! `FeaturedView` 的纯数据类型与无副作用辅助函数。

use super::*;

pub(super) const ALLOWED_IDS_DEBOUNCE_MS: u64 = 250;

pub(super) static SEED_COUNTER: AtomicU32 = AtomicU32::new(1);

/// 生成 32 位精选访问种子（同一次访问内保持确定性稳定，下次进入或「换一批」轮换）。
pub fn next_visit_seed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() & 0xFFFF_FFFF) as u32)
        .unwrap_or(0x9E37_79B9);
    let seq = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ seq.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// 在上一批种子的基础上生成一个必然不同的新 32 位种子。
pub fn rotate_visit_seed(prev: u32) -> u32 {
    let candidate = next_visit_seed();
    if candidate == prev {
        prev.wrapping_add(1)
    } else {
        candidate
    }
}

pub(super) type ShelfHeaderAction = (String, Option<String>);
pub(super) type ShelfHeaderTuple = (YeziIcon, String, Option<String>, Option<ShelfHeaderAction>);

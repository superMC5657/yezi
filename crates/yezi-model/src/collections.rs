//! 轻量有界集合辅助函数（纯函数，零 IO）。

use std::collections::HashMap;
use std::hash::Hash;

/// 从带序戳的有界映射表中驱逐序戳最小（最早写入或最久未用）的一条记录。
pub fn evict_oldest_by_order<K, V, O>(map: &mut HashMap<K, (V, O)>)
where
    K: Eq + Hash + Clone,
    O: Ord + Copy,
{
    let oldest = map
        .iter()
        .min_by_key(|(_, (_, order))| *order)
        .map(|(k, _)| k.clone());
    if let Some(k) = oldest {
        map.remove(&k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evict_oldest_removes_smallest_order_entry() {
        let mut map = HashMap::new();
        map.insert("a", (1, 10u64));
        map.insert("b", (2, 3u64));
        map.insert("c", (3, 7u64));
        evict_oldest_by_order(&mut map);
        assert!(!map.contains_key("b"));
        assert_eq!(map.len(), 2);
    }
}

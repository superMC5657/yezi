//! `StarredFeed` 的纯数据类型与无副作用辅助函数。

use super::*;
/// 生成供底部提示与列表展示的已过滤 Star 数量（严格等于平台筛选后的可见卡片数）。
pub fn starred_footer_count(filtered_rows: &[AppSummary]) -> usize {
    filtered_rows.len()
}

/// 「一键收藏」候选：已收录且尚未收藏的可见行 ID（按规范键去重）。
pub fn favoritable_cataloged_ids(
    filtered_rows: &[AppSummary],
    favorite_ids: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    filtered_rows
        .iter()
        .filter(|r| r.core.is_cataloged == Some(true))
        .map(|r| canonical_lookup_id(&r.core.id))
        .filter(|k| !k.is_empty() && !favorite_ids.contains(k) && seen.insert(k.clone()))
        .collect()
}

/// 滚底续拉仅在星标视图的「Star 同步」签前台时触发（收藏/关注签不发起在线分页，ADR-0019）。
pub fn near_bottom_triggers_starred_paging(view: ViewType, starred_tab_active: bool) -> bool {
    view == ViewType::Favorites && starred_tab_active
}

/// L2 快照恢复时每页的 `has_more`：非末页恒为 `true`，末页沿用信封 `has_more`。
pub fn l2_page_has_more(page: u32, max_page: u32, envelope_has_more: bool) -> bool {
    page < max_page || envelope_has_more
}

pub fn append_unique_starred_rows(
    existing: &[AppSummary],
    incoming: &[AppSummary],
) -> Vec<AppSummary> {
    let mut seen: HashSet<String> = existing
        .iter()
        .map(|r| canonical_lookup_id(&r.core.id))
        .filter(|k| !k.is_empty())
        .collect();
    let mut out = existing.to_vec();
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if !key.is_empty() && seen.insert(key) {
            out.push(row.clone());
        }
    }
    out
}

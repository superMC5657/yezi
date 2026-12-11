/// 启发式搜索匹配打分权重常量
pub const SEARCH_SCORE_EXACT_MATCH: i32 = 100;
pub const SEARCH_SCORE_PREFIX_MATCH: i32 = 60;
pub const SEARCH_SCORE_NAME_CONTAINS: i32 = 40;
pub const SEARCH_SCORE_ALTERNATIVE_MATCH: i32 = 38;
pub const SEARCH_SCORE_ALIAS_CONTAINS: i32 = 35;
pub const SEARCH_SCORE_OWNER_OR_REPO_CONTAINS: i32 = 30;
pub const SEARCH_SCORE_DESCRIPTION_CONTAINS: i32 = 20;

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

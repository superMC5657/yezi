//! `CategoriesView` 的纯数据类型与无副作用辅助函数。

use super::*;

pub const CATEGORY_APPS_PER_PAGE: u32 = 20;
#[cfg(test)]
pub(super) const PREVIEW_APPS_PER_CATEGORY: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct CategoryMeta {
    pub id: &'static str,
    pub icon: YeziIcon,
    pub name_key: &'static str,
    pub desc_key: &'static str,
}

/// 官方 10 大功能分类（与 `CONTEXT.md` 对齐）。
pub const CATEGORY_DEFINITIONS: [CategoryMeta; 10] = [
    CategoryMeta {
        id: "dev",
        icon: YeziIcon::Code2,
        name_key: "categories.cat_dev_name",
        desc_key: "categories.cat_dev_desc",
    },
    CategoryMeta {
        id: "media",
        icon: YeziIcon::Music,
        name_key: "categories.cat_media_name",
        desc_key: "categories.cat_media_desc",
    },
    CategoryMeta {
        id: "office",
        icon: YeziIcon::FileText,
        name_key: "categories.cat_office_name",
        desc_key: "categories.cat_office_desc",
    },
    CategoryMeta {
        id: "security",
        icon: YeziIcon::ShieldCheck,
        name_key: "categories.cat_security_name",
        desc_key: "categories.cat_security_desc",
    },
    CategoryMeta {
        id: "graphics",
        icon: YeziIcon::Palette,
        name_key: "categories.cat_graphics_name",
        desc_key: "categories.cat_graphics_desc",
    },
    CategoryMeta {
        id: "network",
        icon: YeziIcon::Network,
        name_key: "categories.cat_network_name",
        desc_key: "categories.cat_network_desc",
    },
    CategoryMeta {
        id: "system",
        icon: YeziIcon::Cpu,
        name_key: "categories.cat_system_name",
        desc_key: "categories.cat_system_desc",
    },
    CategoryMeta {
        id: "reading",
        icon: YeziIcon::BookOpen,
        name_key: "categories.cat_reading_name",
        desc_key: "categories.cat_reading_desc",
    },
    CategoryMeta {
        id: "ops",
        icon: YeziIcon::Terminal,
        name_key: "categories.cat_ops_name",
        desc_key: "categories.cat_ops_desc",
    },
    CategoryMeta {
        id: "games",
        icon: YeziIcon::Gamepad2,
        name_key: "categories.cat_games_name",
        desc_key: "categories.cat_games_desc",
    },
];

pub(super) const CATEGORY_KEYS: [&str; CATEGORY_DEFINITIONS.len()] = {
    let mut keys = [""; CATEGORY_DEFINITIONS.len()];
    let mut index = 0;
    while index < keys.len() {
        keys[index] = CATEGORY_DEFINITIONS[index].id;
        index += 1;
    }
    keys
};

pub fn match_category(app: &AppSummary, category: &str) -> bool {
    let c = category.trim().to_ascii_lowercase();
    app.core.category.trim().to_ascii_lowercase() == c
        || app.core.category_name.trim().to_ascii_lowercase() == c
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub struct CategoryStat {
    pub meta: CategoryMeta,
    pub count: usize,
    pub preview_apps: Vec<AppSummary>,
}

#[cfg(test)]
pub fn compute_category_stats(filtered_apps: &[AppSummary]) -> (Vec<CategoryStat>, usize, usize) {
    let mut max_count = 0usize;
    let mut total_count = 0usize;
    let entries = CATEGORY_DEFINITIONS
        .iter()
        .map(|&meta| {
            let mut matched: Vec<AppSummary> = filtered_apps
                .iter()
                .filter(|a| match_category(a, meta.id))
                .cloned()
                .collect();
            let count = matched.len();
            total_count += count;
            if count > max_count {
                max_count = count;
            }
            matched.sort_by(|a, b| {
                b.core
                    .stars
                    .cmp(&a.core.stars)
                    .then_with(|| a.core.id.cmp(&b.core.id))
            });
            matched.truncate(PREVIEW_APPS_PER_CATEGORY);
            CategoryStat {
                meta,
                count,
                preview_apps: matched,
            }
        })
        .collect();
    (entries, max_count, total_count)
}

/// 大厅 Bento 行切分：每行 `cols` 张，余数（`n % cols`）放在首行加宽展示，避免末行留空槽。
/// 4 列 × 10 张 → `[2, 4, 4]`（对应 12 栅格中 6+6 / 3+3+3+3 跨度）。
pub fn bento_row_sizes(n: usize, cols: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let cols = cols.max(1);
    let rem = n % cols;
    let mut rows = Vec::with_capacity(n.div_ceil(cols));
    if rem > 0 {
        rows.push(rem);
    }
    rows.extend(std::iter::repeat_n(cols, n / cols));
    rows
}

//! 精选页推荐理由格式化与种子名称解析（对标 `FeaturedView/reasons.ts`）。

use crate::components::localized_category_label;
use crate::i18n::{t, t_args, Locale};
use std::collections::HashMap;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::github::affinity::{Reason, SeedRelation};
use yezi_core::models::AppSummary;

/// 种子应用展示名：命中目录取应用名称，否则取仓库名或原始 ID。
pub fn seed_display_name(seed_id: &str, apps_by_id: &HashMap<String, AppSummary>) -> String {
    let key = canonical_lookup_id(seed_id);
    if let Some(hit) = apps_by_id.get(&key) {
        if !hit.core.name.trim().is_empty() {
            return hit.core.name.clone();
        }
    }
    seed_id
        .split('/')
        .next_back()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(seed_id)
        .to_string()
}

/// 格式化「因为你 收藏/安装/关注/Star/Fork/拥有 了 Y」短语。
pub fn seed_phrase(locale: Locale, relation: SeedRelation, name: &str) -> String {
    let key = match relation {
        SeedRelation::Favorite => "featured.reason.seed_favorite",
        SeedRelation::Installed => "featured.reason.seed_installed",
        SeedRelation::Watched => "featured.reason.seed_watched",
        SeedRelation::Starred => "featured.reason.seed_starred",
        SeedRelation::Forked => "featured.reason.seed_forked",
        SeedRelation::Owned => "featured.reason.seed_owned",
    };
    t_args(locale, key, &[("name", name)])
}

/// 翻译功能分类名称。
pub fn category_name(locale: Locale, category: &str) -> String {
    localized_category_label(category, category, locale)
}

/// 将单条后端 `Reason` 格式化为简洁单色注脚；`Fresh` 仅携带日期，不在卡片上展示。
pub fn format_reason(
    locale: Locale,
    reason: &Reason,
    apps_by_id: &HashMap<String, AppSummary>,
) -> String {
    match reason {
        Reason::Seed { seed_id, relation } => {
            let name = seed_display_name(seed_id, apps_by_id);
            seed_phrase(locale, *relation, &name)
        }
        Reason::Category { category } => {
            let cat = category_name(locale, category);
            t_args(locale, "featured.reason.category", &[("category", &cat)])
        }
        Reason::Owner { owner } => t_args(
            locale,
            "featured.reason.owner",
            &[("owner", owner.as_str())],
        ),
        Reason::Keywords { tokens } => {
            let joined = tokens.join(" / ");
            if joined.trim().is_empty() {
                String::new()
            } else {
                t_args(locale, "featured.reason.keywords", &[("tokens", &joined)])
            }
        }
        Reason::Explore { category } => {
            let cat = category_name(locale, category);
            t_args(locale, "featured.reason.explore", &[("category", &cat)])
        }
        Reason::Fresh { .. } => String::new(),
    }
}

/// 将多条理由以「 · 」拼接，全部为空则返回 `None`。
pub fn format_reasons(
    locale: Locale,
    reasons: &[Reason],
    apps_by_id: &HashMap<String, AppSummary>,
) -> Option<String> {
    if reasons.is_empty() {
        return None;
    }
    let parts: Vec<String> = reasons
        .iter()
        .map(|r| format_reason(locale, r, apps_by_id))
        .filter(|s| !s.trim().is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// 返回本地化后的“未填写”或占位说明兜底文本。
pub fn fallback_no_desc(locale: Locale) -> &'static str {
    t(locale, "trends.no_desc")
}

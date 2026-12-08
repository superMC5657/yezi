//! `RulesManagerModal` 的纯数据类型与无副作用辅助函数。

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RulesTab {
    #[default]
    All,
    Skipped,
    Frozen,
    Hidden,
    Watch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ManualRuleType {
    #[default]
    Frozen,
    Hidden,
    Skip,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulesTabCounts {
    pub all: usize,
    pub skipped: usize,
    pub frozen: usize,
    pub hidden: usize,
    pub watch: usize,
}

#[derive(Debug, Clone)]
pub struct RuleIdentity {
    pub display_name: String,
    pub icon: String,
    pub icon_bg: String,
    pub show_id: bool,
}

pub fn resolve_rule_identity(
    app_id: &str,
    installed_by_id: &HashMap<String, InstalledApp>,
    catalog_by_id: &HashMap<String, AppSummary>,
) -> RuleIdentity {
    let key = canonical_lookup_id(app_id);
    let installed = installed_by_id.get(&key);
    let summary = catalog_by_id.get(&key);

    let display_name = if let Some(inst) = installed {
        resolve_installed_app_name(inst, catalog_by_id)
    } else if let Some(sum) = summary {
        if sum.core.name.trim().is_empty() {
            app_id.to_string()
        } else {
            sum.core.name.clone()
        }
    } else {
        app_id.to_string()
    };

    let (icon, icon_bg) = summary
        .map(|s| (s.core.icon.clone(), s.core.icon_bg.clone()))
        .unwrap_or_default();
    let show_id = installed.is_some() || display_name != app_id;

    RuleIdentity {
        display_name,
        icon,
        icon_bg,
        show_id,
    }
}

/// 规则与关注提醒筛选结果集合。
pub struct FilteredRulesOutput<'a> {
    pub rules: Vec<(&'a UpdateRule, RuleIdentity)>,
    pub watches: Vec<(&'a WatchDismissedEntry, RuleIdentity)>,
    pub counts: RulesTabCounts,
}

/// 纯领域筛选与 Tab 数量计算：保证 `All` 与各分桶计数严格闭合。
pub fn filter_rules_and_watches<'a>(
    rules: &'a [UpdateRule],
    watches: &'a [WatchDismissedEntry],
    tab: RulesTab,
    query: &str,
    installed_by_id: &HashMap<String, InstalledApp>,
    catalog_by_id: &HashMap<String, AppSummary>,
) -> FilteredRulesOutput<'a> {
    let q = query.trim().to_lowercase();
    let matches_q = |app_id: &str, display_name: &str| -> bool {
        q.is_empty()
            || app_id.to_lowercase().contains(&q)
            || display_name.to_lowercase().contains(&q)
    };

    let query_rules: Vec<(&'a UpdateRule, RuleIdentity)> = rules
        .iter()
        .map(|r| {
            let id = resolve_rule_identity(&r.app_id, installed_by_id, catalog_by_id);
            (r, id)
        })
        .filter(|(r, id)| matches_q(&r.app_id, &id.display_name))
        .collect();

    let query_watches: Vec<(&'a WatchDismissedEntry, RuleIdentity)> = watches
        .iter()
        .map(|w| {
            let id = resolve_rule_identity(&w.app_id, installed_by_id, catalog_by_id);
            (w, id)
        })
        .filter(|(w, id)| matches_q(&w.app_id, &id.display_name))
        .collect();

    let counts = RulesTabCounts {
        all: query_rules.len() + query_watches.len(),
        skipped: query_rules
            .iter()
            .filter(|(r, _)| r.skipped_version.is_some())
            .count(),
        frozen: query_rules.iter().filter(|(r, _)| r.is_frozen).count(),
        hidden: query_rules.iter().filter(|(r, _)| r.is_hidden).count(),
        watch: query_watches.len(),
    };

    let filtered_rules = query_rules
        .into_iter()
        .filter(|(r, _)| match tab {
            RulesTab::All => true,
            RulesTab::Skipped => r.skipped_version.is_some(),
            RulesTab::Frozen => r.is_frozen,
            RulesTab::Hidden => r.is_hidden,
            RulesTab::Watch => false,
        })
        .collect();

    let filtered_watches = if matches!(tab, RulesTab::All | RulesTab::Watch) {
        query_watches
    } else {
        Vec::new()
    };

    FilteredRulesOutput {
        rules: filtered_rules,
        watches: filtered_watches,
        counts,
    }
}

pub(super) fn format_rule_timestamp(ts: i64, locale: Locale) -> String {
    if ts <= 0 {
        return t(locale, "rules.recent_set").to_string();
    }
    let secs = if ts > 100_000_000_000 { ts / 1000 } else { ts };
    crate::utils::time::format_utc_datetime(secs)
}

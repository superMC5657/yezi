use crate::recommend::{assemble_featured_page, FeaturedInput, FeaturedPage};
use crate::AppState;
use std::collections::HashSet;

/// 本地亲和度画像分类权重项（供设置页「本地推荐与隐私数据看板」只读展示）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct AffinityCategoryStat {
    pub category: String,
    pub weight: f64,
}

/// 本地亲和度画像审计摘要（100% 源自本地 SQLite 信号表，零云端上传）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct AffinityProfileSummary {
    /// 任一信号源开启即为个性化推荐。
    pub enabled: bool,
    /// 本地应用信息信号源（收藏、关注、已安装、浏览、搜索）。
    pub local_enabled: bool,
    /// GitHub 用户信息信号源（Star、Fork、自有仓库）。
    pub github_enabled: bool,
    pub starred_repo_count: usize,
    pub forked_repo_count: usize,
    pub owned_repo_count: usize,
    pub favorites_count: usize,
    pub watched_count: usize,
    pub top_categories: Vec<AffinityCategoryStat>,
    pub top_languages: Vec<String>,
    pub last_synced_at: Option<i64>,
    pub installed_count: usize,
    pub viewed_count: usize,
    pub search_query_count: usize,
    pub interest_seeds: Vec<String>,
    pub feedback_count: usize,
    pub signal_count: usize,
}

pub fn build_affinity_profile_summary(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    now_secs: i64,
) -> crate::AppResult<AffinityProfileSummary> {
    let sources = crate::recommend::AffinitySources::load(db);
    let raw = db.load_raw_affinity_signals()?;

    let mut starred_set: HashSet<String> = HashSet::new();
    let mut forked_repo_count = 0usize;
    let mut owned_repo_count = 0usize;

    for sig in &raw.repo_signals {
        match sig.relation_kind() {
            Some(crate::db::RepoRelation::Starred) => {
                starred_set.insert(sig.full_name.trim().to_lowercase());
            }
            Some(crate::db::RepoRelation::Forked) => {
                forked_repo_count += 1;
            }
            Some(crate::db::RepoRelation::Owned) => {
                owned_repo_count += 1;
            }
            None => {}
        }
    }
    for (id, _) in &raw.user_stars {
        let clean = id.trim().to_lowercase();
        if !clean.is_empty() {
            starred_set.insert(clean);
        }
    }

    // 偏好分类与语言只反映当前开启的信号源；各项计数始终展示本地已存数据。
    let profile = catalog.build_affinity_profile(&raw, now_secs, sources);
    let top_categories = profile
        .top_categories(3)
        .into_iter()
        .map(|(category, weight)| AffinityCategoryStat { category, weight })
        .collect();
    let top_languages = if sources.github {
        crate::recommend::top_signal_languages(&raw, 3)
    } else {
        Vec::new()
    };
    let last_synced_at = db
        .get_setting(crate::recommend::SETTING_AFFINITY_GITHUB_SYNCED_AT)?
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|&ts| ts > 0);

    Ok(AffinityProfileSummary {
        enabled: sources.any(),
        local_enabled: sources.local,
        github_enabled: sources.github,
        starred_repo_count: starred_set.len(),
        forked_repo_count,
        owned_repo_count,
        favorites_count: raw.favorites.len(),
        watched_count: raw.watched.len(),
        top_categories,
        top_languages,
        last_synced_at,
        installed_count: raw.installed.len(),
        viewed_count: raw.views.len(),
        search_query_count: raw.searches.len(),
        interest_seeds: raw.interest_seeds.clone(),
        feedback_count: raw.feedback.len(),
        signal_count: profile.signal_count,
    })
}

/// 精选页整页货架：`visit_seed` 由 UI 每次进入精选页时生成，同一种子结果确定、换种子即轮换；
/// 可选 `allowed_ids` 按结果求交。
pub fn get_featured_page(
    state: &AppState,
    visit_seed: u64,
    allowed_ids: Option<Vec<String>>,
) -> crate::AppResult<FeaturedPage> {
    let hidden: HashSet<String> = super::hidden_rule_ids(state)?
        .into_iter()
        .map(|id| id.to_lowercase())
        .collect();
    let allowed: Option<HashSet<String>> = allowed_ids.map(|ids| {
        ids.into_iter()
            .map(|id| id.trim().to_lowercase())
            .filter(|id| !id.is_empty())
            .collect()
    });
    let loaded = load_affinity_profile(state);
    let (enabled, profile) = match &loaded {
        Some((enabled, profile)) => (*enabled, Some(profile)),
        None => (false, None),
    };
    Ok(assemble_featured_page(FeaturedInput {
        all: state.catalog.merged_summaries(),
        allowed_ids: allowed.as_ref(),
        hidden_ids: &hidden,
        profile,
        enabled,
        visit_seed,
        now_secs: crate::now_secs(),
    }))
}

/// 整体替换兴趣分类（精选页冷启动或设置页「用户画像」重选/清空；仅接受 10 个标准分类 key，空数组即清空）。
pub fn save_interest_seeds(state: &AppState, categories: Vec<String>) -> crate::AppResult<()> {
    let normalized = normalize_interest_categories(&categories)?;
    state.db()?.replace_interest_seeds(&normalized)?;
    state.notify_affinity_updated();
    Ok(())
}

/// 精选页「不感兴趣」（`FeedbackScope::App`）或「少推这类」（`FeedbackScope::Category`）。
/// 「少推这类」从某张卡片发起时附带 `app_id`，该卡片同时记一条应用级反馈。
pub fn dismiss_featured(
    state: &AppState,
    target: String,
    scope: crate::db::FeedbackScope,
    app_id: Option<String>,
) -> crate::AppResult<()> {
    {
        let db = state.db()?;
        record_featured_dismissal(&db, &target, scope, app_id.as_deref(), crate::now_secs())?;
    }
    state.notify_affinity_updated();
    Ok(())
}

fn record_featured_dismissal(
    db: &crate::db::Database,
    target: &str,
    parsed: crate::db::FeedbackScope,
    app_id: Option<&str>,
    now: i64,
) -> crate::AppResult<()> {
    match parsed {
        crate::db::FeedbackScope::App => {
            let key = crate::forge::canonical_app_id(target)
                .ok_or_else(|| format!("无效的应用标识：{target}"))?;
            db.upsert_feed_feedback(&key, parsed, now)?;
        }
        crate::db::FeedbackScope::Category => {
            let mut v = normalize_interest_categories(&[target.to_string()])?;
            let cat = v.pop().ok_or_else(|| "分类不能为空".to_string())?;
            let app = match app_id.map(str::trim).filter(|s| !s.is_empty()) {
                Some(raw) => Some(
                    crate::forge::canonical_app_id(raw)
                        .ok_or_else(|| format!("无效的应用标识：{raw}"))?,
                ),
                None => None,
            };
            db.upsert_category_and_app_feedback(&cat, app.as_deref(), now)?;
        }
    }
    Ok(())
}

/// 清空全部推荐负反馈，返回删除条数。
pub fn clear_feed_feedback(state: &AppState) -> crate::AppResult<usize> {
    let removed = state.db()?.clear_feed_feedback()?;
    state.notify_affinity_updated();
    Ok(removed)
}

fn normalize_interest_categories(categories: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in categories {
        let key = raw.trim().to_lowercase();
        if key.is_empty() {
            continue;
        }
        if !crate::db::custom_apps::OFFICIAL_CATEGORIES.contains(&key.as_str()) {
            return Err(format!("未知的分类：{raw}"));
        }
        if !out.contains(&key) {
            out.push(key);
        }
    }
    Ok(out)
}

/// 读取两个信号源开关并只用开启的信号构建画像；返回的 `bool` 为「任一信号源开启」。
/// 全部关闭时也构建：精选页仍需已安装与「不感兴趣」集合。数据库不可用时返回 `None`。
pub(crate) fn load_affinity_profile(
    state: &AppState,
) -> Option<(bool, crate::recommend::UserAffinityProfile)> {
    let db = state.db().ok()?;
    let sources = crate::recommend::AffinitySources::load(&db);
    let raw = db.load_raw_affinity_signals().ok()?;
    drop(db);
    let profile = state
        .catalog
        .build_affinity_profile(&raw, crate::now_secs(), sources);
    Some((sources.any(), profile))
}

pub fn get_affinity_profile_summary(state: &AppState) -> crate::AppResult<AffinityProfileSummary> {
    let db = state.db()?;
    build_affinity_profile_summary(&db, &state.catalog, crate::now_secs())
}

/// 立即同步推荐画像：拉取登录账号的 Star / Fork / 自有仓库写入 `user_repo_signals`（ETag 条件请求）。
pub async fn sync_affinity_signals(state: &AppState) -> crate::AppResult<usize> {
    let auth = yezi_catalog::RequestCredential::github(state)?;
    let token = auth
        .token()
        .ok_or_else(|| "请先在「设置」中登录 GitHub 账号".to_string())?;
    let count = auth
        .scope(
            &state.signals,
            crate::recommend::sync_github_affinity_signals_bg(&state.db, token, None),
        )
        .await?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::models::CatalogItem;

    fn sample_item(id: &str, owner: &str, repo: &str) -> CatalogItem {
        CatalogItem {
            id: id.to_string(),
            name: "Feed App".to_string(),
            owner: owner.to_string(),
            repo: repo.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            description_en: None,
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: Vec::new(),
            default_version: "v1.0.0".to_string(),
            added_at: None,
            released_at: None,
            license: "MIT".to_string(),
            stars: 0,
            forks: 0,
            is_verified: false,
            homepage: None,
            identifiers: std::collections::HashMap::new(),
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: Vec::new(),
        }
    }

    #[test]
    fn category_dismissal_with_app_id_records_category_and_card() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let now = 1_800_000_000i64;
        record_featured_dismissal(
            &db,
            "media",
            crate::db::FeedbackScope::Category,
            Some("Acme/Player"),
            now,
        )
        .unwrap();
        let fb = db.get_active_feed_feedback(now).unwrap();
        assert!(fb
            .iter()
            .any(|f| f.target == "media" && f.scope == crate::db::FeedbackScope::Category));
        assert!(fb
            .iter()
            .any(|f| f.target == "acme/player" && f.scope == crate::db::FeedbackScope::App));

        db.clear_feed_feedback().unwrap();
        record_featured_dismissal(
            &db,
            "games",
            crate::db::FeedbackScope::Category,
            Some("  "),
            now,
        )
        .unwrap();
        let fb = db.get_active_feed_feedback(now).unwrap();
        assert_eq!(fb.len(), 1);
        assert!(record_featured_dismissal(
            &db,
            "games",
            crate::db::FeedbackScope::Category,
            Some("bad"),
            now,
        )
        .is_err());
    }

    #[test]
    fn test_affinity_profile_summary_and_clear_account_signals() {
        let db = crate::db::Database::open_in_memory().expect("open in memory db");
        let mut sec_item = sample_item("bitwarden/clients", "bitwarden", "clients");
        sec_item.category = "security".to_string();
        sec_item.stars = 12000;
        sec_item.forks = 1500;
        let catalog = vec![sec_item];

        db.upsert_user_repo_signals(&[
            crate::db::UserRepoSignal {
                full_name: "bitwarden/clients".to_string(),
                relation: "starred".to_string(),
                language: "TypeScript".to_string(),
                description: "Password manager".to_string(),
                stars: 12000,
                forks: 1500,
                updated_at: 1_700_000_000,
            },
            crate::db::UserRepoSignal {
                full_name: "alice/clients".to_string(),
                relation: "forked".to_string(),
                language: "Rust".to_string(),
                description: "Forked client".to_string(),
                stars: 5,
                forks: 1,
                updated_at: 1_700_000_100,
            },
            crate::db::UserRepoSignal {
                full_name: "alice/my-tool".to_string(),
                relation: "owned".to_string(),
                language: "Rust".to_string(),
                description: "CLI utility".to_string(),
                stars: 20,
                forks: 2,
                updated_at: 1_700_000_200,
            },
        ])
        .unwrap();
        db.set_starred("ObsidianMD", "obsidian-releases", true)
            .unwrap();
        db.toggle_favorite("bitwarden/clients", true).unwrap();
        db.watch_app("bitwarden/clients", true).unwrap();
        db.set_setting(
            crate::recommend::SETTING_AFFINITY_GITHUB_SYNCED_AT,
            "1700000500",
        )
        .unwrap();

        let catalog_svc = crate::github::CatalogService::with_items(catalog);
        let summary = build_affinity_profile_summary(&db, &catalog_svc, 1_700_001_000).unwrap();
        assert!(summary.enabled);
        assert!(summary.local_enabled && summary.github_enabled);
        assert_eq!(summary.starred_repo_count, 2);
        assert_eq!(summary.forked_repo_count, 1);
        assert_eq!(summary.owned_repo_count, 1);
        assert_eq!(summary.favorites_count, 1);
        assert_eq!(summary.watched_count, 1);
        assert_eq!(summary.last_synced_at, Some(1_700_000_500));
        assert!(!summary.top_categories.is_empty());
        assert_eq!(summary.top_categories[0].category, "security");
        assert_eq!(summary.top_languages[0], "Rust");

        // 关闭 GitHub 用户信息：计数照常展示，偏好语言清空，个性化仍由本地应用信息维持
        db.set_setting(crate::recommend::SETTING_ENABLE_GITHUB_AFFINITY, "false")
            .unwrap();
        let local_only = build_affinity_profile_summary(&db, &catalog_svc, 1_700_001_000).unwrap();
        assert!(local_only.enabled && local_only.local_enabled && !local_only.github_enabled);
        assert_eq!(local_only.starred_repo_count, 2);
        assert!(local_only.top_languages.is_empty());
        assert_eq!(local_only.top_categories[0].category, "security");

        // 两个信号源都关闭即回到编辑精选
        db.set_setting(crate::recommend::SETTING_ENABLE_LOCAL_AFFINITY, "false")
            .unwrap();
        let none = build_affinity_profile_summary(&db, &catalog_svc, 1_700_001_000).unwrap();
        assert!(!none.enabled);
        assert!(none.top_categories.is_empty());
        db.remove_setting(crate::recommend::SETTING_ENABLE_LOCAL_AFFINITY)
            .unwrap();
        db.remove_setting(crate::recommend::SETTING_ENABLE_GITHUB_AFFINITY)
            .unwrap();

        // 清空 GitHub 账号信号：仓库特征信号、user_stars 与同步时间戳归零，本地收藏与 Watch 保留
        db.clear_github_account_signals().unwrap();
        let after_clear = build_affinity_profile_summary(&db, &catalog_svc, 1_700_001_000).unwrap();
        assert_eq!(after_clear.starred_repo_count, 0);
        assert_eq!(after_clear.forked_repo_count, 0);
        assert_eq!(after_clear.owned_repo_count, 0);
        assert_eq!(after_clear.last_synced_at, None);
        assert_eq!(after_clear.favorites_count, 1);
        assert_eq!(after_clear.watched_count, 1);
    }
}

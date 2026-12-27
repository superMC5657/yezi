use super::*;
use yezi_db::{FeedFeedback, FeedbackScope, RawAffinitySignals};
use yezi_model::catalog_models::CatalogItem;

const NOW: i64 = 1_800_000_000; // 2027-01-15

fn item(id: &str, category: &str, stars: u64, desc: &str, added_at: Option<&str>) -> CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap();
    CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: repo.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: desc.to_string(),
        description_en: Some(desc.to_string()),
        category: category.to_string(),
        category_name: category.to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v1".to_string(),
        added_at: added_at.map(str::to_string),
        released_at: None,
        license: "MIT".to_string(),
        stars,
        forks: stars / 10,
        is_verified: true,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec!["windows".to_string()],
        identifiers: Default::default(),
    }
}

fn catalog() -> Vec<CatalogItem> {
    let cats = [
        ("dev", "code editor ide"),
        ("media", "video player"),
        ("office", "markdown notes"),
        ("security", "password vault"),
        ("system", "remote desktop"),
        ("games", "retro emulator"),
    ];
    let mut out = Vec::new();
    for (ci, (cat, desc)) in cats.iter().enumerate() {
        for i in 0..8 {
            let added = if i == 0 {
                Some("2027-01-10")
            } else {
                Some("2025-01-01")
            };
            out.push(item(
                &format!("{cat}-owner{}/app{i}", i % 2),
                cat,
                1000 * (10 - i as u64) + ci as u64,
                desc,
                added,
            ));
        }
    }
    out
}

fn summaries(c: &[CatalogItem]) -> Vec<AppSummary> {
    c.iter().map(|i| i.to_summary()).collect()
}

fn page(
    raw: &RawAffinitySignals,
    enabled: bool,
    visit_seed: u64,
    allowed: Option<&HashSet<String>>,
) -> FeaturedPage {
    let c = catalog();
    let profile = UserAffinityProfile::from_signals(raw, &c, NOW);
    let hidden = HashSet::new();
    assemble_featured_page(FeaturedInput {
        all: summaries(&c),
        allowed_ids: allowed,
        hidden_ids: &hidden,
        profile: Some(&profile),
        enabled,
        visit_seed,
        now_secs: NOW,
    })
}

fn rich_raw() -> RawAffinitySignals {
    RawAffinitySignals {
        favorites: vec![
            ("dev-owner0/app0".to_string(), NOW),
            ("dev-owner1/app1".to_string(), NOW),
            ("office-owner0/app2".to_string(), NOW),
        ],
        installed: vec![("dev-owner0/app2".to_string(), NOW)],
        watched: vec![("office-owner1/app3".to_string(), NOW)],
        ..Default::default()
    }
}

fn all_ids(p: &FeaturedPage) -> Vec<String> {
    p.hero
        .iter()
        .chain(p.shelves.iter().flat_map(|s| s.items.iter()))
        .map(|x| x.app.core.id.clone())
        .collect()
}

fn kinds(p: &FeaturedPage) -> Vec<ShelfKind> {
    p.shelves.iter().map(|s| s.kind).collect()
}

fn warm_raw() -> RawAffinitySignals {
    RawAffinitySignals {
        favorites: vec![
            ("media-owner0/app0".to_string(), NOW),
            ("office-owner0/app0".to_string(), NOW - 86400),
        ],
        ..Default::default()
    }
}

/// 四种画像状态的区块组合与展示顺序（spec §2 自上而下、§3 状态表）。
#[test]
fn profile_states_produce_expected_shelves_in_display_order() {
    use ShelfKind::*;
    let cases: Vec<(&str, RawAffinitySignals, bool, ProfileState, Vec<ShelfKind>)> = vec![
        (
            "off",
            rich_raw(),
            false,
            ProfileState::Off,
            vec![CategoryPick, CategoryPick, Fresh],
        ),
        (
            "cold",
            RawAffinitySignals::default(),
            true,
            ProfileState::Cold,
            vec![CategoryPick, CategoryPick, Fresh],
        ),
        (
            "warm",
            warm_raw(),
            true,
            ProfileState::Warm,
            vec![BecauseYou, CategoryPick, Fresh],
        ),
        (
            "rich",
            rich_raw(),
            true,
            ProfileState::Rich,
            // 画像分类只有 dev / office，都已被 because_you 种子占用，故无 category_pick。
            vec![BecauseYou, BecauseYou, Explore],
        ),
    ];
    for (name, raw, enabled, state, expected) in cases {
        let p = page(&raw, enabled, 20261113, None);
        assert_eq!(p.profile_state, state, "{name}: state");
        assert_eq!(p.hero.len(), HERO_SIZE, "{name}: hero size");
        assert_eq!(kinds(&p), expected, "{name}: shelves");
        if !state.personalized() {
            assert!(
                p.hero.iter().all(|h| h.reasons.is_empty()),
                "{name}: hero reasons"
            );
        }
    }
}

#[test]
fn warm_category_pick_skips_seed_category() {
    let p = page(&warm_raw(), true, 1, None);
    let because = p
        .shelves
        .iter()
        .find(|s| s.kind == ShelfKind::BecauseYou)
        .unwrap();
    let pick = p
        .shelves
        .iter()
        .find(|s| s.kind == ShelfKind::CategoryPick)
        .unwrap();
    assert_ne!(
        because.seed_id.as_deref().unwrap().split('-').next(),
        pick.category.as_deref()
    );
}

#[test]
fn page_has_no_duplicates_and_excludes_installed_and_dismissed() {
    let mut raw = rich_raw();
    raw.feedback = vec![FeedFeedback {
        target: "media-owner0/app0".to_string(),
        scope: FeedbackScope::App,
        created_at: NOW,
    }];
    let p = page(&raw, true, 1, None);
    let ids = all_ids(&p);
    let uniq: HashSet<_> = ids.iter().collect();
    assert_eq!(uniq.len(), ids.len());
    assert!(!ids.contains(&"dev-owner0/app2".to_string()));
    assert!(!ids.contains(&"media-owner0/app0".to_string()));
}

#[test]
fn hero_categories_are_distinct() {
    let p = page(&rich_raw(), true, 1, None);
    let cats: HashSet<_> = p.hero.iter().map(|h| h.app.core.category.clone()).collect();
    assert_eq!(cats.len(), p.hero.len());
}

fn hero_ids(p: &FeaturedPage) -> Vec<String> {
    p.hero.iter().map(|h| h.app.core.id.clone()).collect()
}

#[test]
fn same_visit_seed_is_stable() {
    let a = page(&RawAffinitySignals::default(), false, 20261113, None);
    let b = page(&RawAffinitySignals::default(), false, 20261113, None);
    assert_eq!(all_ids(&a), all_ids(&b));
    assert_eq!(hero_ids(&a), hero_ids(&b));
}

/// 目录 ≥ 20 时换访问种子后 hero 至少有 1 个变化：连续检查 7 次换种子。
#[test]
fn next_visit_seed_rotates_hero() {
    assert!(catalog().len() >= 20);
    for visit in 20261113..20261120u64 {
        let this = page(&RawAffinitySignals::default(), false, visit, None);
        let next = page(&RawAffinitySignals::default(), false, visit + 1, None);
        assert_ne!(
            hero_ids(&this),
            hero_ids(&next),
            "hero unchanged between {visit} and {}",
            visit + 1
        );
    }
}

/// 反馈过期（≥ 90 天）后应用重新进入候选；有效期内的反馈仍排除。
#[test]
fn expired_feedback_no_longer_excludes() {
    let db = yezi_db::Database::open_in_memory().unwrap();
    let now = yezi_model::now_secs();
    let target = "media-owner0/app0";
    db.upsert_feed_feedback(target, FeedbackScope::App, now - 91 * 86400)
        .unwrap();
    let mut raw = rich_raw();
    raw.feedback = db.get_active_feed_feedback(now).unwrap();
    let candidates: HashSet<String> = [target.to_string()].into_iter().collect();
    let expired = page(&raw, true, 1, Some(&candidates));
    assert!(all_ids(&expired).contains(&target.to_string()));

    db.upsert_feed_feedback(target, FeedbackScope::App, now)
        .unwrap();
    raw.feedback = db.get_active_feed_feedback(now).unwrap();
    let active = page(&raw, true, 1, Some(&candidates));
    assert!(!all_ids(&active).contains(&target.to_string()));
}

#[test]
fn allowed_ids_limit_candidates() {
    let allowed: HashSet<String> = catalog()
        .iter()
        .filter(|c| c.category == "games" || c.category == "media")
        .map(|c| c.id.clone())
        .collect();
    let p = page(&RawAffinitySignals::default(), false, 1, Some(&allowed));
    assert!(all_ids(&p).iter().all(|id| allowed.contains(id)));
}

#[test]
fn because_you_items_resemble_seed() {
    let p = page(&rich_raw(), true, 1, None);
    let shelf = p
        .shelves
        .iter()
        .find(|s| s.kind == ShelfKind::BecauseYou)
        .unwrap();
    let seed_cat = shelf.seed_id.as_deref().unwrap().split('-').next().unwrap();
    assert!(shelf.items.iter().all(|i| i.app.core.category == seed_cat));
}

#[test]
fn fresh_cutoff_date() {
    assert_eq!(date_string_days_ago(NOW, 30), "2026-12-16");
}

#[test]
fn favorites_and_watched_are_excluded_but_still_seed_because_you() {
    let raw = rich_raw();
    let p = page(&raw, true, 1, None);
    let ids = all_ids(&p);
    let explicit: Vec<String> = raw
        .favorites
        .iter()
        .chain(&raw.watched)
        .chain(&raw.installed)
        .map(|(id, _)| id.clone())
        .collect();
    for id in &explicit {
        assert!(!ids.contains(id), "{id} 不应出现在推荐货架");
    }
    let seeds: Vec<&str> = p
        .shelves
        .iter()
        .filter(|s| s.kind == ShelfKind::BecauseYou)
        .filter_map(|s| s.seed_id.as_deref())
        .collect();
    assert!(!seeds.is_empty());
    assert!(seeds.iter().all(|s| explicit.iter().any(|e| e == s)));
}

fn with_category_feedback(mut raw: RawAffinitySignals, cat: &str) -> RawAffinitySignals {
    raw.feedback.push(FeedFeedback {
        target: cat.to_string(),
        scope: FeedbackScope::Category,
        created_at: NOW,
    });
    raw
}

fn shelf_categories(p: &FeaturedPage) -> Vec<String> {
    p.shelves
        .iter()
        .filter(|s| matches!(s.kind, ShelfKind::Explore | ShelfKind::CategoryPick))
        .flat_map(|s| {
            s.category
                .iter()
                .cloned()
                .chain(s.items.iter().filter_map(|i| match i.reasons.first() {
                    Some(Reason::Explore { category }) => Some(category.clone()),
                    _ => None,
                }))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn dismissed_category_leaves_explore_and_category_pick_in_every_state() {
    // rich：media 权重为 0，被抑制后不进入探索或分类精选
    let rich = page(&with_category_feedback(rich_raw(), "media"), true, 3, None);
    assert_eq!(rich.profile_state, ProfileState::Rich);
    assert!(!shelf_categories(&rich).contains(&"media".to_string()));

    // rich 轻度偏好：浏览一次 games 得到较低权重，被抑制后不得掉进探索
    let mut light = rich_raw();
    light.views = vec![("games-owner0/app3".to_string(), NOW)];
    let light = page(&with_category_feedback(light, "games"), true, 3, None);
    assert!(!shelf_categories(&light).contains(&"games".to_string()));

    // warm：画像第二分类被抑制后不再作为分类精选
    let warm = page(&with_category_feedback(warm_raw(), "office"), true, 3, None);
    assert_eq!(warm.profile_state, ProfileState::Warm);
    assert!(!shelf_categories(&warm).contains(&"office".to_string()));

    // off / cold：轮换分类跳过被抑制分类
    for (enabled, raw) in [(false, rich_raw()), (true, RawAffinitySignals::default())] {
        for day in 1..10u64 {
            let before = page(&raw, enabled, day, None);
            let target = before
                .shelves
                .iter()
                .find(|s| s.kind == ShelfKind::CategoryPick)
                .and_then(|s| s.category.clone())
                .unwrap();
            let after = page(
                &with_category_feedback(raw.clone(), &target),
                enabled,
                day,
                None,
            );
            assert!(
                !shelf_categories(&after).contains(&target),
                "day {day}: {target} still picked"
            );
            assert!(after
                .hero
                .iter()
                .all(|h| !h.app.core.category.eq_ignore_ascii_case(&target)));
        }
    }
}

#[test]
fn rich_without_because_you_falls_back_to_fresh() {
    let raw = RawAffinitySignals {
        repo_signals: (0..5)
            .map(|i| yezi_db::UserRepoSignal {
                full_name: format!("outside{i}/thing{i}"),
                relation: "starred".to_string(),
                language: "C".to_string(),
                description: "video player".to_string(),
                stars: 100,
                forks: 1,
                updated_at: NOW,
            })
            .collect(),
        ..Default::default()
    };
    let p = page(&raw, true, 1, None);
    assert_eq!(p.profile_state, ProfileState::Rich);
    assert!(!kinds(&p).contains(&ShelfKind::BecauseYou));
    assert!(kinds(&p).contains(&ShelfKind::Fresh));

    let full = page(&rich_raw(), true, 1, None);
    assert_eq!(
        kinds(&full)
            .iter()
            .filter(|k| **k == ShelfKind::BecauseYou)
            .count(),
        2
    );
    assert!(!kinds(&full).contains(&ShelfKind::Fresh));
}

#[test]
fn explore_rotates_representative_within_category() {
    let mut picks: HashMap<String, HashSet<String>> = HashMap::new();
    for day in 20261101..20261131u64 {
        let p = page(&rich_raw(), true, day, None);
        for shelf in p.shelves.iter().filter(|s| s.kind == ShelfKind::Explore) {
            for it in &shelf.items {
                picks
                    .entry(it.app.core.category.clone())
                    .or_default()
                    .insert(it.app.core.id.clone());
            }
        }
    }
    assert!(!picks.is_empty());
    for (cat, ids) in picks {
        assert!(ids.len() > 1, "{cat} explore pick never rotated: {ids:?}");
    }
}

#[test]
fn explore_fills_four_distinct_categories_when_few_are_unexplored() {
    // games 被少推后，少接触分类只剩 media / security / system 三个，
    // 第四个分类取剩余分类里画像权重最低的 office（dev 权重更高）
    let raw = with_category_feedback(rich_raw(), "games");
    let p = page(&raw, true, 1, None);
    let explore = p
        .shelves
        .iter()
        .find(|s| s.kind == ShelfKind::Explore)
        .expect("explore shelf");
    let cats: Vec<&str> = explore
        .items
        .iter()
        .map(|i| i.app.core.category.as_str())
        .collect();
    assert_eq!(cats.len(), SHELF_SIZE, "{cats:?}");
    let mut low: Vec<&str> = cats[..3].to_vec();
    low.sort_unstable();
    assert_eq!(low, ["media", "security", "system"], "{cats:?}");
    assert_eq!(cats[3], "office", "{cats:?}");
}

#[test]
fn explore_uses_one_app_per_category() {
    for day in 20261101..20261111u64 {
        let p = page(&rich_raw(), true, day, None);
        for shelf in p.shelves.iter().filter(|s| s.kind == ShelfKind::Explore) {
            let cats: HashSet<&str> = shelf
                .items
                .iter()
                .map(|i| i.app.core.category.as_str())
                .collect();
            assert_eq!(cats.len(), shelf.items.len(), "seed {day}");
            assert_eq!(shelf.items.len(), SHELF_SIZE, "seed {day}");
        }
    }
}

fn page_categories(p: &FeaturedPage) -> HashSet<String> {
    p.hero
        .iter()
        .chain(p.shelves.iter().flat_map(|s| s.items.iter()))
        .map(|i| i.app.core.category.clone())
        .collect()
}

#[test]
fn dismissed_category_leaves_because_you_and_fresh() {
    // rich：dev 是最强种子分类，被少推后不再作为种子，也不出现在任何货架
    let p = page(&with_category_feedback(rich_raw(), "dev"), true, 1, None);
    assert!(p
        .shelves
        .iter()
        .filter_map(|s| s.seed_id.as_deref())
        .all(|id| !id.starts_with("dev-")));
    assert!(
        !page_categories(&p).contains("dev"),
        "{:?}",
        page_categories(&p)
    );

    // off：每个分类都有一款新入库（未过滤时 media 的那款会补进本月新入库）
    for day in 1..10u64 {
        let p = page(
            &with_category_feedback(rich_raw(), "media"),
            false,
            day,
            None,
        );
        assert!(!page_categories(&p).contains("media"), "day {day}");
    }
}

/// 预提取词元的种子相似度与逐对分词版本逐位一致（货架复用词元的前提）。
#[test]
fn pre_tokenized_seed_similarity_matches_direct() {
    let c = catalog();
    let profile = UserAffinityProfile::from_signals(&rich_raw(), &c, NOW);
    let apps = summaries(&c);
    let tokens: Vec<SimilarityTokens> = apps.iter().map(|a| profile.similarity_tokens(a)).collect();
    for (si, seed) in apps.iter().enumerate().step_by(5) {
        for (ci, cand) in apps.iter().enumerate() {
            let direct = profile.seed_similarity(seed, cand);
            let cached = profile.seed_similarity_with_tokens(&tokens[si], &tokens[ci]);
            assert_eq!(
                direct.to_bits(),
                cached.to_bits(),
                "{} vs {}",
                seed.core.id,
                cand.core.id
            );
        }
    }
}

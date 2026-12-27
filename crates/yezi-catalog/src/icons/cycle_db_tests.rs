//! 图标轮换状态机与 DB 落盘集成测试（依赖 yezi_catalog::icons 与 yezi_db::Database）。

use crate::db::{AppIconCycle, Database};
use crate::models::{AppCore, AppDetail};

mod fixtures {
    use crate::db::Database;
    pub fn test_db() -> Database {
        Database::open_in_memory().unwrap()
    }
}

#[test]
fn test_detail_refresh_keeps_pinned_selection_and_fills_slot() {
    // 02 验收①：pinned 行（用户手动选 L2）遇详情最强探测（L4 README）时，
    // 保持 level/selected_url/updated_at，仅补齐 l4 备选槽。
    let db = fixtures::test_db();
    let app_id = "pinned/keep";
    let l2 = "https://cdn.simpleicons.org/keep";
    let l4 = "https://raw.githubusercontent.com/pinned/keep/main/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "keep".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "keep_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 4, l4, false, 2000);
    assert!(was_pinned, "pinned row must report pinned");
    assert_eq!(loaded.level, 2);
    assert_eq!(loaded.selected_url, l2);
    assert_eq!(loaded.l4_url, l4);
    assert_eq!(
        loaded.updated_at, 1000,
        "pinned merge must not bump updated_at"
    );
    db.upsert_icon_cycle(&loaded).unwrap();
    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(re.pinned);
    assert_eq!(re.level, 2);
    assert_eq!(re.selected_url, l2);
    assert_eq!(re.l4_url, l4);

    // pinned 补槽不覆盖已有备选值。
    let mut loaded2 = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(crate::icons::merge_detail_icon(
        &mut loaded2,
        2,
        "https://cdn.simpleicons.org/other",
        false,
        3000
    ));
    assert_eq!(loaded2.l2_url, l2);
    assert_eq!(loaded2.selected_url, l2);
}

#[test]
fn test_detail_refresh_updates_unpinned_selection() {
    // 02 验收②：未 pinned 行仍按最强探测更新选中图（level/selected/对应槽/updated_at 推进）。
    let db = fixtures::test_db();
    let app_id = "pinned/unpinned-update";
    let l2 = "https://cdn.simpleicons.org/update";
    let l4 = "https://raw.githubusercontent.com/pinned/update/main/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "update".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "update_l2.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 4, l4, false, 2000);
    assert!(!was_pinned);
    assert_eq!(loaded.level, 4);
    assert_eq!(loaded.selected_url, l4);
    assert_eq!(loaded.l4_url, l4);
    assert_eq!(loaded.updated_at, 2000);
    assert!(!loaded.pinned);
}

#[test]
fn test_detail_refresh_keeps_pinned_l5_badge() {
    let db = fixtures::test_db();
    let app_id = "pinned/l5";
    let l2 = "https://cdn.simpleicons.org/l5keep";
    let l4 = "https://raw.githubusercontent.com/pinned/l5/main/logo.png";
    let mut before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "l5".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: l2.to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: l2.to_string(),
        cache_file: "l5_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    crate::icons::seal_empty_selection(&mut before);
    before.pinned = true;
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert_eq!(loaded.level, 5);
    assert!(crate::icons::merge_detail_icon(
        &mut loaded,
        4,
        l4,
        false,
        2000
    ));
    assert_eq!(loaded.level, 5);
    assert!(loaded.selected_url.is_empty());
    assert!(loaded.cache_file.is_empty());
    assert_eq!(loaded.l4_url, l4);
    // l1..l4 备选保留供重选。
    assert_eq!(loaded.l2_url, l2);
}

#[test]
fn test_cycle_recovery_paths_preserve_pinned() {
    // 自动恢复路径（set_icon_cycle_selected）不改变用户手动选择状态 pinned
    let db = fixtures::test_db();
    let app_id = "pinned/recovery";
    let cycle = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "pinned".to_string(),
        repo: "recovery".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: "https://cdn.simpleicons.org/recovery".to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: "https://cdn.simpleicons.org/recovery".to_string(),
        cache_file: "recovery_l2.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&cycle).unwrap();

    db.set_icon_cycle_selected(app_id, 2, "https://cdn.simpleicons.org/recovery", "re.png")
        .unwrap();
    assert!(db.get_icon_cycle(app_id).unwrap().unwrap().pinned);
}

#[test]
fn test_cycle_restore_fresh_requires_row_and_file() {
    // 过期刷新：恢复路径与请求路径同口径判鲜（行 7 天有效 + 文件 7 天新鲜双检），
    // 任一过期即走下载分支；pinned 选择不受判鲜影响（落库经 set_icon_cycle_selected 保持）。
    let now = crate::now_secs();
    let fresh_row = AppIconCycle {
        app_id: "o/r".to_string(),
        owner: "o".to_string(),
        repo: "r".to_string(),
        is_cataloged: false,
        level: 2,
        l1_url: String::new(),
        l2_url: "https://example.com/2.png".to_string(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: "https://example.com/2.png".to_string(),
        cache_file: "abc123.png".to_string(),
        updated_at: now,
        pinned: true,
    };
    // 双新鲜即命中（pinned 行同样命中直接返回，刷新只走下载分支，不丢选择）。
    assert!(crate::icons::is_cycle_restore_fresh(&fresh_row, true, now));
    // 行过期（缓存生存时效外）即走下载分支。
    let mut stale_row = fresh_row.clone();
    stale_row.updated_at = now - crate::icons::ICON_TTL_SECS - 1;
    assert!(!crate::icons::is_cycle_restore_fresh(&stale_row, true, now));
    // 文件过期即走下载分支。
    assert!(!crate::icons::is_cycle_restore_fresh(
        &fresh_row, false, now
    ));
    // 空 cache_file 永不命中。
    let mut empty_file = fresh_row.clone();
    empty_file.cache_file = String::new();
    assert!(!crate::icons::is_cycle_restore_fresh(
        &empty_file,
        true,
        now
    ));
    // 行零时间戳视为过期。
    let mut zero_row = fresh_row.clone();
    zero_row.updated_at = 0;
    assert!(!crate::icons::is_cycle_restore_fresh(&zero_row, true, now));
}

#[test]
fn test_stream_merge_keeps_existing_slots_for_unpinned() {
    // 05 多槽合并：流式命中（L2品牌库）落库先读旧行合并——已有 l3/l4 槽保留，
    // 本次命中进对应来源槽并收编选中图；pinned 标记保持 false。
    let db = fixtures::test_db();
    let app_id = "merge/stream";
    let l2 = "https://cdn.simpleicons.org/stream";
    let l3 = "https://raw.githubusercontent.com/merge/stream/main/icon.png";
    let l4 = "https://raw.githubusercontent.com/merge/stream/main/blob/logo.png";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "merge".to_string(),
        repo: "stream".to_string(),
        is_cataloged: false,
        level: 3,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: l3.to_string(),
        l4_url: l4.to_string(),
        selected_url: l3.to_string(),
        cache_file: "stream_l3.png".to_string(),
        updated_at: 1000,
        pinned: false,
    };
    db.upsert_icon_cycle(&before).unwrap();

    // 与流式命中落库 `icons::lanes::stage_stream_hit_with` 同口径：读旧行 → `merge_detail_icon` → 落库。
    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let keep_cataloged = loaded.is_cataloged;
    let was_pinned = crate::icons::merge_detail_icon(&mut loaded, 2, l2, keep_cataloged, 2000);
    assert!(!was_pinned);
    db.upsert_icon_cycle(&loaded).unwrap();

    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(!re.pinned);
    assert_eq!(re.level, 2);
    assert_eq!(re.l2_url, l2);
    assert_eq!(re.l3_url, l3, "existing L3 slot must be kept");
    assert_eq!(re.l4_url, l4, "existing L4 slot must be kept");
    assert_eq!(re.selected_url, l2);
    assert_eq!(re.updated_at, 2000);
}

#[test]
fn test_stream_merge_on_pinned_row_only_fills_slot() {
    // 05 + 02：流式命中落到已 pinned 行时只补对应空槽，
    // level/selected_url/updated_at 保持手动选择，不丢 pinned。
    let db = fixtures::test_db();
    let app_id = "merge/pinned";
    let l3 = "https://raw.githubusercontent.com/merge/pinned/main/icon.png";
    let l2 = "https://cdn.simpleicons.org/pinned";
    let before = AppIconCycle {
        app_id: app_id.to_string(),
        owner: "merge".to_string(),
        repo: "pinned".to_string(),
        is_cataloged: false,
        level: 3,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: l3.to_string(),
        l4_url: String::new(),
        selected_url: l3.to_string(),
        cache_file: "pinned_l3.png".to_string(),
        updated_at: 1000,
        pinned: true,
    };
    db.upsert_icon_cycle(&before).unwrap();

    let mut loaded = db.get_icon_cycle(app_id).unwrap().unwrap();
    let keep_cataloged = loaded.is_cataloged;
    assert!(crate::icons::merge_detail_icon(
        &mut loaded,
        2,
        l2,
        keep_cataloged,
        2000
    ));
    db.upsert_icon_cycle(&loaded).unwrap();

    let re = db.get_icon_cycle(app_id).unwrap().unwrap();
    assert!(re.pinned);
    assert_eq!(re.level, 3);
    assert_eq!(re.selected_url, l3);
    assert_eq!(re.l2_url, l2, "empty L2 slot is filled");
    assert_eq!(re.updated_at, 1000, "pinned merge must not bump updated_at");
}

#[test]
fn test_probe_cache_file_adopt_only_when_selected_matches() {
    // 05 槽满不錯配选中图：仅选中即真地址才认领新文件，否则保持原配对。
    let mut adopted = AppIconCycle {
        app_id: "probe/adopt".to_string(),
        selected_url: "https://cdn.simpleicons.org/a".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(crate::icons::adopt_probe_cache_file(
        &mut adopted,
        "https://cdn.simpleicons.org/a",
        "new.png".to_string()
    ));
    assert_eq!(adopted.cache_file, "new.png");

    // 选中是旧图（pinned/槽满未收编）：不认领，保持原配对。
    let mut kept = AppIconCycle {
        app_id: "probe/keep".to_string(),
        selected_url: "https://example.com/old.png".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(!crate::icons::adopt_probe_cache_file(
        &mut kept,
        "https://cdn.simpleicons.org/new",
        "new.png".to_string()
    ));
    assert_eq!(kept.cache_file, "old.png");
    assert_eq!(kept.selected_url, "https://example.com/old.png");

    // 空文件名永不认领（写盘失败不破坏原配对）。
    let mut empty = AppIconCycle {
        app_id: "probe/empty".to_string(),
        selected_url: "https://cdn.simpleicons.org/a".to_string(),
        cache_file: "old.png".to_string(),
        ..Default::default()
    };
    assert!(!crate::icons::adopt_probe_cache_file(
        &mut empty,
        "https://cdn.simpleicons.org/a",
        String::new()
    ));
    assert_eq!(empty.cache_file, "old.png");
}

#[test]
fn commit_failure_rolls_back_and_leaves_no_open_transaction() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE parent (id INTEGER PRIMARY KEY);
         CREATE TABLE child (pid INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);",
    )
    .unwrap();
    let db = Database::from_connection(conn);
    // 延迟外键只在 COMMIT 时校验：插入孤立行使 COMMIT 必定失败。
    let res: rusqlite::Result<()> = db.with_immediate_transaction(|| {
        db.exec_write("INSERT INTO child (pid) VALUES (42)", [])?;
        Ok(())
    });
    assert!(res.is_err(), "延迟约束违规应使 COMMIT 返回错误");
    // 失败后已回滚：连接不在事务中，可重新 BEGIN（否则报 transaction within a transaction）。
    db.conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("COMMIT 失败后连接不得停留在未结束的事务里");
    db.conn().execute_batch("ROLLBACK").unwrap();
    let rows: i64 = db
        .query_scalar_opt("SELECT count(*) FROM child", [])
        .unwrap()
        .unwrap();
    assert_eq!(rows, 0, "失败事务的写入应随回滚丢弃");
}

#[test]
fn test_level_for_known_url_and_detail_icon_resolution_slots() {
    let db = fixtures::test_db();
    let app_id = "owner/readme-only";
    // 1. 仅命中 README L4（外部 CDN 或 /HEAD/）：必须写入 l4_url 且 level=4，绝不误入 l3_url。
    let l4_cdn = "https://media.example.com/brand-logo.png";
    let res_l4 = crate::icons::pick_detail_icon_with_level("", None, Some(l4_cdn.to_string()));
    let mut cycle = AppIconCycle::new(app_id, "owner", "readme-only");
    let was_pinned = crate::icons::apply_detail_icon_resolution(
        &mut cycle,
        &res_l4.icon,
        Some(&res_l4),
        3,
        false,
        1000,
    );
    assert!(!was_pinned);
    assert_eq!(cycle.level, 4);
    assert_eq!(cycle.l4_url, l4_cdn);
    assert!(
        cycle.l3_url.is_empty(),
        "L4 README logo must not pollute l3_url"
    );
    assert_eq!(cycle.selected_url, l4_cdn);
    assert_eq!(cycle.level_for_known_url(l4_cdn), Some(4));
    assert_eq!(
        cycle.level_for_known_url("https://unknown.example.com/x.png"),
        None
    );

    // 2. 后续 304 缓存复用或 get_or_fetch_icon 下载同一已知 L4 URL 时，level_for_known_url 保持 level=4。
    let was_pinned_304 =
        crate::icons::apply_detail_icon_resolution(&mut cycle, l4_cdn, None, 3, false, 2000);
    assert!(!was_pinned_304);
    assert_eq!(cycle.level, 4);
    assert_eq!(cycle.l4_url, l4_cdn);
    assert!(cycle.l3_url.is_empty());

    // 3. L3（Git Trees）与 L4（README）双命中：主选中为 L3（level=3，l3_url），且 l4_url 同步补齐。
    let l3_tree = "https://raw.githubusercontent.com/owner/dual/main/assets/icon.png";
    let l4_readme = "https://raw.githubusercontent.com/owner/dual/HEAD/docs/logo.png";
    let res_dual = crate::icons::pick_detail_icon_with_level(
        "",
        Some((crate::icons::ProbeIconLevel::L3Trees, l3_tree.to_string())),
        Some(l4_readme.to_string()),
    );
    let mut dual_cycle = AppIconCycle::new("owner/dual", "owner", "dual");
    crate::icons::apply_detail_icon_resolution(
        &mut dual_cycle,
        &res_dual.icon,
        Some(&res_dual),
        3,
        false,
        3000,
    );
    assert_eq!(dual_cycle.level, 3);
    assert_eq!(dual_cycle.l3_url, l3_tree);
    assert_eq!(dual_cycle.l4_url, l4_readme);
    assert_eq!(dual_cycle.selected_url, l3_tree);
    // 验证轮换完整性：3 -> 4 -> 5 -> 3
    assert_eq!(crate::icons::next_cycle_level(3, &dual_cycle), 4);
    assert_eq!(crate::icons::next_cycle_level(4, &dual_cycle), 5);
    assert_eq!(crate::icons::next_cycle_level(5, &dual_cycle), 3);

    // 4. load_or_new_cycle 对大小写混合 app_id 统一归一为小写主键，不产生大小写重复行。
    db.upsert_icon_cycle(&dual_cycle).unwrap();
    let loaded_mixed = crate::icons::load_or_new_cycle(&db, "Owner/Dual");
    assert_eq!(loaded_mixed.app_id, "owner/dual");
    assert_eq!(loaded_mixed.l3_url, l3_tree);
    let created_mixed = crate::icons::load_or_new_cycle(&db, "NewOwner/NewRepo");
    assert_eq!(created_mixed.app_id, "newowner/newrepo");
    assert_eq!(created_mixed.owner, "NewOwner");
    assert_eq!(created_mixed.repo, "NewRepo");
}

#[test]
fn test_prune_bounded_caches_lru_and_asset_protection() {
    let db = fixtures::test_db();
    db.save_etag("https://api.github.com/1", "e1", "{}", 100)
        .unwrap();
    db.save_etag("https://api.github.com/2", "e2", "{}", 200)
        .unwrap();
    db.save_etag("https://api.github.com/3", "e3", "{}", 300)
        .unwrap();

    let mk_detail = |id: &str| AppDetail {
        release_target: None,
        release: None,
        core: AppCore {
            id: id.to_string(),
            name: id.to_string(),
            owner: "o".to_string(),
            repo: id.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            description_en: None,
            stars: 1,
            forks: 0,
            license: "MIT".to_string(),
            latest_version: "v1.0.0".to_string(),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: vec![],
            added_at: None,
            released_at: None,
            is_cataloged: Some(false),
            source: None,
            status: None,
            alternatives: Vec::new(),
        },
        readme_markdown: String::new(),
        readme_variants: None,
        changelog: String::new(),
        releases: vec![],
        is_stale: None,
        cached_at: None,
        is_private: false,
    };

    db.save_app_detail("o/protected", &mk_detail("o/protected"))
        .unwrap();
    db.touch_app_detail("o/protected", 10).unwrap();
    db.add_favorite("o/protected", false).unwrap();

    db.save_app_detail("o/evict", &mk_detail("o/evict"))
        .unwrap();
    db.touch_app_detail("o/evict", 20).unwrap();

    db.save_app_detail("o/keep", &mk_detail("o/keep")).unwrap();
    db.touch_app_detail("o/keep", 30).unwrap();

    let (etag_del, detail_del) = db.prune_bounded_caches(2, 1).unwrap();
    assert_eq!(etag_del, 1);
    assert_eq!(detail_del, 1);
    assert!(db.get_etag("https://api.github.com/1").unwrap().is_none());
    assert!(db.get_etag("https://api.github.com/2").unwrap().is_some());
    assert!(db.get_app_detail("o/evict", None).unwrap().is_none());
    assert!(db.get_app_detail("o/protected", None).unwrap().is_some());
    assert!(db.get_app_detail("o/keep", None).unwrap().is_some());
}

#[test]
fn test_cataloged_app_icon_cycle_pinned_reset_and_l1_priority() {
    let mut cycle = AppIconCycle {
        app_id: "pingdotgg/t3code".to_string(),
        owner: "pingdotgg".to_string(),
        repo: "t3code".to_string(),
        is_cataloged: false,
        level: 5,
        l1_url: String::new(),
        l2_url: String::new(),
        l3_url: String::new(),
        l4_url: String::new(),
        selected_url: String::new(),
        cache_file: String::new(),
        updated_at: 1000,
        pinned: true,
    };

    // 1. 收录且添加官方图标时：pinned 必须重置为 false，level 切换为 1，selected_url 与 l1_url 更新为官方图
    let l1_icon = "https://example.com/t3.png";
    let was_pinned = crate::icons::merge_detail_icon(&mut cycle, 1, l1_icon, true, 2000);
    assert!(!was_pinned);
    assert!(!cycle.pinned);
    assert!(cycle.is_cataloged);
    assert_eq!(cycle.level, 1);
    assert_eq!(cycle.l1_url, l1_icon);
    assert_eq!(cycle.selected_url, l1_icon);

    // 2. 收录应用后续探测命中（如 L2 SimpleIcons）：仅填充槽位，绝不覆盖 L1 选中
    let l2_icon = "https://cdn.simpleicons.org/t3";
    let probe_pinned = crate::icons::merge_detail_icon(&mut cycle, 2, l2_icon, true, 3000);
    assert!(!probe_pinned);
    assert_eq!(cycle.level, 1);
    assert_eq!(cycle.selected_url, l1_icon);
    assert_eq!(cycle.l2_url, l2_icon);
}

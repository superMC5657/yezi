use super::Database;
use rusqlite::Result;

/// 当前 schema 版本（`PRAGMA user_version`）。
/// 破坏性迁移在 `run_migrations` 的 match 迁移链中按版本推进，已发布版本语义不可更改。
const CURRENT_USER_VERSION: i64 = 19;

/// 判定历史 `["windows"]` 记录是否属于 macOS 包体错判（`app_details` 缓存含 `.app.zip`/`.app.tar.*` 等 macOS 资产，
/// 或 `identifiers` 明确配置了 `macos` 标识且无 `windows` 标识），命中则就地纠正 `platforms`。
fn heal_poisoned_mac_platforms(
    conn: &rusqlite::Connection,
    id: &str,
    platforms: &mut Vec<String>,
    identifiers: &std::collections::HashMap<String, Vec<String>>,
) -> bool {
    if !(platforms.len() == 1 && platforms[0].eq_ignore_ascii_case("windows")) {
        return false;
    }

    let releases_json: Option<String> = conn
        .query_row(
            "SELECT releases_json FROM app_details WHERE LOWER(app_id) = LOWER(?1) LIMIT 1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .ok();
    if let Some(raw_releases) = releases_json {
        if let Ok(releases) =
            serde_json::from_str::<Vec<yezi_model::models::ReleaseAsset>>(&raw_releases)
        {
            if !releases.is_empty() {
                let deduced = yezi_assets::platforms_from_assets_with_gate(
                    &releases,
                    yezi_assets::size_gate_for_app(id, None),
                );
                let has_mac = deduced.iter().any(|p| p.eq_ignore_ascii_case("macos"));
                let has_win = deduced.iter().any(|p| p.eq_ignore_ascii_case("windows"));
                if has_mac && !has_win {
                    *platforms = deduced;
                    return true;
                }
            }
        }
    }

    let has_mac_id = identifiers.get("macos").is_some_and(|v| !v.is_empty());
    let has_win_id = identifiers.get("windows").is_some_and(|v| !v.is_empty());
    if has_mac_id && !has_win_id {
        *platforms = vec!["macos".to_string()];
        return true;
    }
    false
}

impl Database {
    pub fn init_schema(&self) -> Result<()> {
        // Both shells may open the same database. Acquire the write lock before
        // checking for missing columns so two openers cannot add the same one.
        self.with_immediate_transaction(|| self.ensure_base_schema())?;
        self.run_migrations()
    }

    fn ensure_base_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS apk_downloads (
                seq INTEGER PRIMARY KEY,
                attempt_id TEXT NOT NULL UNIQUE,
                app_id TEXT NOT NULL,
                task_json TEXT
            );
            CREATE INDEX IF NOT EXISTS apk_current ON apk_downloads(app_id)
                WHERE task_json IS NOT NULL;
            CREATE TABLE IF NOT EXISTS apk_installs (
                seq INTEGER PRIMARY KEY,
                attempt_id TEXT NOT NULL REFERENCES apk_downloads(attempt_id),
                install_id TEXT NOT NULL UNIQUE,
                package_name TEXT NOT NULL,
                active INTEGER NOT NULL,
                installed INTEGER NOT NULL DEFAULT 0,
                receipt TEXT
            );
            CREATE UNIQUE INDEX IF NOT EXISTS apk_pending_package ON apk_installs(package_name)
                WHERE active=1;
            CREATE INDEX IF NOT EXISTS apk_install_attempt ON apk_installs(attempt_id);
            CREATE TABLE IF NOT EXISTS apk_inventory (
                package_name TEXT PRIMARY KEY,
                evidence TEXT
            );
            CREATE TABLE IF NOT EXISTS installed_apps (
                app_id TEXT PRIMARY KEY,
                app_name TEXT NOT NULL,
                version TEXT NOT NULL,
                version_source TEXT NOT NULL DEFAULT 'auto',
                installed_at INTEGER NOT NULL,
                install_method TEXT NOT NULL,
                install_scope TEXT NOT NULL DEFAULT '',
                shared_import_dir TEXT,
                install_path TEXT NOT NULL,
                asset_name TEXT NOT NULL,
                asset_sha256 TEXT NOT NULL,
                uninstall_command TEXT
            );

            CREATE TABLE IF NOT EXISTS uninstall_history (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                detail TEXT NOT NULL,
                created INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS installer_evidence (
                app_id TEXT PRIMARY KEY,
                installed_at INTEGER NOT NULL,
                path TEXT NOT NULL,
                receipt TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS api_etag_cache (
                endpoint_url TEXT PRIMARY KEY,
                etag TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                last_checked_at INTEGER NOT NULL,
                repo_id TEXT
            );

            CREATE TABLE IF NOT EXISTS catalog_source_snapshots (
                url TEXT PRIMARY KEY NOT NULL,
                items_json TEXT NOT NULL,
                etag TEXT,
                trusted INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS catalog_apps (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                owner TEXT NOT NULL,
                repo TEXT NOT NULL,
                icon TEXT NOT NULL DEFAULT '',
                icon_bg TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                description_en TEXT,
                category TEXT NOT NULL,
                category_name TEXT NOT NULL,
                aliases_json TEXT NOT NULL DEFAULT '[]',
                alternatives_json TEXT NOT NULL DEFAULT '[]',
                default_version TEXT NOT NULL DEFAULT '',
                added_at TEXT,
                released_at TEXT,
                license TEXT NOT NULL DEFAULT '',
                stars INTEGER NOT NULL DEFAULT 0,
                forks INTEGER NOT NULL DEFAULT 0,
                is_verified INTEGER NOT NULL DEFAULT 0,
                homepage TEXT,
                platforms_json TEXT NOT NULL DEFAULT '[]',
                identifiers_json TEXT NOT NULL DEFAULT '{}',
                install_dirs_json TEXT NOT NULL DEFAULT '[]',
                search_subdirs_json TEXT NOT NULL DEFAULT '[]',
                publishers_json TEXT NOT NULL DEFAULT '[]',
                forge TEXT NOT NULL DEFAULT 'github',
                forge_host TEXT NOT NULL DEFAULT 'github.com',
                source_url TEXT,
                manifest_synced_at INTEGER NOT NULL DEFAULT 0,
                detail_synced_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_catalog_apps_category ON catalog_apps(category);
            CREATE INDEX IF NOT EXISTS idx_catalog_apps_stars ON catalog_apps(stars DESC);
            CREATE INDEX IF NOT EXISTS idx_catalog_apps_added_at ON catalog_apps(added_at DESC, stars DESC);
            CREATE INDEX IF NOT EXISTS idx_catalog_apps_owner_repo ON catalog_apps(owner, repo);

            CREATE TABLE IF NOT EXISTS app_details (
                app_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                owner TEXT NOT NULL,
                repo TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                description_en TEXT,
                icon TEXT NOT NULL DEFAULT '',
                icon_bg TEXT NOT NULL DEFAULT '',
                stars INTEGER NOT NULL DEFAULT 0,
                forks INTEGER NOT NULL DEFAULT 0,
                license TEXT NOT NULL DEFAULT '',
                latest_version TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'external',
                category_name TEXT NOT NULL DEFAULT '跨平台开源',
                forge TEXT NOT NULL DEFAULT 'github',
                forge_host TEXT NOT NULL DEFAULT 'github.com',
                homepage TEXT,
                platforms_json TEXT NOT NULL DEFAULT '[]',
                changelog TEXT NOT NULL DEFAULT '',
                readme_markdown TEXT NOT NULL DEFAULT '',
                readme_variants_json TEXT,
                releases_json TEXT NOT NULL DEFAULT '[]',
                cached_at INTEGER NOT NULL DEFAULT 0,
                is_private INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_app_details_cached_at ON app_details(cached_at DESC);

            CREATE TABLE IF NOT EXISTS user_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS user_favorites (
                app_id TEXT PRIMARY KEY,
                favorited_at INTEGER NOT NULL,
                is_cataloged INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS update_rules (
                app_id TEXT PRIMARY KEY,
                skipped_version TEXT,
                is_frozen INTEGER NOT NULL DEFAULT 0,
                is_hidden INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS search_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                query TEXT UNIQUE NOT NULL,
                searched_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS view_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                app_id TEXT NOT NULL,
                viewed_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_view_history_app_viewed ON view_history(app_id, viewed_at DESC);
            CREATE INDEX IF NOT EXISTS idx_view_history_viewed_at ON view_history(viewed_at DESC);

            CREATE TABLE IF NOT EXISTS host_tokens (
                host TEXT PRIMARY KEY,
                token TEXT NOT NULL,
                rate_limit_remaining INTEGER,
                rate_limit_limit INTEGER,
                rate_limit_reset INTEGER,
                updated_at INTEGER NOT NULL
            );

            -- 关注订阅表：daily 频率下 last_notified_at 保证每应用每天至多通知一次；
            -- dismissed_version/dismissed_at 记录用户已确认的提醒版本与确认时间，
            -- dismissed_version 与 last_notified_version 不同即为待处理提醒
            CREATE TABLE IF NOT EXISTS watched_apps (
                app_id TEXT PRIMARY KEY,
                added_at INTEGER NOT NULL,
                last_notified_version TEXT,
                last_notified_at INTEGER,
                is_cataloged INTEGER NOT NULL DEFAULT 0,
                dismissed_version TEXT,
                dismissed_at INTEGER
            );

            -- GitHub Star 列表本地持久化记录
            CREATE TABLE IF NOT EXISTS user_stars (
                owner TEXT NOT NULL,
                repo TEXT NOT NULL,
                starred_at INTEGER NOT NULL,
                PRIMARY KEY (owner, repo)
            );

            -- 图标缓存来源与有效性追踪表
            CREATE TABLE IF NOT EXISTS icon_cache_meta (
                cache_key TEXT PRIMARY KEY,
                remote_url TEXT NOT NULL,
                cached_at INTEGER NOT NULL
            );

            -- 刷新图标轮换状态追踪表
            CREATE TABLE IF NOT EXISTS app_icon_cycles (
                app_id TEXT PRIMARY KEY,
                owner TEXT NOT NULL,
                repo TEXT NOT NULL,
                is_cataloged INTEGER NOT NULL DEFAULT 0,
                level INTEGER NOT NULL DEFAULT 1,
                l1_url TEXT NOT NULL DEFAULT '',
                l2_url TEXT NOT NULL DEFAULT '',
                l3_url TEXT NOT NULL DEFAULT '',
                l4_url TEXT NOT NULL DEFAULT '',
                selected_url TEXT NOT NULL DEFAULT '',
                cache_file TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_icon_cycles_owner_repo ON app_icon_cycles(owner, repo);

            -- 默认关注通知频率：daily（仅缺失时填充）
            INSERT OR IGNORE INTO user_settings (key, value) VALUES ('watch_notify_frequency', 'daily');

            -- 趋势榜缓存（纯透存，后端不判 TTL）
            CREATE TABLE IF NOT EXISTS trend_board_cache (
                cache_key TEXT PRIMARY KEY,
                board TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                payload_bytes INTEGER DEFAULT 0,
                cached_at INTEGER
            );

            CREATE INDEX IF NOT EXISTS idx_trend_board_cache_board ON trend_board_cache(board);

            CREATE INDEX IF NOT EXISTS idx_trend_board_cache_cached_at ON trend_board_cache(cached_at DESC);

            -- Star 同步快照（纯透存，前端判新鲜度；owner_scope 以 `@me:` 开头的为账号私有，登出即清）
            CREATE TABLE IF NOT EXISTS starred_feed_cache (
                cache_key TEXT PRIMARY KEY,
                owner_scope TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                payload_bytes INTEGER NOT NULL DEFAULT 0,
                cached_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_starred_feed_cache_cached_at ON starred_feed_cache(cached_at DESC);

            -- 未收录应用单仓轻量富卡（ADR-0027）：与 catalog_apps / custom_apps 物理隔离，
            -- 不含收录态标注与 data: 图标；updated_at = 0 为平台预写壳（批量水合不可见）；
            -- is_private = 1 随登出清除；按 last_accessed_at 有界 LRU。
            CREATE TABLE IF NOT EXISTS repo_card_cache (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL DEFAULT '',
                owner TEXT NOT NULL,
                repo TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                description_en TEXT,
                icon TEXT NOT NULL DEFAULT '',
                icon_bg TEXT NOT NULL DEFAULT '',
                stars INTEGER NOT NULL DEFAULT 0,
                forks INTEGER NOT NULL DEFAULT 0,
                license TEXT NOT NULL DEFAULT '',
                latest_version TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'external',
                category_name TEXT NOT NULL DEFAULT '跨平台开源',
                forge TEXT NOT NULL DEFAULT 'github',
                forge_host TEXT NOT NULL DEFAULT 'github.com',
                homepage TEXT,
                platforms_json TEXT NOT NULL DEFAULT '[]',
                confirmed_other INTEGER NOT NULL DEFAULT 0,
                is_private INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                last_accessed_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_repo_card_cache_lru ON repo_card_cache(last_accessed_at ASC);

            CREATE INDEX IF NOT EXISTS idx_repo_card_cache_private ON repo_card_cache(is_private) WHERE is_private = 1;

            -- 在线搜索分页有序 id 索引快照（v: 2，纯透存，前端判新鲜度；has_private = 1 随登出清除）
            CREATE TABLE IF NOT EXISTS search_list_cache (
                cache_key TEXT PRIMARY KEY,
                norm_query TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                payload_bytes INTEGER NOT NULL DEFAULT 0,
                has_private INTEGER NOT NULL DEFAULT 0,
                cached_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_search_list_cache_cached_at ON search_list_cache(cached_at DESC);

            CREATE INDEX IF NOT EXISTS idx_search_list_cache_query ON search_list_cache(norm_query);

            -- 广场静态清单二级快照（与 catalog_apps / custom_apps 物理隔离，见 ADR-0029）
            CREATE TABLE IF NOT EXISTS launchpad_feed_cache (
                source_url TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                payload_bytes INTEGER NOT NULL DEFAULT 0,
                cached_at INTEGER NOT NULL
            );

            -- 广场讨论与脉冲状态缓存（承接实时 Discussions 计数、本人顶帖态与源仓星数，跨重启保留；登出清除 viewer_has_upvoted）
            CREATE TABLE IF NOT EXISTS launchpad_discussion_cache (
                discussion_repo TEXT NOT NULL,
                discussion_number INTEGER NOT NULL,
                node_id TEXT NOT NULL DEFAULT '',
                upvote_count INTEGER NOT NULL DEFAULT 0,
                comments_count INTEGER NOT NULL DEFAULT 0,
                viewer_has_upvoted INTEGER,
                stars INTEGER,
                forks INTEGER,
                latest_version TEXT,
                synced_at INTEGER NOT NULL,
                repo_synced_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (discussion_repo, discussion_number)
            );

            CREATE INDEX IF NOT EXISTS idx_launchpad_discussion_synced_at ON launchpad_discussion_cache(synced_at DESC);

            CREATE TABLE IF NOT EXISTS asset_cache (
                url TEXT PRIMARY KEY,
                hash TEXT NOT NULL,
                local_path TEXT NOT NULL,
                content_type TEXT NOT NULL DEFAULT '',
                size INTEGER NOT NULL DEFAULT 0,
                etag TEXT,
                last_modified TEXT,
                last_used INTEGER NOT NULL,
                expires_at INTEGER NOT NULL DEFAULT 0,
                hits INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_asset_cache_last_used ON asset_cache(last_used);

            CREATE INDEX IF NOT EXISTS idx_asset_cache_expires_at ON asset_cache(expires_at);

            CREATE INDEX IF NOT EXISTS idx_asset_cache_hash ON asset_cache(hash);

            CREATE TABLE IF NOT EXISTS asset_refs (
                hash TEXT NOT NULL,
                app_id TEXT NOT NULL,
                last_seen INTEGER NOT NULL,
                PRIMARY KEY (hash, app_id)
            );

            -- 本地自维护条目 overlay：草稿暂存 + 本地收录（ADR-0017）。
            -- id 为 canonical 小写形态（仅 GitHub `owner/repo`）；
            -- payload_json 存完整 CatalogItem；status=draft/submitted/collected
            --（已提交另存 pr_url；collected 为本地收录态，可搜可装）；
            -- `local_collected` 与 `collected` 为存储同义值，查询统一兼容匹配；
            -- archived=1 为转正（远端已收录）自动归档标记。
            CREATE TABLE IF NOT EXISTS custom_apps (
                id TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'draft',
                pr_url TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_custom_apps_archived ON custom_apps(archived);

            CREATE INDEX IF NOT EXISTS idx_custom_apps_library_id_nocase ON custom_apps(id COLLATE NOCASE) WHERE archived=0 AND status IN ('collected', 'local_collected', 'submitted');

            CREATE INDEX IF NOT EXISTS idx_custom_apps_status ON custom_apps(status);

            -- tag 为 NULL 明确表示已撤版，缺行表示尚无仓库发布证据。
            CREATE TABLE IF NOT EXISTS split_release_sources (
                app_id TEXT PRIMARY KEY,
                target TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS release_evidence (
                app_id TEXT PRIMARY KEY,
                tag TEXT,
                published_at INTEGER,
                asset_digests TEXT NOT NULL,
                missing_asset TEXT,
                is_private INTEGER NOT NULL DEFAULT 0,
                checked_at INTEGER NOT NULL
            );

            -- 本地库的公开 GitHub 元数据独立于草稿与备份，仅在库内有效。
            CREATE TABLE IF NOT EXISTS local_release_stats (
                app_id TEXT PRIMARY KEY,
                stars INTEGER NOT NULL,
                forks INTEGER NOT NULL
            );
            CREATE TRIGGER IF NOT EXISTS drop_release_stats_on_delete
            AFTER DELETE ON custom_apps BEGIN DELETE FROM local_release_stats WHERE app_id=OLD.id; END;
            CREATE TRIGGER IF NOT EXISTS drop_release_stats_on_leave
            AFTER UPDATE OF status, archived ON custom_apps
            WHEN NEW.archived <> 0 OR NEW.status NOT IN ('collected','local_collected','submitted')
            BEGIN DELETE FROM local_release_stats WHERE app_id=OLD.id; END;
            CREATE TABLE IF NOT EXISTS local_release_cache (
                app_id TEXT PRIMARY KEY,
                cycle_day TEXT NOT NULL,
                checked_at INTEGER NOT NULL,
                stars INTEGER NOT NULL,
                forks INTEGER NOT NULL,
                tag TEXT,
                released_at TEXT
            );
            CREATE TRIGGER IF NOT EXISTS drop_local_release_on_delete
            AFTER DELETE ON custom_apps BEGIN
                DELETE FROM local_release_cache WHERE app_id = OLD.id;
            END;
            CREATE TRIGGER IF NOT EXISTS drop_local_release_on_leave
            AFTER UPDATE OF status, archived ON custom_apps
            WHEN NEW.archived <> 0 OR NEW.status NOT IN ('collected', 'local_collected', 'submitted')
            BEGIN
                DELETE FROM local_release_cache WHERE app_id = OLD.id;
            END;

            -- 更新中心持久化（update-results cache）：一次手动刷新对每个已安装应用的判定快照。
            -- has_update=1 行即 UpdatesView 列表；installed_version 供读取时与当前安装版本比对过期；
            -- changelog/icon/icon_bg 透存远端回包，get_cached_updates 零网络直显。
            CREATE TABLE IF NOT EXISTS update_results (
                app_id TEXT PRIMARY KEY,
                app_name TEXT NOT NULL,
                installed_version TEXT NOT NULL,
                latest_version TEXT NOT NULL,
                has_update INTEGER NOT NULL DEFAULT 0,
                build_changed INTEGER,
                published_at INTEGER,
                changelog TEXT NOT NULL DEFAULT '',
                icon TEXT NOT NULL DEFAULT '',
                icon_bg TEXT NOT NULL DEFAULT '',
                checked_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_update_results_has_update ON update_results(has_update);

            -- 本地亲和度推荐：用户 GitHub Star / Fork / 自有仓库特征信号表
            CREATE TABLE IF NOT EXISTS user_repo_signals (
                full_name TEXT NOT NULL,
                relation TEXT NOT NULL,
                language TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                stars INTEGER NOT NULL DEFAULT 0,
                forks INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (full_name, relation)
            );

            CREATE INDEX IF NOT EXISTS idx_user_repo_signals_updated_at ON user_repo_signals(updated_at);

            -- 精选页冷启动：用户显式选择的兴趣分类（ADR-0023）
            CREATE TABLE IF NOT EXISTS user_interest_seeds (
                category TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL
            );

            -- 精选页推荐负反馈：scope = 'app'（target 为规范应用标识）| 'category'（target 为分类 key）
            CREATE TABLE IF NOT EXISTS user_feed_feedback (
                target TEXT NOT NULL,
                scope TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (target, scope)
            );

            -- GPUI 界面状态偏好存储（独立于 user_settings，不进入数据备份导入导出白名单）。
            CREATE TABLE IF NOT EXISTS ui_prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            "#,
        )?;
        // 幂等补列：缺列时按需执行 `ADD COLUMN`（`is_cataloged` 默认 0 fail-closed，启动回填按目录校准），
        // 列存在即跳过，保证任意版本启动均可自愈。
        self.ensure_column(
            "custom_apps",
            "version_token",
            "ALTER TABLE custom_apps ADD COLUMN version_token TEXT NOT NULL DEFAULT ''",
        )?;
        // 秒级时间戳不能区分同秒修改和同 ID 重建。
        self.conn.execute_batch(
            r#"
            UPDATE custom_apps SET version_token = lower(hex(randomblob(16))) WHERE version_token = '';
            -- 草稿保存和备份恢复随载荷一起写入版本。仅为未写版本的旧入口补发。
            CREATE TRIGGER IF NOT EXISTS custom_apps_insert_version
            AFTER INSERT ON custom_apps WHEN NEW.version_token = '' BEGIN
                UPDATE custom_apps SET version_token = lower(hex(randomblob(16))) WHERE id = NEW.id;
            END;
            -- 后台详情与平台补全只更新库内条目的载荷，不使用户操作失效。
            DROP TRIGGER IF EXISTS custom_apps_update_version;
            CREATE TRIGGER custom_apps_update_version
            AFTER UPDATE OF payload_json, status, pr_url, archived ON custom_apps
            WHEN NEW.version_token = OLD.version_token AND (
                OLD.status = 'draft' OR NEW.status IS NOT OLD.status
                OR NEW.pr_url IS NOT OLD.pr_url OR NEW.archived IS NOT OLD.archived
            ) BEGIN
                UPDATE custom_apps SET version_token = lower(hex(randomblob(16))) WHERE id = NEW.id;
            END;
            "#,
        )?;
        self.ensure_column(
            "catalog_apps",
            "source_url",
            "ALTER TABLE catalog_apps ADD COLUMN source_url TEXT",
        )?;
        self.ensure_column(
            "catalog_apps",
            "alternatives_json",
            "ALTER TABLE catalog_apps ADD COLUMN alternatives_json TEXT NOT NULL DEFAULT '[]'",
        )?;
        self.ensure_column(
            "catalog_apps",
            "released_at",
            "ALTER TABLE catalog_apps ADD COLUMN released_at TEXT",
        )?;
        self.ensure_column(
            "user_favorites",
            "is_cataloged",
            "ALTER TABLE user_favorites ADD COLUMN is_cataloged INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "watched_apps",
            "is_cataloged",
            "ALTER TABLE watched_apps ADD COLUMN is_cataloged INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "watched_apps",
            "dismissed_version",
            "ALTER TABLE watched_apps ADD COLUMN dismissed_version TEXT",
        )?;
        self.ensure_column(
            "watched_apps",
            "dismissed_at",
            "ALTER TABLE watched_apps ADD COLUMN dismissed_at INTEGER",
        )?;
        self.ensure_column(
            "installed_apps",
            "version_source",
            "ALTER TABLE installed_apps ADD COLUMN version_source TEXT NOT NULL DEFAULT 'auto'",
        )?;
        self.ensure_column(
            "installed_apps",
            "install_scope",
            "ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT ''",
        )?;
        self.ensure_column(
            "installed_apps",
            "shared_import_dir",
            "ALTER TABLE installed_apps ADD COLUMN shared_import_dir TEXT",
        )?;
        self.ensure_column(
            "app_details",
            "is_private",
            "ALTER TABLE app_details ADD COLUMN is_private INTEGER NOT NULL DEFAULT 0",
        )?;
        self.conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_app_details_private ON app_details(is_private) WHERE is_private = 1",
            [],
        )?;
        self.ensure_column(
            "release_evidence",
            "missing_asset",
            "ALTER TABLE release_evidence ADD COLUMN missing_asset TEXT",
        )?;
        self.ensure_column(
            "release_evidence",
            "is_private",
            "ALTER TABLE release_evidence ADD COLUMN is_private INTEGER NOT NULL DEFAULT 1",
        )?;
        self.ensure_column(
            "watched_apps",
            "notification_withdrawn",
            "ALTER TABLE watched_apps ADD COLUMN notification_withdrawn INTEGER NOT NULL DEFAULT 0",
        )?;
        self.ensure_column(
            "update_results",
            "build_changed",
            "ALTER TABLE update_results ADD COLUMN build_changed INTEGER",
        )?;
        self.ensure_column(
            "update_results",
            "published_at",
            "ALTER TABLE update_results ADD COLUMN published_at INTEGER",
        )?;
        Ok(())
    }

    /// user_version 迁移链：读取当前版本并逐版执行迁移函数，完成后写入 `CURRENT_USER_VERSION`。
    /// 基底 DDL 与幂等补列先行执行；高版本库被低版本打开时不降级版本号、不执行迁移链，仅执行幂等基底 DDL 自愈。
    fn run_migrations(&self) -> Result<()> {
        let version = self.user_version()?;
        if version > CURRENT_USER_VERSION {
            log::warn!(
                target: "app",
                "db user_version={} > supported={} (skipping migrations)",
                version,
                CURRENT_USER_VERSION
            );
            return Ok(());
        }
        for v in version..CURRENT_USER_VERSION {
            self.with_immediate_transaction(|| {
                // Another opener may have completed this step before we obtained the write lock.
                if self.user_version()? != v {
                    return Ok(());
                }
                match v {
                    0 => self.migrate_v0_to_v1()?,
                    1 => self.migrate_v1_to_v2()?,
                    2 => self.migrate_v2_to_v3()?,
                    3 => self.migrate_v3_to_v4()?,
                    4 => self.migrate_v4_to_v5()?,
                    5 => self.migrate_v5_to_v6()?,
                    6 => self.migrate_v6_to_v7()?,
                    7 => self.migrate_v7_to_v8()?,
                    8 => self.migrate_v8_to_v9()?,
                    9 => self.migrate_v9_to_v10()?,
                    10 => self.migrate_v10_to_v11()?,
                    11 => self.migrate_v11_to_v12()?,
                    12 => self.migrate_v12_to_v13()?,
                    13 => self.migrate_v13_to_v14()?,
                    14 => self.migrate_v14_to_v15()?,
                    15 => self.migrate_v15_to_v16()?,
                    16 => self.migrate_v16_to_v17()?,
                    17 => self.migrate_v17_to_v18()?,
                    18 => self.migrate_v18_to_v19()?,
                    other => {
                        return Err(rusqlite::Error::SqliteFailure(
                            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                            Some(format!(
                                "迁移链存在空洞：v{other} 无对应迁移函数（user_version={version}, CURRENT_USER_VERSION={CURRENT_USER_VERSION}），请补齐 migrate_v{other}_to_v{}",
                                other + 1
                            )),
                        ));
                    }
                }
                self.set_user_version(v + 1)
            })?;
        }
        Ok(())
    }

    /// v0 → v1 基线版本标记迁移。
    fn migrate_v0_to_v1(&self) -> Result<()> {
        Ok(())
    }

    /// v1 → v2：直接切换至 `catalog_apps` + `app_details` 双表体系，清理旧 `app_details_cache`。
    fn migrate_v1_to_v2(&self) -> Result<()> {
        self.conn
            .execute_batch("DROP TABLE IF EXISTS app_details_cache;")?;
        Ok(())
    }

    /// v2 → v3：解除 `view_history.app_id` 的 UNIQUE 约束，改为事件流水表并补齐索引。
    fn migrate_v2_to_v3(&self) -> Result<()> {
        self.conn.execute_batch(
                r#"
                CREATE TABLE view_history_new (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    app_id TEXT NOT NULL,
                    viewed_at INTEGER NOT NULL
                );
                INSERT INTO view_history_new (id, app_id, viewed_at)
                SELECT id, app_id, viewed_at FROM view_history ORDER BY id ASC;
                DROP TABLE view_history;
                ALTER TABLE view_history_new RENAME TO view_history;
                CREATE INDEX IF NOT EXISTS idx_view_history_app_viewed ON view_history(app_id, viewed_at DESC);
                CREATE INDEX IF NOT EXISTS idx_view_history_viewed_at ON view_history(viewed_at DESC);
                "#,
            )
    }

    /// v3 → v4：`update_rules` 收敛为「锁定包含跳过」——清掉已锁定规则上的跳过版本，
    /// 并删除不含任何策略的空规则行。
    fn migrate_v3_to_v4(&self) -> Result<()> {
        self.conn.execute_batch(
            "UPDATE update_rules SET skipped_version = NULL WHERE is_frozen = 1;
             DELETE FROM update_rules
             WHERE (skipped_version IS NULL OR TRIM(skipped_version) = '')
               AND is_frozen = 0 AND is_hidden = 0;",
        )
    }

    /// v4 → v5：个性化推荐拆成本地应用信息（`enable_local_affinity`）与 GitHub 用户信息
    /// （`enable_github_affinity`）两个信号源开关；GitHub 开关继承原总开关的值，
    /// 关闭过个性化推荐的用户升级后仍保持关闭。
    fn migrate_v4_to_v5(&self) -> Result<()> {
        self.conn.execute_batch(
            "INSERT OR IGNORE INTO user_settings (key, value)
             SELECT 'enable_github_affinity', value FROM user_settings
             WHERE key = 'enable_local_affinity';",
        )
    }

    /// v5 → v6：趋势榜与 Star 列表快照改为 `v: 2` 瘦 id 索引，旧 `v: 1` 富信封整表清除。
    fn migrate_v5_to_v6(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM trend_board_cache;
             DELETE FROM starred_feed_cache;",
        )
    }

    /// v7 → v8：广场清单独立快照表 `launchpad_feed_cache`（幂等建表，基底 DDL 已同步声明）。
    fn migrate_v7_to_v8(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS launchpad_feed_cache (
                source_url TEXT PRIMARY KEY,
                payload_json TEXT NOT NULL,
                payload_bytes INTEGER NOT NULL DEFAULT 0,
                cached_at INTEGER NOT NULL
            );",
        )
    }

    /// v8 → v9：广场讨论与卡片脉冲持久化表 `launchpad_discussion_cache`（幂等建表，基底 DDL 已同步声明）。
    fn migrate_v8_to_v9(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS launchpad_discussion_cache (
                discussion_repo TEXT NOT NULL,
                discussion_number INTEGER NOT NULL,
                node_id TEXT NOT NULL DEFAULT '',
                upvote_count INTEGER NOT NULL DEFAULT 0,
                comments_count INTEGER NOT NULL DEFAULT 0,
                viewer_has_upvoted INTEGER,
                stars INTEGER,
                forks INTEGER,
                latest_version TEXT,
                synced_at INTEGER NOT NULL,
                repo_synced_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (discussion_repo, discussion_number)
            );
            CREATE INDEX IF NOT EXISTS idx_launchpad_discussion_synced_at ON launchpad_discussion_cache(synced_at DESC);",
        )?;
        let has_repo_synced: bool = self
            .conn
            .prepare("SELECT 1 FROM pragma_table_info('launchpad_discussion_cache') WHERE name = 'repo_synced_at'")?
            .exists([])?;
        if !has_repo_synced {
            self.conn.execute(
                "ALTER TABLE launchpad_discussion_cache ADD COLUMN repo_synced_at INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        Ok(())
    }

    /// v9 → v10：新增独立 `ui_prefs` 键空间表（幂等建表，基底 DDL 已同步声明）。
    fn migrate_v9_to_v10(&self) -> Result<()> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ui_prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );",
        )
    }

    /// v10 → v11：幂等确保 `installed_apps.install_scope` 列与 `ui_prefs` 表同时存在。
    /// 历史 v10 数据库可能只具备其中之一（两种 v10 布局分别见 ADR-0035 与 ADR-0036），故两者都按需补齐。
    fn migrate_v10_to_v11(&self) -> Result<()> {
        self.ensure_column(
            "installed_apps",
            "install_scope",
            "ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT ''",
        )?;
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ui_prefs (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );",
        )
    }

    /// v6 → v7：校正老版本误回写的 `catalog_apps` 与 `custom_apps` 平台历史错账（如 `Maccy` 被写成 `["windows"]`），
    /// 并清除清单同步 ETag/周期缓存以便下次联网全量重对齐远端清单。
    fn migrate_v6_to_v7(&self) -> Result<()> {
        let has_catalog: bool = self
            .query_scalar_opt("SELECT 1 FROM catalog_apps LIMIT 1", [])?
            .unwrap_or(false);
        let has_custom: bool = self
            .query_scalar_opt("SELECT 1 FROM custom_apps LIMIT 1", [])?
            .unwrap_or(false);
        if !has_catalog && !has_custom {
            return Ok(());
        }

        if has_catalog {
            let seed_items: Vec<yezi_model::catalog_models::CatalogItem> =
                serde_json::from_str(crate::catalog::embedded_catalog_json()).unwrap_or_default();
            let seed_platforms: std::collections::HashMap<String, Vec<String>> = seed_items
                .into_iter()
                .filter(|item| !item.platforms.is_empty())
                .map(|item| (item.id.to_lowercase(), item.platforms))
                .collect();

            let mut stmt = self
                .conn
                .prepare("SELECT id, platforms_json, identifiers_json FROM catalog_apps")?;
            let rows: Vec<(String, String, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<Vec<_>>>()?;
            drop(stmt);

            for (id, platforms_json, identifiers_json) in rows {
                if let Some(seed_plats) = seed_platforms.get(&id.to_lowercase()) {
                    let seed_json =
                        serde_json::to_string(seed_plats).unwrap_or_else(|_| "[]".into());
                    if platforms_json != seed_json {
                        self.conn.execute(
                            "UPDATE catalog_apps SET platforms_json = ?1 WHERE id = ?2",
                            rusqlite::params![seed_json, id],
                        )?;
                    }
                    continue;
                }
                let mut platforms: Vec<String> =
                    serde_json::from_str(&platforms_json).unwrap_or_default();
                let identifiers: std::collections::HashMap<String, Vec<String>> =
                    serde_json::from_str(&identifiers_json).unwrap_or_default();
                if heal_poisoned_mac_platforms(&self.conn, &id, &mut platforms, &identifiers) {
                    let healed_json =
                        serde_json::to_string(&platforms).unwrap_or_else(|_| "[]".into());
                    self.conn.execute(
                        "UPDATE catalog_apps SET platforms_json = ?1 WHERE id = ?2",
                        rusqlite::params![healed_json, id],
                    )?;
                }
            }

            // 重置清单同步周期与 catalog.json ETag，避免升级后一直命中 304 无法拉取远端最新精校字段
            let mut urls_to_clear: Vec<String> = vec![
                yezi_model::runtime_policy::get_db_runtime_policy().default_catalog_source_url,
            ];
            for key in ["catalog_last_synced_url", "catalog_source_url"] {
                if let Some(u) = self
                    .query_scalar_opt::<String, _>(
                        "SELECT value FROM user_settings WHERE key = ?1",
                        rusqlite::params![key],
                    )?
                    .filter(|s| !s.trim().is_empty())
                {
                    urls_to_clear.push(u);
                }
            }
            for u in urls_to_clear {
                self.conn.execute(
                    "DELETE FROM api_etag_cache WHERE endpoint_url = ?1",
                    rusqlite::params![u],
                )?;
            }
            self.conn.execute(
                "DELETE FROM api_etag_cache WHERE endpoint_url LIKE '%/catalog.json'",
                [],
            )?;
            self.conn.execute(
                    "DELETE FROM user_settings WHERE key IN ('catalog_last_synced_day', 'catalog_last_synced_url')",
                    [],
                )?;
        }

        if has_custom {
            let mut stmt = self
                .conn
                .prepare("SELECT id, payload_json FROM custom_apps")?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<Vec<_>>>()?;
            drop(stmt);

            for (id, payload_json) in rows {
                let Ok(mut item) =
                    serde_json::from_str::<yezi_model::catalog_models::CatalogItem>(&payload_json)
                else {
                    continue;
                };
                if heal_poisoned_mac_platforms(
                    &self.conn,
                    &id,
                    &mut item.platforms,
                    &item.identifiers,
                ) {
                    item.added_at = None;
                    if let Ok(healed_payload) = serde_json::to_string(&item) {
                        self.conn.execute(
                            "UPDATE custom_apps SET payload_json = ?1 WHERE id = ?2",
                            rusqlite::params![healed_payload, id],
                        )?;
                    }
                }
            }
        }

        Ok(())
    }

    fn migrate_v11_to_v12(&self) -> Result<()> {
        self.conn.execute_batch(include_str!("installer_v12.sql"))
    }

    fn migrate_v12_to_v13(&self) -> Result<()> {
        self.ensure_column(
            "api_etag_cache",
            "repo_id",
            "ALTER TABLE api_etag_cache ADD COLUMN repo_id TEXT",
        )?;
        // app_details timestamps are stored as cached_at, including in historical schemas.
        // SQLite lower() only folds ASCII; use the same Unicode lowercase as model lookup keys.
        let details: Vec<(i64, String)> = self.query_vec(
            "SELECT rowid, app_id FROM app_details WHERE app_id IS NOT NULL
             ORDER BY cached_at DESC, rowid DESC",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut seen = std::collections::HashSet::with_capacity(details.len());
        let mut renames = Vec::new();
        for (rowid, id) in details {
            let key = id.to_lowercase();
            let rename = key != id;
            if !seen.insert(key.clone()) {
                self.exec_write("DELETE FROM app_details WHERE rowid = ?1", [rowid])?;
            } else if rename {
                renames.push((rowid, key));
            }
        }
        // Remove all losing primary keys before moving any winner into its canonical slot.
        for (rowid, key) in renames {
            self.exec_write(
                "UPDATE app_details SET app_id = ?1 WHERE rowid = ?2",
                rusqlite::params![key, rowid],
            )?;
        }
        let urls: Vec<String> = self.query_vec(
            "SELECT endpoint_url FROM api_etag_cache WHERE repo_id IS NULL",
            [],
            |row| row.get(0),
        )?;
        for url in urls {
            if let Some(id) = yezi_model::coord::repo_id_from_api_endpoint(&url) {
                self.exec_write(
                    "UPDATE api_etag_cache SET repo_id = ?1 WHERE endpoint_url = ?2",
                    rusqlite::params![id, url],
                )?;
            }
        }
        self.conn.execute_batch(include_str!("indexes_v13.sql"))
    }

    /// 历史更新没有可验证的发布目标，旧草稿也无法可靠区分手填与推导的平台。
    fn migrate_v18_to_v19(&self) -> Result<()> {
        self.ensure_column(
            "update_results",
            "release_target_json",
            "ALTER TABLE update_results ADD COLUMN release_target_json TEXT",
        )?;
        self.ensure_column(
            "custom_apps",
            "platforms_inferred",
            "ALTER TABLE custom_apps ADD COLUMN platforms_inferred INTEGER NOT NULL DEFAULT 0",
        )
    }

    fn migrate_v17_to_v18(&self) -> Result<()> {
        self.ensure_column(
            "catalog_apps",
            "release_repo",
            "ALTER TABLE catalog_apps ADD COLUMN release_repo TEXT",
        )?;
        self.ensure_column(
            "app_details",
            "release_json",
            "ALTER TABLE app_details ADD COLUMN release_json TEXT",
        )?;
        self.ensure_column(
            "release_evidence",
            "release_id",
            "ALTER TABLE release_evidence ADD COLUMN release_id TEXT",
        )?;
        // 旧客户端的快照可能已丢弃发布仓，首次同步必须获取完整清单。
        self.migrate_v14_to_v15()
    }

    /// GitHub README 的旧投影可能把文档引用转成 raw 图片，或把片段编码进文件名。
    /// 只重建受影响的缓存。没有原文时使正文失效，保留版本、安装包和其他离线详情。
    fn migrate_v16_to_v17(&self) -> Result<()> {
        if !self.record_exists(
            "SELECT count(*) FROM pragma_table_info('app_details')
             WHERE name IN ('readme_markdown','readme_variants_json') HAVING count(*) = 2",
            [],
        )? {
            return Ok(());
        }
        let rows: Vec<(i64,String,String)> = self.query_vec(
            "SELECT rowid, owner, repo FROM app_details
             WHERE forge = 'github' AND (instr(readme_markdown, ']: https://raw.githubusercontent.com/') > 0
                OR instr(readme_markdown, '%23gh-') > 0 OR instr(readme_markdown, '%3F') > 0)",
            [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        for (rowid, owner, repo) in rows {
            let endpoint = yezi_model::github_meta::github_readme_endpoint(&owner, &repo);
            self.exec_write(
                "UPDATE app_details SET readme_markdown = COALESCE((
                    SELECT payload_json FROM api_etag_cache WHERE endpoint_url = ?1
                 ), '') WHERE rowid = ?2",
                rusqlite::params![endpoint, rowid],
            )?;
            self.exec_write(
                "UPDATE app_details SET cached_at=0 WHERE rowid=?1 AND readme_markdown=''",
                [rowid],
            )?;
        }
        self.exec_write(
            "UPDATE app_details SET readme_variants_json=NULL
             WHERE forge='github' AND (instr(readme_variants_json, ']: https://raw.githubusercontent.com/') > 0
                OR instr(readme_variants_json, '%23gh-') > 0 OR instr(readme_variants_json, '%3F') > 0)",[])?;
        Ok(())
    }

    /// v15 → v16：Node 更新缓存没有可区分仓库标签与 npm 包版本的来源证据，
    /// 即使格式为 SemVer 也需重新核实。非 Node 的缓存仍可离线使用。
    fn migrate_v15_to_v16(&self) -> Result<()> {
        if !self.record_exists(
            "SELECT 1 FROM pragma_table_info('installed_apps') WHERE name='install_method'",
            [],
        )? {
            return Ok(());
        }
        let cached: Vec<(String, String)> = self.query_vec(
            "SELECT i.app_id, i.install_method FROM installed_apps i
             JOIN update_results u ON u.app_id = i.app_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        for (id, method) in cached {
            if yezi_model::is_node_pm_install_method(&method) {
                self.exec_write("DELETE FROM update_results WHERE app_id = ?1", [id])?;
            }
        }
        Ok(())
    }

    /// v14 → v15：已存的清单快照不含 `released_at`，且 304 不会补上它；
    /// 清除 ETag 与同步日标记，使下次启动完整拉取一次。
    fn migrate_v14_to_v15(&self) -> Result<()> {
        self.conn.execute_batch(
            "UPDATE catalog_source_snapshots SET etag = NULL, conditional_ready = 0;
             DELETE FROM user_settings WHERE key = 'catalog_last_synced_day';",
        )
    }

    fn migrate_v13_to_v14(&self) -> Result<()> {
        self.ensure_column(
            "app_details",
            "summary_platforms_json",
            "ALTER TABLE app_details ADD COLUMN summary_platforms_json TEXT",
        )?;
        self.ensure_column(
            "catalog_source_snapshots",
            "conditional_ready",
            "ALTER TABLE catalog_source_snapshots ADD COLUMN conditional_ready INTEGER NOT NULL DEFAULT 0",
        )?;
        self.conn.execute_batch(
            "CREATE TRIGGER catalog_snapshot_condition_invalidated
                AFTER UPDATE OF items_json, etag, trusted ON catalog_source_snapshots
                WHEN OLD.conditional_ready <> 0 BEGIN
                    UPDATE catalog_source_snapshots SET conditional_ready=0 WHERE url=NEW.url;
                END;
             CREATE TABLE launchpad_feed_baselines (
                feed_key TEXT NOT NULL REFERENCES launchpad_feed_cache(source_url) ON DELETE CASCADE,
                item_order INTEGER NOT NULL,
                repo_id TEXT,
                discussion_repo TEXT NOT NULL,
                discussion_number INTEGER NOT NULL,
                node_id TEXT NOT NULL,
                base_upvotes INTEGER NOT NULL,
                base_comments INTEGER,
                base_stars INTEGER NOT NULL,
                base_forks INTEGER NOT NULL,
                latest_version TEXT,
                PRIMARY KEY (feed_key, item_order)
             );
             CREATE INDEX idx_launchpad_feed_baselines_discussion
                ON launchpad_feed_baselines(feed_key, discussion_repo, discussion_number);
             CREATE INDEX idx_launchpad_feed_baselines_repo
                ON launchpad_feed_baselines(feed_key, repo_id);"
        )?;
        self.backfill_detail_summary_platforms()?;
        self.backfill_launchpad_feed_baselines()
    }

    /// 读 `PRAGMA user_version`（迁移链与 schema 迁移测试共用读口）。
    pub(crate) fn user_version(&self) -> Result<i64> {
        self.conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
    }

    /// 盖章 user_version（值为内部版本常量，无外部输入拼接面）。
    fn set_user_version(&self, v: i64) -> Result<()> {
        self.conn
            .execute_batch(&format!("PRAGMA user_version = {v};"))
    }

    /// 轻量列迁移：缺列时执行 `ADD COLUMN`，列存在即跳过。
    /// `table`/`column`/`ddl` 均为内部常量，不拼接外部输入。
    fn ensure_column(&self, table: &str, column: &str, ddl: &str) -> Result<()> {
        let exists: bool = self
            .query_scalar_opt(
                "SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2",
                rusqlite::params![table, column],
            )?
            .unwrap_or(false);
        if !exists {
            self.conn.execute(ddl, [])?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod schema_migration_tests;

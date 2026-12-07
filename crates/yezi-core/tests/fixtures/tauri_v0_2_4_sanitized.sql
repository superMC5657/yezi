-- Sanitized Tauri v0.2.4 (main @ 3ce119d) yezi.db schema and representative domain data.
-- Used by crates/yezi-core/tests/tauri_upgrade_bridge.rs to verify seamless upgrade compatibility.

CREATE TABLE IF NOT EXISTS installed_apps (
    app_id TEXT PRIMARY KEY,
    app_name TEXT NOT NULL,
    version TEXT NOT NULL,
    version_source TEXT NOT NULL DEFAULT 'auto',
    installed_at INTEGER NOT NULL,
    install_method TEXT NOT NULL,
    install_scope TEXT NOT NULL DEFAULT '',
    install_path TEXT NOT NULL,
    asset_name TEXT NOT NULL,
    asset_sha256 TEXT NOT NULL,
    uninstall_command TEXT
);
CREATE TABLE IF NOT EXISTS api_etag_cache (
    endpoint_url TEXT PRIMARY KEY,
    etag TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    last_checked_at INTEGER NOT NULL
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
    manifest_synced_at INTEGER NOT NULL DEFAULT 0,
    detail_synced_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);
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
CREATE TABLE IF NOT EXISTS host_tokens (
    host TEXT PRIMARY KEY,
    token TEXT NOT NULL,
    rate_limit_remaining INTEGER,
    rate_limit_limit INTEGER,
    rate_limit_reset INTEGER,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS watched_apps (
    app_id TEXT PRIMARY KEY,
    added_at INTEGER NOT NULL,
    last_notified_version TEXT,
    last_notified_at INTEGER,
    is_cataloged INTEGER NOT NULL DEFAULT 0,
    dismissed_version TEXT,
    dismissed_at INTEGER
);
CREATE TABLE IF NOT EXISTS user_stars (
    owner TEXT NOT NULL,
    repo TEXT NOT NULL,
    starred_at INTEGER NOT NULL,
    PRIMARY KEY (owner, repo)
);
CREATE TABLE IF NOT EXISTS icon_cache_meta (
    cache_key TEXT PRIMARY KEY,
    remote_url TEXT NOT NULL,
    cached_at INTEGER NOT NULL
);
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
CREATE TABLE IF NOT EXISTS trend_board_cache (
    cache_key TEXT PRIMARY KEY,
    board TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    payload_bytes INTEGER DEFAULT 0,
    cached_at INTEGER
);
CREATE TABLE IF NOT EXISTS starred_feed_cache (
    cache_key TEXT PRIMARY KEY,
    owner_scope TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    payload_bytes INTEGER NOT NULL DEFAULT 0,
    cached_at INTEGER NOT NULL
);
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
CREATE TABLE IF NOT EXISTS search_list_cache (
    cache_key TEXT PRIMARY KEY,
    norm_query TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    payload_bytes INTEGER NOT NULL DEFAULT 0,
    has_private INTEGER NOT NULL DEFAULT 0,
    cached_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS launchpad_feed_cache (
    source_url TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    payload_bytes INTEGER NOT NULL DEFAULT 0,
    cached_at INTEGER NOT NULL
);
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
CREATE TABLE IF NOT EXISTS asset_refs (
    hash TEXT NOT NULL,
    app_id TEXT NOT NULL,
    last_seen INTEGER NOT NULL,
    PRIMARY KEY (hash, app_id)
);
CREATE TABLE IF NOT EXISTS custom_apps (
    id TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    pr_url TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS update_results (
    app_id TEXT PRIMARY KEY,
    app_name TEXT NOT NULL,
    installed_version TEXT NOT NULL,
    latest_version TEXT NOT NULL,
    has_update INTEGER NOT NULL DEFAULT 0,
    changelog TEXT NOT NULL DEFAULT '',
    icon TEXT NOT NULL DEFAULT '',
    icon_bg TEXT NOT NULL DEFAULT '',
    checked_at INTEGER NOT NULL
);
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
CREATE TABLE IF NOT EXISTS user_interest_seeds (
    category TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS user_feed_feedback (
    target TEXT NOT NULL,
    scope TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (target, scope)
);

PRAGMA user_version = 10;

INSERT INTO catalog_apps (id, name, owner, repo, description, category, category_name, default_version, license, stars, forks, is_verified, platforms_json)
VALUES ('localsend/localsend', 'LocalSend', 'localsend', 'localsend', 'Share files to nearby devices', 'network', '网络工具', '1.15.0', 'MIT', 55000, 3000, 1, '["windows","macos","linux"]');

INSERT INTO installed_apps (app_id, app_name, version, version_source, installed_at, install_method, install_scope, install_path, asset_name, asset_sha256, uninstall_command)
VALUES
('localsend/localsend', 'LocalSend', '1.15.0', 'auto', 1733000000, 'nsis', 'user', '.', 'LocalSend-1.15.0-windows-x86-64.exe', 'deadbeef', NULL),
('rustdesk/rustdesk', 'RustDesk', '1.3.0', 'manual', 1733000100, 'portable_zip', '', '.', 'rustdesk-1.3.0.zip', 'cafebabe', NULL);

INSERT INTO user_favorites (app_id, favorited_at, is_cataloged) VALUES
('localsend/localsend', 1733000200, 1),
('acme/uncataloged-tool', 1733000300, 0);

INSERT INTO watched_apps (app_id, added_at, last_notified_version, last_notified_at, is_cataloged, dismissed_version, dismissed_at)
VALUES ('astral-sh/uv', 1733000400, '0.5.0', 1733000500, 1, NULL, NULL);

INSERT INTO custom_apps (id, payload_json, status, pr_url, created_at, updated_at, archived) VALUES
('acme/draft-app', '{"id":"acme/draft-app","name":"DraftApp","owner":"acme","repo":"draft-app","icon":"","icon_bg":"#111111","description":"DraftApp description","category":"dev","category_name":"开发工具","aliases":[],"default_version":"1.0.0","license":"MIT","stars":42,"forks":3,"is_verified":false,"platforms":["windows","linux"]}', 'draft', NULL, 1733000600, 1733000600, 0),
('acme/local-app', '{"id":"acme/local-app","name":"LocalApp","owner":"acme","repo":"local-app","icon":"","icon_bg":"#111111","description":"LocalApp description","category":"dev","category_name":"开发工具","aliases":[],"default_version":"1.0.0","license":"MIT","stars":42,"forks":3,"is_verified":false,"platforms":["windows","linux"]}', 'collected', NULL, 1733000600, 1733000600, 0),
('acme/submitted-app', '{"id":"acme/submitted-app","name":"SubmittedApp","owner":"acme","repo":"submitted-app","icon":"","icon_bg":"#111111","description":"SubmittedApp description","category":"dev","category_name":"开发工具","aliases":[],"default_version":"1.0.0","license":"MIT","stars":42,"forks":3,"is_verified":false,"platforms":["windows","linux"]}', 'submitted', 'https://github.com/superMC5657/yezi-catalog/issues/999', 1733000600, 1733000600, 0);

INSERT INTO user_settings (key, value) VALUES
('detail_cache_ttl_minutes', '120'),
('watch_notify_frequency', 'daily'),
('active_mirror', 'gh-proxy'),
('theme', 'dark'),
('language', 'zh-CN'),
('github_oauth_token', 'gho_sanitized_fixture_token'),
('github_oauth_user', '{"login":"fixture-user","avatar_url":"https://avatars.githubusercontent.com/u/1?v=4","has_list_scope":true,"has_org_scope":true,"is_expired":false}');

INSERT INTO update_rules (app_id, skipped_version, is_frozen, is_hidden, updated_at) VALUES
('localsend/localsend', '1.15.1', 0, 0, 1733000700),
('rustdesk/rustdesk', NULL, 1, 0, 1733000800),
('acme/hidden-app', NULL, 0, 1, 1733000900);

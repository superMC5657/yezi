-- Tables and rows common to databases created by YeZi 0.3.0 and 0.3.1.
CREATE TABLE uninstall_history (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    detail TEXT NOT NULL,
    created INTEGER NOT NULL
);
CREATE TABLE installed_apps (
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
CREATE TABLE user_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE custom_apps (
    id TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft',
    pr_url TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0
);
INSERT INTO "custom_apps" VALUES('demo/draft','{"id":"demo/draft","name":"Draft","owner":"demo","repo":"draft","icon":"","icon_bg":"","description":"text","category":"tool","category_name":"Tool","platforms":[],"aliases":[],"default_version":"1","license":"MIT","stars":0,"forks":0,"is_verified":false}','draft',NULL,1,2,0);
INSERT INTO "installed_apps" VALUES('demo/tool','Tool','1.0','auto',11,'portable_zip','','private/tool','tool.zip','',NULL);
INSERT INTO "user_settings" VALUES('watch_notify_frequency','daily');
INSERT INTO "user_settings" VALUES('download_dir','private/download');

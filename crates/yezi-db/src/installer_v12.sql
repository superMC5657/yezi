-- Active instances are independent of timestamps and user-editable app data.
CREATE TABLE IF NOT EXISTS installation_instances (
    app_id TEXT PRIMARY KEY,
    installation_id TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
    generation INTEGER NOT NULL DEFAULT 1,
    preview_epoch INTEGER NOT NULL DEFAULT 0,
    layout TEXT NOT NULL DEFAULT 'unknown',
    ownership TEXT NOT NULL DEFAULT 'unknown',
    file_proof TEXT,
    removal_grant TEXT
);
INSERT OR IGNORE INTO installation_instances(app_id) SELECT app_id FROM installed_apps;

-- Existing v11 evidence remains readable, but cannot acquire a new binding by migration.
CREATE TABLE IF NOT EXISTS receipt_bindings (
    app_id TEXT PRIMARY KEY, installation_id TEXT NOT NULL, generation INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS lifecycle_operations (
    id TEXT PRIMARY KEY, app_id TEXT NOT NULL, installation_id TEXT NOT NULL,
    generation INTEGER NOT NULL, kind TEXT NOT NULL, snapshot TEXT NOT NULL,
    status TEXT NOT NULL, created INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE TABLE IF NOT EXISTS installation_revisions (
    app_id TEXT PRIMARY KEY, revision INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS backup_bindings (
    backup_id TEXT PRIMARY KEY, scan_id TEXT NOT NULL, installation_id TEXT NOT NULL,
    size_bytes INTEGER NOT NULL, status TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS uninstall_history_page ON uninstall_history(created DESC, id DESC);

CREATE TRIGGER IF NOT EXISTS installation_added AFTER INSERT ON installed_apps BEGIN
    INSERT INTO installation_instances(app_id) VALUES(NEW.app_id);
    INSERT INTO installation_revisions VALUES(NEW.app_id,1)
    ON CONFLICT(app_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER IF NOT EXISTS installation_changed AFTER UPDATE ON installed_apps BEGIN
    UPDATE installation_instances SET generation=generation+1, preview_epoch=preview_epoch+1,
        removal_grant=NULL WHERE app_id=NEW.app_id;
    INSERT INTO installation_revisions VALUES(NEW.app_id,1)
    ON CONFLICT(app_id) DO UPDATE SET revision=revision+1;
END;
CREATE TRIGGER IF NOT EXISTS installation_ended AFTER DELETE ON installed_apps BEGIN
    DELETE FROM installation_instances WHERE app_id=OLD.app_id;
    DELETE FROM installer_evidence WHERE app_id=OLD.app_id;
    DELETE FROM receipt_bindings WHERE app_id=OLD.app_id;
    DELETE FROM update_results WHERE app_id=OLD.app_id;
    INSERT INTO installation_revisions VALUES(OLD.app_id,1)
    ON CONFLICT(app_id) DO UPDATE SET revision=revision+1;
END;

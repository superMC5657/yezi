CREATE INDEX IF NOT EXISTS idx_api_etag_last_checked ON api_etag_cache(last_checked_at);
CREATE INDEX IF NOT EXISTS idx_api_etag_repo_id ON api_etag_cache(repo_id);
CREATE INDEX IF NOT EXISTS idx_user_repo_signals_relation ON user_repo_signals(relation);
CREATE INDEX IF NOT EXISTS idx_lifecycle_ops_app_kind_status ON lifecycle_operations(app_id,kind,status);
CREATE INDEX IF NOT EXISTS idx_catalog_apps_source_url ON catalog_apps(source_url);
CREATE INDEX IF NOT EXISTS idx_user_feed_feedback_created ON user_feed_feedback(created_at);

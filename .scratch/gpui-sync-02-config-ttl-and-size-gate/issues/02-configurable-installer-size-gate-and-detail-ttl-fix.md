# Issue 02: 可配置 500KB 安装包体积门禁与 `detail_cache_ttl_minutes` 兜底修复

Status: resolved
Blocked by: —

## Summary

在 `config.toml` 引入可配置的 `[limits].installer_min_size_kb = 500` 取代硬编码 `ONE_MB_BYTES`，并移除 `db/schema.rs` 中向 `user_settings` 预插 `'60'` 的语句，使空库或未修改过设置的安装能真正遵循 `config.toml [cache].detail_ttl_minutes`。

## Scope

- Allowed to modify:
  - `config.toml`
  - `crates/yezi-core/src/config/schema.rs`
  - `crates/yezi-core/src/release_assets/{mod.rs,context.rs,single.rs,eval_tests.rs}`
  - `crates/yezi-core/src/github/detail_assets.rs`
  - `crates/yezi-core/src/services/catalog_detail.rs`（仅注释同步）
  - `crates/yezi-core/src/db/schema.rs`
  - `crates/yezi-core/src/db/tests.rs`
- Do not modify:
  - `crates/yezi-gpui/**`

## Implementation Details

1. **可配置安装包体积门禁（对标 `fa279c1c` + `f1840dce`）**：
   - 根 `config.toml` `[limits]` 段新增 `installer_min_size_kb = 500`。
   - `config/schema.rs::LimitsConfig` 新增 `#[serde(default = "default_installer_min_size_kb")] pub installer_min_size_kb: u64`（默认 `500`）与 `pub fn installer_min_size_bytes(&self) -> u64 { self.installer_min_size_kb.saturating_mul(1024) }`。
   - `release_assets/context.rs::SizeGate` 新增 `allows_with_min(self, size_bytes: u64, min_bytes: u64) -> bool`，`allows(self, size_bytes: u64)` 从 `config::get_project_config().limits.installer_min_size_bytes()` 读取阈值。
   - `release_assets/single.rs` 与 `release_assets/mod.rs` 移除 `ONE_MB_BYTES`，`is_valid_installer_asset` 改为复用 `SizeGate::Strict.allows(size_bytes)`。
   - `release_assets/eval_tests.rs` 与 `github/detail_assets.rs` 新增轻量 Windows 安装包（如 620KB）放行及自定义门禁边界单测（含 `min_bytes == 0` 仍拦截 0 字节空包）。
2. **修复 `detail_cache_ttl_minutes` DB 默认种子阻塞配置兜底（对标 `f1840dce:src-tauri/src/db/schema.rs`）**：
   - 删除 `crates/yezi-core/src/db/schema.rs` `init_schema` 中的：
     ```sql
     INSERT OR IGNORE INTO user_settings (key, value) VALUES ('detail_cache_ttl_minutes', '60');
     ```
   - 验证 `Database::get_detail_cache_ttl_minutes()` 在无记录时返回 `default_detail_cache_ttl_minutes()`（即 `config.toml [cache].detail_ttl_minutes`），写入显式值后优先返回数据库值。

## Acceptance Criteria

- [x] `ONE_MB_BYTES` 彻底移除；默认 `500KB` 门禁下 620KB 安装包被识别为有效资产，`<= 500KB` 占位包被拦截，`AllowUnknownZero` 仍放行 `0` 字节 GitLab 链接；
- [x] 全新初始化的 `Database` 中 `user_settings` 不预置 `detail_cache_ttl_minutes`，`get_detail_cache_ttl_minutes()` 直接回落至 `config.toml` 配置值；
- [x] `cargo test -p yezi-core release_assets::`、`cargo test -p yezi-core github::detail_assets`、`cargo test -p yezi-core db::` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `56c3d17`, `fbd3e42`.

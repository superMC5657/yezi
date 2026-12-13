# Issue 01: 用户 `config.toml` 覆写模板生成、条件重定基与解锁 `catalog.submit_issue_url`

Status: resolved
Blocked by: —

## Summary

移植 `fa279c1c` 与 `f1840dce` 的配置层改进：
1. 实现 `render_user_config_template` 与 `ensure_user_config_file`，在启动时自动向用户配置目录生成全注释的可覆写模板（剔除 `[compile_locks]` 与所有锁定段/键，含 GPUI 的 `app` 与 `updater`）；
2. 引入 `override_guard::load_external_config`，仅当外部 `config.toml` 显式声明且未锁定 `catalog.local_path` 时才将其相对路径锚定到配置目录；
3. 从根 `config.toml` 的 `[compile_locks].locked` 移除 `"catalog.submit_issue_url"` 并同步 `docs/adr/0034-unified-config-layering-and-compile-locks.md`。

## Scope

- Allowed to modify:
  - `config.toml`
  - `crates/yezi-core/src/config/mod.rs`
  - `crates/yezi-core/src/config/override_guard.rs`
  - `crates/yezi-core/src/config/schema.rs`
  - `crates/yezi-core/src/config/tests.rs`
  - `crates/yezi-core/src/runtime.rs`
  - `crates/yezi-gpui/src/main.rs`
  - `docs/adr/0034-unified-config-layering-and-compile-locks.md`
- Do not modify:
  - `crates/yezi-core/src/release_assets/**`（归 Issue 02）
  - `crates/yezi-core/src/db/schema.rs`（归 Issue 02）

## Implementation Details

1. **参考基线**：对标 `git show fa279c1c -- src-tauri/src/config/{mod.rs,override_guard.rs,tests.rs}` 与 `git show f1840dce -- src-tauri/config.toml docs/adr/0034-*.md`。
2. **模板渲染与安全落盘（`config/mod.rs`）**：
   - 新增 `render_user_config_template(embedded: &str, locked: &[String]) -> String`，正确处理多行数组（`bracket_delta`）、注释块、`[compile_locks]` 剔除与段/键级锁定剔除（自动剔除 GPUI 的 `[app]` 与 `[updater]` 多行 endpoints）。
   - 新增 `ensure_user_config_file_in(dir: &Path)` 与 `ensure_user_config_file()`：以 `OpenOptions::new().write(true).create_new(true)` 独占创建，避免覆盖已有用户配置；I/O 失败经 `push_startup_warning` 记录且不中断启动。
   - 在 `crates/yezi-gpui/src/main.rs` 紧随 `app_dirs::migrate_legacy_dirs` 之后调用 `ensure_user_config_file()`（注意：仅作用于默认配置目录，测试显式传入 `BootstrapOptions.data_dir` 时不得污染宿主配置目录）。
3. **条件 `catalog.local_path` 重定基（`config/override_guard.rs` & `config/mod.rs`）**：
   - 新增 `load_external_config(content, config_dir, compiled)`，返回合并且经过 `sanitize_external_overrides` 的 `ProjectConfig`；仅当 `has_explicit_local_path && !is_path_locked(..., "catalog.local_path")` 时才调用 `effective.catalog.rebase_local_path(dir)`。
   - `config/mod.rs::load_runtime_config` 改为调用 `load_external_config`，移除原来无条件的 `rebase_local_path`。
4. **解锁 `catalog.submit_issue_url`**：
   - 从根 `config.toml` 的 `[compile_locks].locked` 移除 `"catalog.submit_issue_url"`，更新注释。
   - 保留 `[app]` 与 `[updater]` 在锁定清单中；同步 `docs/adr/0034-unified-config-layering-and-compile-locks.md` 说明。

## Acceptance Criteria

- [x] `render_user_config_template` 生成的模板可被 `toml::from_str` 解析为空表、不含 `[compile_locks]`/`[app]`/`[updater]`/`[license_gate]`/`[launchpad]`/`[trends]`/`[site]`，且包含可覆写的 `# submit_issue_url = ...`；
- [x] `ensure_user_config_file_in` 对不存在目录能建目录写文件，对已存在文件零覆写；
- [x] 外部 `config.toml` 未显式写 `catalog.local_path` 时保持编译期默认相对路径不被重定基；显式声明且未锁定时正确锚定至 `config_dir`；
- [x] `cargo test -p yezi-core config::` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `56c3d17`, `fbd3e42`.

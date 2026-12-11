# Issue 01: 领域模型、SQLite v11 双分支兼容迁移与 Windows PE 嗅探

Status: resolved
Blocked by: —

## Summary

引入统一安装引擎的基础领域类型（`InstallMode`、`InstallScope`、`InstalledApp.install_scope`），以 **SQLite `v11`** 安全消解 `main` 与 `gpui` 在 `user_version = 10` 上的迁移冲突，并移植 Windows 单文件便携 `.exe` 分类与 PE 二进制特征嗅探模块 `installer/pe_sniff.rs`。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/models.rs`
  - `crates/yezi-core/src/db/schema.rs`
  - `crates/yezi-core/src/db/schema_tests.rs`
  - `crates/yezi-core/src/db/apps.rs`
  - `crates/yezi-core/src/db/tests.rs`
  - `crates/yezi-core/src/installer/mod.rs`
  - `crates/yezi-core/src/installer/pe_sniff.rs`（新建）
  - `crates/yezi-core/src/installer/managed.rs`、`managed_tests.rs`、`version_probe.rs`、`userdata/tests.rs`（补全 `install_scope` 字段初始化）
  - `crates/yezi-core/src/release_assets/{mod,context,rank,single,checksum,vocab,eval_tests}.rs`
  - `crates/yezi-core/tests/tauri_upgrade_bridge.rs`
- Do not modify:
  - `crates/yezi-gpui/**`（留待 Issue 06 对齐；若新增字段有 `#[serde(default)]` 且结构体字面量受影响，仅在确有编译需求时做最小字段补齐或优先为 `InstalledApp` 保持向后兼容构造）

## Implementation Details

1. **领域模型扩展（对标 `6d14c8ad:src-tauri/src/models.rs` & `installer/mod.rs`）**：
   - 在 `models.rs` 定义强类型 `InstallMode`（`Install` / `Update`，支持 `serde` 小写序列化）与 `InstallScope`（`YeziPortable` / `CustomDir` / `SharedBinDir` / `SystemManaged` / `ExternalPm` / `Unknown` 等，严格对齐 `main` `6d14c8ad` 口径，空字符串映射为默认/未知）。
   - 在 `InstalledApp` 增加 `#[serde(default)] pub install_scope: String`（或强类型封装，确保与既有 JSON 备份及 SQLite 读写兼容，严格对齐 `6d14c8ad:src-tauri/src/models.rs`）。
   - 更新 `db/apps.rs` 的读写 SQL（`SELECT` / `INSERT OR REPLACE` / `UPDATE`）覆盖 `install_scope` 字段。
2. **SQLite `v10 → v11` 双分支安全迁移（关键差异点）**：
   - `CURRENT_USER_VERSION` 从 `10` 提升至 **`11`**。
   - `init_schema` 基底 DDL 同时保留 `ui_prefs` 表与 `installed_apps.install_scope TEXT NOT NULL DEFAULT ''`，并保留 `ensure_column("installed_apps", "install_scope", "ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT ''")`。
   - 保留 `migrate_v9_to_v10` 创建 `ui_prefs`，新增 `migrate_v10_to_v11` 幂等确保 `installed_apps.install_scope` 列与 `ui_prefs` 表均存在。
   - 在 `db/schema_tests.rs` 与 `tests/tauri_upgrade_bridge.rs` 覆盖三条迁移路径：
     - `v9`（Tauri v0.2.4 夹具）→ `v11`
     - `v10`（模拟 Tauri v0.2.5–v0.2.7：已有 `install_scope`、无 `ui_prefs`）→ `v11`
     - `v10`（模拟 GPUI preview：已有 `ui_prefs`、无 `install_scope`）→ `v11`
3. **Windows 跨平台上下文 `PortableBinary` 分类与 PE 嗅探（对标 `6d14c8ad:src-tauri/src/release_assets/*` & `installer/pe_sniff.rs`）**：
   - 同步 `release_assets/{context,rank,single,checksum,vocab,mod}.rs` 的两阶段 `.exe` 消歧逻辑（识别单体便携 `.exe` vs 安装向导 `setup_exe`）。
   - 新建 `crates/yezi-core/src/installer/pe_sniff.rs`，对已下载的 `.exe` 头部与资源段执行 PE 嗅探（NSIS / Inno / WiX / Squirrel / MSI 打包壳签名与 CUI/GUI 子系统识别），并提供覆盖全部特征的单测。

## Acceptance Criteria

- [x] `cargo test -p yezi-core db::`、`cargo test -p yezi-core release_assets::`、`cargo test -p yezi-core installer::pe_sniff` 与 `cargo test -p yezi-core --test tauri_upgrade_bridge` 全部通过；
- [x] `v9`、`v10-main`、`v10-gpui` 三种存量库均可无损迁移到 `v11`，且 `install_scope` 与 `ui_prefs` 均可正常读写；
- [x] `pe_sniff` 正确区分 NSIS/Inno/InstallShield/CUI 单体工具 `.exe` 并有单元测试锁定边界。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).

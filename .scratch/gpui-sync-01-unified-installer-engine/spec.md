# Feature Spec: 统一安装与原地更新引擎同步（Unified Installer & In-Place Update Engine）

> 状态：Ready for Implementation
> 对标 `main` 提交：`df4630dd`、`9d098a38`、`6d14c8ad`（`v0.2.5`，原 `.scratch/045-unified-installer-update-engine/`；其中 `f2e18129` 已先行合入 zip-slip 守卫）
> 关联契约：`CONTEXT.md`（构建资产、已安装应用、我的应用、便携版应用、SHA-256 完整性校验、存量应用管理、自定义扫描路径、Node 全局包、规范应用标识；D1–D5）、ADR-0004、ADR-0010、ADR-0022、ADR-0028、ADR-0033、ADR-0035（见 `gpui-sync-05` 编号消歧）

---

## 1. 现状与缺口

`gpui` 分支目前仍停留在分叉基线 `3ce119d` 的旧安装架构（`crates/yezi-core/src/installer/executor*.rs` + `services/installer_{install,download,uninstall}.rs`），缺失 `main` 在 `v0.2.5` 落地的统一安装与原地更新引擎：

1. **更新忽略既有安装位置与形态**：`services/installer_install.rs` 仅特判 `NodePm`，其余更新未读取现有 `InstalledApp` 记录，直接落入默认 `yezi-apps` 目录并覆盖 `install_path`；更新选包未做形态亲和，便携/单文件应用易被 `setup_exe` 误抢占。
2. **Windows 单文件便携 `.exe` 误判**：`release_assets/single.rs` 将所有 `.exe` 归为 `AssetKind::SetupExe`，且缺少 PE 安装器签名与 CUI 子系统嗅探（`installer/pe_sniff.rs`）。
3. **共享目录与便携配置保护缺失**：裸 CLI 目录（如 `D:\bin\`、`~/.local/bin/`）与便携专属目录未区分，整目录替换缺少 `.yezi-manifest.json` 保留用户数据，且缺少 Scoop / Homebrew 外部包管理器目录保护。
4. **跨平台执行器缺口**：Windows `.msix` 与 CLI 快捷方式策略未收口；macOS 仍硬编码 `/Applications` 且未按目标 `.app` 原地替换；Linux `install_appimage` 仍在下载目录阻塞启动 AppImage 且 `rpm` 使用 `-i` 而非 `-U`。
5. **模块分散**：安装/下载/卸载编排散落在 `services/installer_*.rs`（`services/scanner.rs` 反向耦合 `services/installer_uninstall.rs`），未收口为 `installer/{plan,inplace,portable,platform/*,engine,download,uninstall}.rs`。
6. **跨分支特有风险 — SQLite `user_version = 10` 冲突**：
   - `main` 在 `df4630dd` 中用 `v9 → v10` 为 `installed_apps` 添加 `install_scope` 列；
   - `gpui` 在 Group 1 中用 `v9 → v10` 创建了 `ui_prefs` 表；
   - 若直接沿用 `v10`，从 Tauri `v0.2.5–v0.2.7`（已有 `user_version = 10` 和 `install_scope`，无 `ui_prefs`）或现有 GPUI preview（已有 `user_version = 10` 和 `ui_prefs`，无 `install_scope`）升级都会漏迁移。

---

## 2. 架构与迁移决策

1. **双分支兼容的 SQLite `v11` 迁移策略**：
   - 将 `crates/yezi-core/src/db/schema.rs` 的 `CURRENT_USER_VERSION` 推进至 **`11`**。
   - 基底 DDL（`init_schema`）同时包含 `installed_apps.install_scope TEXT NOT NULL DEFAULT ''` 与 `CREATE TABLE IF NOT EXISTS ui_prefs (...)`，并对存量表调用幂等 `ensure_column("installed_apps", "install_scope", ...)`。
   - 保留 `migrate_v9_to_v10`（建 `ui_prefs`），新增幂等 `migrate_v10_to_v11` 同时保证 `installed_apps.install_scope` 列与 `ui_prefs` 表均存在。
   - 在 `crates/yezi-core/tests/tauri_upgrade_bridge.rs` 补充 3 路径升级验证：`v9`（Tauri v0.2.4）→ `v11`、`v10-main`（Tauri v0.2.5–v0.2.7）→ `v11`、`v10-gpui`（GPUI preview）→ `v11`。
2. **完整移植 `main` 最终态（含 `9d098a38` 审查修复与 `6d14c8ad` 路径分隔符/zip-slip 守卫）**：
   - 直接对标 `git show 6d14c8ad:src-tauri/src/installer/...` 与 `release_assets/...` 的稳定终态，避免重演中间缺陷；同时保留 `gpui` 特有的无 Tauri 事件发射（`CoreEvent::DownloadProgress`、`AppState.emit`、`DownloadRegistry` 终态快照、无 `AppHandle` 依赖）。
3. **GPUI 端强类型 `InstallMode` 透传**：
   - `InstallerFacade::install_app` 新增 `mode: Option<InstallMode>` 参数（强类型枚举，无需字符串解析），`AppStore::install_app_with_options`、`update_all_apps` 与 `InstallConfirmDialog` 重试上下文统一透传 `InstallMode::Install` / `InstallMode::Update`。
   - 不迁移已移除的 `src/demo/` 与 Tauri IPC 命名测试。

---

## 3. 工单拆分与依赖拓扑

```text
[01 领域模型、DB v11 双分支迁移与 PE 嗅探]
                  │
                  ▼
[02 跨平台安装/更新规划器与资产亲和]
                  │
        ┌─────────┴─────────┐
        ▼                   ▼
[03 原子原地落盘与    [04 Windows/macOS/Linux
    便携清单元数据]        跨平台执行器]
        └─────────┬─────────┘
                  ▼
[05 InstallerEngine/Download/Uninstall 收口与服务瘦身]
                  │
                  ▼
[06 GPUI AppStore 更新模式透传与回归测试]
```

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [领域模型、SQLite v11 双分支兼容迁移与 Windows PE 嗅探](./issues/01-domain-model-db-v11-migration-and-exe-classification.md) | — | `ready-for-agent` |
| `02` | [统一安装/更新规划器与资产形态亲和选包](./issues/02-install-update-planner-and-asset-affinity.md) | `01` | `ready-for-agent` |
| `03` | [原子原地落盘引擎与便携清单数据保留](./issues/03-atomic-inplace-placement-and-portable-manifest.md) | `02` | `ready-for-agent` |
| `04` | [Windows / macOS / Linux 跨平台安装与更新执行器](./issues/04-cross-platform-executors-windows-macos-linux.md) | `02`, `03` | `ready-for-agent` |
| `05` | [统一引擎、下载/卸载收口与 `services/installer_*` 瘦身](./issues/05-installer-engine-download-uninstall-and-thin-services.md) | `03`, `04` | `ready-for-agent` |
| `06` | [GPUI 前端 `InstallMode` 透传、门禁重试与回归测试](./issues/06-gpui-update-mode-wiring-and-regression-tests.md) | `05` | `ready-for-agent` |

---

## 4. 整体验收标准

- 单体便携应用（如 `jbgit.exe`）、自定义目录便携包、macOS `.app`（含 `~/Applications` 降级）与 Linux AppImage 在「更新」模式下全部原地替换，不产生 `yezi-apps` 重复副本，不误删用户便携配置文件；
- Scoop / Homebrew 托管路径在更新与卸载时受到保护，不被破坏性覆盖或删目录；
- `yezi.db` 从 `v9`（Tauri v0.2.4）、`v10-main`（Tauri v0.2.5–v0.2.7）与 `v10-gpui`（GPUI preview）均幂等升级至 `v11`，`install_scope` 与 `ui_prefs` 无损共存；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全部通过。

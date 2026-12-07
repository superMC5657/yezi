# Issue 03: stable 通道切换与 Tauri→GPUI 升级桥验证

Status: ready-for-human
Blocked by: 02

## Summary

验证并（经维护者决定后）执行 `[app].channel = "stable"`：GPUI 版使用与 Tauri 版相同的数据目录、`yezi://` 协议、安装身份与 `latest*.json` 清单，从而让 Tauri 版用户经其内置 `tauri-plugin-updater` 无感升级到 GPUI 版。切换会让 `main` 分支的 Tauri 发布与 GPUI 发布争用同一清单，因此是否切换、何时切换由维护者决定；本 Issue 的验证部分可先行完成。

## Scope

- Allowed to modify:
  - `config.toml`（`[app].channel`）
  - `packaging/windows/installer.nsi`（仅为兼容 Tauri updater 参数所需的修正）
  - `.github/workflows/release-gpui.yml`（stable 发布开关）
  - `crates/yezi-core/tests/fixtures/**`（Tauri 时期数据库夹具）
- Do not modify:
  - `main` 分支任何内容

## Implementation Details

1. **数据兼容**：取一份 Tauri 版真实 `yezi.db`（脱敏后作为夹具），在 `stable` 通道 bootstrap 并断言已装应用、收藏、关注、草稿、设置、OAuth 会话、规则全部可读；GPUI 分支若新增了数据库迁移，须验证 Tauri 版在迁移后的库上仍能启动（或在 ADR-0035 中声明单向不可回退）。
2. **Windows 升级桥**：在装有最新 Tauri 版的机器上，用指向 GPUI stable 产物的本地/私有清单触发 Tauri 内置更新，确认：Tauri updater 传给安装器的参数被 GPUI NSIS 接受、覆盖安装到原目录、卸载项不重复、`yezi://` 注册指向新 `yezi.exe`、开机自启 Run 键仍有效、启动后读取原数据。
3. **macOS / Linux 升级桥**：同法验证 `.app.tar.gz` 原子替换与 AppImage 替换；`.deb` 包名一致可覆盖安装。
4. **切换执行（需维护者确认）**：`[app].channel = "stable"`、`release-gpui.yml` 改为写 `latest*.json` 并去掉 pre-release 标记；同步告知 `main` 分支停止向同一清单发布或改用其他清单。

## Acceptance Criteria

- [x] Tauri 时期数据库夹具在 `stable` bootstrap 下全部领域数据可读（自动化测试）。
- [ ] Windows / macOS / Linux 升级桥手测结果逐项记录于 `## Comments`（含 Tauri 版本号、GPUI 版本号、参数、截图或日志片段）。
- [ ] 维护者在 `## Comments` 明确记录「切换 / 暂不切换」决定；若切换，`config.toml` 与 `release-gpui.yml` 已更新。

## Comments

- 已新增脱敏 Tauri v0.2.4 数据库夹具 `crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.{sql,db}`（严格对齐 `main:src-tauri/src/db/schema.rs` `user_version = 10`）与集成测试 `crates/yezi-core/tests/tauri_upgrade_bridge.rs`，验证已装应用、收藏（含未收录）、关注与通知、草稿/本地收录/已提交、设置、OAuth 会话、更新规则全部可读，且 `ui_prefs` 幂等建表兼容。
- 经核对 `main` 与 `gpui` 的 `schema.rs` 差异：双方均维持 `CURRENT_USER_VERSION = 10`，`main` 的 `installed_apps.install_scope` 与 `gpui` 的 `ui_prefs` 互不冲突，双向启动兼容。
- `[app].channel` 保持 `"preview"`，等待维护者实机验证升级桥并决定是否切换 `"stable"`。

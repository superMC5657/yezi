# Issue 04: Preview Self-Update 404, Release CI Guard & `v0.2.4` DB Fixture

Status: resolved
Batch: Batch 2 (CI/CD, Config Schema & DB Fixture)
Severity: Critical (S-28, S-29, G6-a3, G6-c1, G6-c4, G6-c8)
Exclusive Files:
- `config.toml`
- `.github/workflows/release-gpui.yml`
- `crates/yezi-core/src/config/schema.rs`
- `crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.sql`
- `crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.db`
- `crates/yezi-core/tests/tauri_upgrade_bridge.rs`

## Findings

1. **[CRITICAL] Preview 自更新端点必然 404**（S-28, G6-c1）
   - `config.toml:119-122` & `crates/yezi-core/src/config/schema.rs:498-503` 指向 `/releases/latest/download/latest-preview*.json`，但 `.github/workflows/release-gpui.yml:289` 以 `--prerelease` 发布；GitHub `/releases/latest/` 永不解析 prerelease。
2. **Stable 发版触发与 `workflow_dispatch` 通道撕裂，且缺少 preview-on-stable 防护**（S-29, G6-c4）
   - `.github/workflows/release-gpui.yml:11, 18-25, 105-106, 187-214, 286-290`：仅匹配 `gpui-v*` 阻塞 `xtask` 的 `v*` 正式 tag；`workflow_dispatch` 下 `build` 读 `config.toml` 而 `publish` 读 `inputs.channel`，可能把 `preview` 二进制发到 `stable`（`--latest`）。
3. **`tauri_v0_2_4_sanitized.{sql,db}` 与升级测试跳过真实 `v9 → v10` 迁移及 `stable` 通道测试**（G6-a3, G6-c8）
   - 真实 Tauri v0.2.4（`3ce119d`）为 `user_version = 9` 且无 `install_scope`。
   - 当前夹具（`crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.sql:1, 11, 274`）误将 `main` 后续提交的 `install_scope` 与 `PRAGMA user_version = 10;` 写入夹具，导致 `crates/yezi-core/tests/tauri_upgrade_bridge.rs:19-25` 跳过了真实 `v9 → v10` 迁移验证，且测试运行在编译锁定的 `preview` 通道下未测 `stable` bootstrap。

## Acceptance Criteria

- [x] 修正 Preview 通道自更新端点策略（例如由固定 tag release 如 `/releases/download/gpui-preview-latest/latest-preview*.json` 或在 CI 同步维护稳定可达的 preview 清单地址，确保 `config.toml` 与 `release-gpui.yml` 一致且不 404）。
- [x] 修复 `.github/workflows/release-gpui.yml`：支持受控的正式发布 tag 与 `workflow_dispatch`，强制构建产物通道与发布通道一致校验，严禁将 `preview` 编译产物发布到 `stable` / `--latest`。
- [x] 按真实 `3ce119d`（`v0.2.4`）重写 `tauri_v0_2_4_sanitized.sql`（去除 `install_scope`，设 `PRAGMA user_version = 9;`）并重新生成 `tauri_v0_2_4_sanitized.db`。
- [x] 扩展 `tauri_upgrade_bridge.rs` 覆盖 `v9 → v10` 真实迁移、全领域数据完整性、以及模拟 `stable` 数据目录路径/配置发现的测试断言。
- [x] `cargo test -p yezi-core --test tauri_upgrade_bridge` 与 `cargo test -p yezi-core` 全部通过；若本机安装 `actionlint` 则通过工作流校验。

## Comments

- 改动：`config.toml` 与 `schema.rs` 默认值中 preview 端点改为固定 tag `/releases/download/gpui-preview-latest/latest-preview*.json`；`release-gpui.yml` 新增 `resolve` job：由 tag 推导通道（`gpui-v*` → preview、`v*` → stable，push 同时监听两种 tag；`workflow_dispatch` 只收 tag，去掉独立 channel 输入），并校验 `config.toml [app].channel` 及 `[workspace.package].version`；各 build job 复核编译通道并写入标记，publish 逐平台核对标记，`--latest` 仅允许 `v*` + stable；preview 发版后把 `latest-preview*.json` 同步到固定 release `gpui-preview-latest`。
- 夹具：`tauri_v0_2_4_sanitized.sql` 的基底 DDL 逐字取自 `3ce119d` `init_schema`（无 `install_scope`、无 `ui_prefs`，`PRAGMA user_version = 9`），补充 search/view history 数据，并用 sqlite3 重新生成 `.db`。
- 测试：`tauri_upgrade_bridge.rs` 断言迁移前为 v9，迁移后为 v10 并已创建 `ui_prefs`，覆盖 9 个数据领域；新增 stable 用例（读取根 `config.toml` 并切到 stable：标识 `com.yezi.app`、稳定端点、preview 端点不经过 `/releases/latest/`；在 `<tmp>/com.yezi.app` 上原地升级且不创建 preview 目录）。
- 验证：`cargo fmt --all -- --check`、`cargo test -p yezi-core --test tauri_upgrade_bridge`（2 passed）、`cargo test -p yezi-core`（1049 passed）、`cargo clippy --workspace --all-targets -- -D warnings` 均通过；YAML 用 PyYAML 解析通过。环境限制：本机无 `actionlint`，未做工作流 lint。

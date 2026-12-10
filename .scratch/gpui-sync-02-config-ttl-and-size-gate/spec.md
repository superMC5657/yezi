# Feature Spec: 配置覆写模板自动生成、安装包 500KB 门禁、TTL 兜底修复与测试解耦

> 状态：Ready for Implementation
> 对标 `main` 提交：`fa279c1c`、`f1840dce`、`75eb5895`（部分配置与测试清理）
> 关联契约：`CONTEXT.md`（统一配置中枢、缓存生存时效、构建资产）、ADR-0007、ADR-0034

---

## 1. 现状与缺口

对比 `main`（`fa279c1c` + `f1840dce`），`gpui` 分支在配置分层、资产体积门禁、详情缓存 TTL 兜底与测试健壮性上存在四处明确缺口：

1. **缺少用户配置覆写模板自动生成与条件 `local_path` 重定基**：
   - `gpui` 启动时不会在用户配置目录自动生成全注释的 `config.toml` 覆写模板（`ensure_user_config_file` / `render_user_config_template`），普通用户缺乏可发现的覆写入口；
   - `crates/yezi-core/src/config/mod.rs` 在读取外部 `config.toml` 后无条件调用 `effective.catalog.rebase_local_path(config_dir)`——当外部文件未显式声明 `catalog.local_path` 时，会把编译期默认的 `"catalog.json"` 错误重定基到用户配置目录。
2. **`catalog.submit_issue_url` 仍被 `[compile_locks]` 锁定**：
   - 根 `config.toml` 的 `[compile_locks].locked` 仍包含 `"catalog.submit_issue_url"`，导致社区分支或用户无法通过外部 `config.toml` 覆写收录申请 Issue 地址（`main` 已解锁并保留 `https://` 无凭据防呆校验）。
3. **安装包体积门禁仍硬编码为 `1MB`（`ONE_MB_BYTES`），且 `detail_cache_ttl_minutes` DB 种子阻塞配置兜底**：
   - 620KB 等轻量原生 Windows 安装包（如 `WinThumbsPreloader-1.0.1-setup.exe`）被 `ONE_MB_BYTES` 误拒；`config.toml` 缺少 `[limits].installer_min_size_kb = 500`；
   - `crates/yezi-core/src/db/schema.rs` 仍在 `init_schema` 中执行 `INSERT OR IGNORE INTO user_settings (key, value) VALUES ('detail_cache_ttl_minutes', '60');`，导致全新数据库永远命中数据库里的 `'60'`，使 `config.toml [cache].detail_ttl_minutes` 兜底失效。
4. **单元测试硬编码 `config.toml` 字面量**：
   - 大量测试直接断言 `gh-proxy.com`、`37` 条协议、`https://github.com/superMC5657/...` 或 `500_000` 等字面量，修改 `config.toml` 会引发成片无关单测失败。

---

## 2. 设计要点（结合 `gpui` 分支特性）

1. **模板渲染兼容 `gpui` 特有锁定段**：
   - `gpui` 的根 `config.toml` 比 `main` 多出 `[app]` 与 `[updater]` 两个编译期锁定段（`locked = ["app", "license_gate", "launchpad", "trends", "site", "updater"]`，移除 `"catalog.submit_issue_url"`）。
   - `render_user_config_template` 会自动跳过 `[compile_locks]` 及所有位于 `locked` 中的段（含 `[app]`、`[updater]` 与多行数组值），生成的用户模板绝不包含锁定段且全行注释，既不冻结未来基线也不触发启动告警。
2. **启动期受控生成模板**：
   - 在 `crates/yezi-gpui/src/main.rs`（以及 `CoreRuntime::bootstrap` 非测试覆盖场景，或尊重 `YEZI_DATA_DIR` / `BootstrapOptions.data_dir`）独占创建用户目录 `config.toml` 模板（`create_new(true)`，已存在则绝不覆盖，失败仅记启动告警不中断启动）。
3. **可配置体积门禁与详情 TTL 兜底**：
   - `config.toml [limits]` 增加 `installer_min_size_kb = 500`；`LimitsConfig::installer_min_size_bytes()` 取代 `ONE_MB_BYTES`；`SizeGate::{allows, allows_with_min}` 统一服务于 `release_assets` 与 `github/detail_assets.rs`。
   - 移除 `db/schema.rs` 中对 `detail_cache_ttl_minutes` 的 `INSERT OR IGNORE`，使 `Database::get_detail_cache_ttl_minutes()` 在用户未显式设置时真正回落至 `config.toml [cache].detail_ttl_minutes`。

---

## 3. 工单拆解与依赖

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [用户 `config.toml` 覆写模板生成、条件重定基与解锁 `catalog.submit_issue_url`](./issues/01-user-config-template-and-conditional-rebase.md) | — | `ready-for-agent` |
| `02` | [可配置 500KB 安装包体积门禁与 `detail_cache_ttl_minutes` 兜底修复](./issues/02-configurable-installer-size-gate-and-detail-ttl-fix.md) | — | `ready-for-agent` |
| `03` | [全仓测试与 `config.toml` 字面量解耦](./issues/03-decouple-config-toml-test-literals.md) | `01`, `02` | `ready-for-agent` |

---

## 4. 整体验收标准

- 首次启动在用户配置目录自动生成全注释的 `config.toml` 覆写模板，且不含 `[compile_locks]`、`[app]`、`[updater]` 等锁定段；已有用户文件不被覆盖；
- `catalog.submit_issue_url` 可经外部 `config.toml` 覆写并受 `https://` 无凭据校验约束；
- 620KB 安装包通过 `500KB` 默认门禁，≤500KB 占位包被拒绝，空数据库正确继承 `[cache].detail_ttl_minutes`；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全部通过。

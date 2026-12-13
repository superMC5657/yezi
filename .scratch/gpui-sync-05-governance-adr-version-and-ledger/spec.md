# Feature Spec: 跨分支治理收口（ADR 编号消歧、版本对齐、对照账本与全量回归验证）

> 状态：Implemented
> 对标 `main` 基线：`75eb5895`（`v0.2.7`）
> 前置依赖：`gpui-sync-01`、`gpui-sync-02`、`gpui-sync-03`、`gpui-sync-04`
> 关联契约：`CONTEXT.md`、`AGENTS.md`、`docs/adr/`、`.scratch/gpui-migration/{map,parity-ledger}.md`、`.scratch/README.md`

---

## 1. 现状与治理缺口

在 `gpui` 分支与 `main` 分支并行演进期间（`b9820787..75eb5895`，`v0.2.4 → v0.2.7`），除功能与架构代码差异外，还积累了三类跨分支治理漂移：

1. **ADR-0035 编号冲突**：
   - `main` 分支于 `v0.2.5`（`df4630dd`）正式发布了 `docs/adr/0035-unified-installer-and-inplace-update-engine.md`；
   - `gpui` 分支于 Group 6（`066d2c7e`）独立发布了 `docs/adr/0035-gpui-native-frontend-architecture.md`；
   - 两个分支使用同一编号指向完全不同的架构决策，未来合流或交叉引用将产生歧义。
2. **版本号与对照账本滞后**：
   - `gpui` 分支根 `Cargo.toml` 仍为 `version = "0.2.4"`（`main` 已发布 `v0.2.5`、`v0.2.6`、`v0.2.7`）；
   - `.scratch/gpui-migration/parity-ledger.md` §7 停留在 `03e3ce4`（仅记录了 `045` 部分前端差异，缺失后续 `v0.2.5` 尾单、`v0.2.6`、`v0.2.7` 全部条目）；
   - `.scratch/README.md` 索引停留在 `#44`，未收录 `gpui-sync-01..05` 同步专题与 `ccb0e752`/`44f74c19` 已合入状态。
3. **升级桥与全量门禁待最终签收**：
   - `crates/yezi-core/tests/tauri_upgrade_bridge.rs` 需最终验证 Tauri `v0.2.4`（`v9`）、Tauri `v0.2.5–v0.2.7`（`v10-main`）与 GPUI preview（`v10-gpui`）三路径升级到 `v11` 的端到端兼容性；
   - 四个业务 Spec 全部落地后需执行完整工作区格式、Clippy、全量单测与死链检查。

---

## 2. 治理决策

1. **ADR 编号对齐方案（推荐）**：
   - 将 `gpui` 独有的 `docs/adr/0035-gpui-native-frontend-architecture.md` 重编号为 **`docs/adr/0036-gpui-native-frontend-architecture.md`**；
   - 将 `main` 的 **`docs/adr/0035-unified-installer-and-inplace-update-engine.md`** 原号迁入并按 `yezi-core` / `yezi-gpui` 路径及 SQLite `v11` 双分支迁移动态同步描述；
   - 使 `ADR-0001` 至 `ADR-0035` 在 `main` 与 `gpui` 两个分支保持 1:1 严格对齐，彻底消除编号分叉（全文仅涉及 `docs/adr/0001`、`CONTEXT.md`、`.scratch/gpui-migration/map.md` 等极少量文档引用）。
2. **版本对齐**：
   - 使用 `cargo xtask bump 0.2.7`（或同步 `Cargo.toml` / `Cargo.lock`）将 `gpui` 工作区版本对齐至 `0.2.7`（通道 `[app].channel` 保持 `"preview"` 不变，待维护者按既有 cutover 决策切换）。

---

## 3. 工单拆解与依赖

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [ADR-0035/0036 编号消歧与 `CONTEXT.md` 同步](./issues/01-resolve-adr-0035-collision-and-sync-context.md) | `gpui-sync-01/05`, `gpui-sync-04/01` | `resolved` |
| `02` | [工作区版本对齐 `0.2.7`、对照账本与 `.scratch/README.md` 刷新](./issues/02-sync-workspace-version-and-parity-ledger.md) | `01`, `gpui-sync-01/06`, `gpui-sync-02/03`, `gpui-sync-03/04`, `gpui-sync-04/03` | `resolved` |
| `03` | [全工作区门禁回归与多版本升级桥最终签收](./issues/03-full-workspace-regression-and-upgrade-bridge-verification.md) | `02` | `resolved` |

---

## 4. 整体验收标准

- `docs/adr/0001..0035` 与 `main` 编号完全一致，`docs/adr/0036-gpui-native-frontend-architecture.md` 全部站内引用零死链；
- `Cargo.toml` 版本对齐 `0.2.7`（`[app].channel` 保持 `"preview"`），`parity-ledger.md` §7 对标 SHA 刷新至 `75eb5895`（`v0.2.7`）且全表零未处理缺口；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 100% 通过。

---

## 5. 最终签收记录（2026-12-11）

- **ADR 编号与零死链**：`docs/adr/0001..0035` 与 `main` 1:1 对齐，`docs/adr/0036-gpui-native-frontend-architecture.md`、`CONTEXT.md`、`.scratch/gpui-migration/map.md` 与 `.scratch/README.md`（116 处相对链接）零死链，`rg -n "0035-gpui-native-frontend-architecture" ...` 返回空。
- **版本与账本对齐**：`Cargo.toml` / `Cargo.lock` 经 `cargo xtask bump 0.2.7` 对齐至 `0.2.7`；`config.toml` `[app].channel` 保持 `"preview"`；`parity-ledger.md` 覆盖至 `main` `75eb5895`（`v0.2.7`，13 / 13 提交全部闭环，零 `todo` 行）；`gpui-sync-01..05` 全部 5 份 Spec 与 19 份工单已标注 `Implemented` / `resolved`。
- **工作区门禁验证**：
  - `cargo fmt --all -- --check`：通过（退出码 0）
  - `cargo clippy --workspace --all-targets -- -D warnings`：通过（退出码 0）
  - `cargo test --workspace`：通过（退出码 0；`xtask` 8 passed、`yezi-core` lib 1101 passed / 3 ignored、`tauri_upgrade_bridge` 5 passed 覆盖 `v9`/`v10-main`/`v10-gpui` → `v11`、`yezi-gpui` 222 passed 含全部 5 项静态架构与 i18n 守卫测试，合计 1336 passed / 0 failed）。

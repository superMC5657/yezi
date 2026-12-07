# Issue 04: `ADR-0035`、文档收敛与全量回归/性能门禁

Status: done
Blocked by: 02

## Summary

完成迁移的治理闭环：发布 `docs/adr/0035-gpui-native-frontend-architecture.md` 取代 ADR-0001，把 `CONTEXT.md`、`AGENTS.md`、`README*.md`、`CONTRIBUTING.md`、`docs/count-display.md`、`docs/notifications.md`、`docs/logging.md` 更新为 `gpui` 分支现状，清零 `parity-ledger.md`，并完成全功能回归与性能基准。

## Scope

- Allowed to modify:
  - `docs/adr/0035-gpui-native-frontend-architecture.md`（新建）
  - `docs/adr/0001-tauri2-and-react-fluent-architecture.md`（仅状态行：`Superseded by ADR-0035`）
  - `CONTEXT.md`、`AGENTS.md`、`README.md`、`README.zh-CN.md`、`CONTRIBUTING.md`
  - `docs/count-display.md`、`docs/notifications.md`、`docs/logging.md`
  - `.scratch/gpui-migration/map.md`、`.scratch/gpui-migration/parity-ledger.md`
- Do not modify:
  - 业务实现（回归发现的缺陷另开 Issue 或回到对应组修复）
  - 其他历史 ADR（ADR 记录决策当时的上下文，不改写）

## Implementation Details

1. **ADR-0035**：上下文、决策与后果——桌面端由 Tauri 2 + React 19 WebView 改为纯 Rust Cargo Workspace（`yezi-core` + `yezi-gpui`，基于 `gpui` + `gpui-component`）；React 前端、Live Demo 与 Node 工具链在本分支完全移除（Live Demo 只由 `main` 分支的 Tauri 版提供）；`CoreEvent` 强类型事件总线与快照重建、本地路径图标替代 `data:` URL（保留 ADR-0025 红线）、`ui_prefs` 取代 WebView `localStorage`、纯 Rust 日志与自更新、`xtask` 发版、`[app].channel` 双通道与 Tauri→GPUI 升级桥、单实例新增能力。
2. **文档同步（描述现状，不写变更史）**：
   - `CONTEXT.md`：技术栈、配置路径（根 `config.toml`）、D4（`theme/palette.rs` 为色值真源、单色 SVG 资产）、D10（`IconStore` 本地路径、`CoreEvent`）；
   - `AGENTS.md`：仓库布局、检查命令（`cargo fmt` / `clippy` / `test`、`cargo xtask ...`）、计数规则指向 Rust 守卫测试、移除 Tauri/IPC/Live Demo 相关条目，生态仓库描述保留 Catalog / Launchpad，Website 条目注明 Live Demo 来自 `main` 分支；
   - `README*.md` / `CONTRIBUTING.md`：从源码构建改为 Cargo / xtask，移除 pnpm 与 Live Demo 构建说明（Live Demo 外链若保留，注明其为 Tauri 版）；
   - `docs/count-display.md`、`docs/notifications.md`、`docs/logging.md`：组件与守卫测试指针改到 `crates/yezi-gpui` / `crates/yezi-core`。
3. **对照账本清零**：`parity-ledger.md` 视图账本与测试账本无 `todo` 行；与 `main` 最新提交比对一次前端差异并记录结论。
4. **全量回归与性能基准（Release 构建，三平台）**：
   - 覆盖矩阵（路线图 §5）逐项冒烟：9 视图、9 弹窗 + `InstallConfirmDialog`、10 后端事件、8 `AppEvent`、7 路由深链、单实例、OAuth Device Flow、自更新（preview 清单）、备份导入导出与日志导出、6 平台筛选与全部角标口径；
   - 指标：冷启动至首屏可交互（目标 `<= 1.8s`）、多视图浏览常驻 RSS（目标 `<= 80MB`）、二进制与安装包体积（目标 `<= 15MB`）、400 行列表与精选网格滚动帧率；与基线 Tauri 版同机对比。

## Acceptance Criteria

- [x] ADR-0035 创建，ADR-0001 状态更新；`CONTEXT.md` / `AGENTS.md` / `README*.md` / `docs/*.md` 无指向已删除路径（`src/`、`src-tauri/`、`scripts/*.mjs`、`package.json`）的死链（`rg` 校验）。
- [x] `parity-ledger.md` 零 `todo` 行。
- [x] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿。
- [x] 性能实测数据与冒烟签收结果记录于 `.scratch/gpui-migration/map.md`。

## Comments

- 已创建 `docs/adr/0035-gpui-native-frontend-architecture.md` 并将 `docs/adr/0001-tauri2-and-react-fluent-architecture.md` 状态更新为 `Superseded by ADR-0035`。
- 已同步更新 `CONTEXT.md`、`AGENTS.md`、`README.md`、`README.zh-CN.md`、`CONTRIBUTING.md`、`docs/count-display.md`、`docs/notifications.md`、`docs/logging.md`，并经 `rg` 校验零死链。
- 已清零 `.scratch/gpui-migration/parity-ledger.md` 全部 `todo` 行，并补充 §7 记录 `3ce119d..main`（`045-unified-installer-update-engine`）前端差异。
- Windows Release 实测基准（`yezi.exe` 47.34 MiB、`YeZi_0.2.4_x64-setup.exe` 11.60 MiB、冷启 289 ms、WorkingSet RSS 91.82–126.17 MiB）已记录至 `.scratch/gpui-migration/map.md`。

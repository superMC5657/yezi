# ADR-0038 双客户端的工作区布局

- 状态：已采纳
- 日期：2026-12-14
- 关联：[ADR-0037](0037-unified-core-workspace-and-layered-crates.md)

## 决策

两个桌面应用位于 `apps/tauri` 与 `apps/gpui`。Tauri 的 React 源码、Demo、Vite/Vitest 配置和 Rust 桥接层一起维护。GPUI 自有的界面图标随应用维护。共享后端留在 `crates/`，两个应用仅依赖 `yezi-core` 提供的业务接口。

根 Cargo 工作区统一解析依赖和产品版本，两个壳仍为默认成员。开发单端用 `cargo ... -p yezi-gpui` 或 `pnpm tauri ...`。根 pnpm 工作区只包含 Tauri 应用，根脚本负责转发和版本管理。应用的 Web 构建输出为 `apps/tauri/dist`，Rust 产物位于根 `target`。

品牌 SVG 母版位于 `assets/brand/`，两端共用 `assets/brand/icons/` 下的平台图标。产品默认配置位于 `config/config.toml`，离线种子位于 `assets/data/catalog.json`，共享校验样例位于 `tests/fixtures/`。客户端无需读取另一个客户端的构建产物。

## 验证

架构测试校验两端依赖、Tauri 桥接文件白名单和品牌图标路径。单包测试检查各自的依赖组合，全工作区测试检查共同构建时的兼容性。发布沿用独立标签、更新通道及安装身份。

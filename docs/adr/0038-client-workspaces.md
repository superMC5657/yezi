# ADR-0038 桌面与移动客户端的工作区布局

- 状态：已采纳
- 日期：2026-12-14
- 关联：[ADR-0037](0037-unified-core-workspace-and-layered-crates.md)

## 决策

两个桌面应用位于 `apps/tauri` 与 `apps/gpui`。Tauri 的 React 源码、Demo、Vite/Vitest 配置和 Rust 桥接层一起维护。GPUI 自有的界面图标随应用维护。共享后端留在 `crates/`，两个应用仅依赖 `yezi-core` 提供的业务接口。

根 Cargo 工作区统一解析依赖和产品版本，只有两个桌面壳是默认成员。开发单端用 `cargo ... -p yezi-gpui` 或 `pnpm tauri ...`。根 pnpm 工作区包含 `apps/tauri` 和 `apps/mobile`，根开发、打包与发布脚本保持桌面目标。Web 构建分别输出到各自的 `dist`，Rust 产物共享 Cargo 目标目录。

Android 使用 `apps/mobile/src-tauri`（`yezi-mobile`）。在 `apps/mobile` 运行 `pnpm exec tauri android ...`。原生工程、Gradle 包装器、Kotlin 源码与 Rust 桥一起入库。宿主工作区测试无需 Android SDK。身份、图标与目录约定见 [ADR-0044](0044-android-shell.md)。

品牌 SVG 母版位于 `assets/brand/`，两端共用 `assets/brand/icons/` 下的平台图标。产品默认配置位于 `config/yezi.toml`，离线种子位于 `assets/data/catalog.json`，共享校验样例位于 `tests/fixtures/`。客户端无需读取另一个客户端的构建产物。

## 验证

架构测试校验两端依赖、Tauri 桥接文件白名单和品牌图标路径。单包测试检查各自的依赖组合，全工作区测试检查共同构建时的兼容性。发布沿用独立标签、更新通道及安装身份。

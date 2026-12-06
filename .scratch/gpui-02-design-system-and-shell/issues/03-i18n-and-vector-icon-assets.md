# Issue 03: 双语国际化（`crates/yezi-gpui/locales/*.json`）与单色矢量 SVG 资产体系

Status: done
Blocked by: 01

## Summary

让 `crates/yezi-gpui` 编译期嵌入 Group 1 Issue 01 迁入的 `crates/yezi-gpui/locales/zh-CN.json` 与 `en-US.json`（基线 1,285 行全量文案）作为唯一翻译真源，支持嵌套键点分查询与 `{{var}}` 模板插值及实时语言切换；同时建立 GPUI `AssetSource` 统一托管品牌新芽图标（ADR-0032）、全平台标识图标与全站 Lucide 风格单色矢量 SVG。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/i18n.rs`（新建）
  - `crates/yezi-gpui/src/assets.rs`（新建）
  - `crates/yezi-gpui/assets/icons/**`（新建：单色 SVG 图标资产，含品牌图标、平台图标与全部功能图标）
  - `crates/yezi-gpui/src/main.rs`（向 GPUI `Application::with_assets` 注册 `YeziAssets`）
- Do not modify:
  - `crates/yezi-gpui/locales/*.json`（仅允许新增 GPUI 专属键或删除确认失效的 WebView 专属键；`main` 分支的文案修改经重命名检测合并进来，删除键须在 PR 描述列出）

## Implementation Details

1. **单一真源双语 i18n（`crates/yezi-gpui/src/i18n.rs`）**：
   - 使用 `include_str!("../locales/zh-CN.json")` 与 `include_str!("../locales/en-US.json")` 编译期嵌入两套 JSON，启动时扁平化索引为 `HashMap<String, String>`（如 `"nav.groups.discovery"` -> `"发现"`）；
   - 定义 `Locale` 枚举（`ZhCn` / `EnUs`，实现从设置字符串 `"zh-CN"` / `"en-US"` 双向转换）并注册为 GPUI `Global`（或 `AppStore` 字段）；
   - 提供便捷查询接口：
     - `t(locale, key) -> &str`（缺失键回退英文再回退原 key，并在 debug 模式记录 warn 日志）；
     - `t_args(locale, key, &[("count", &n.to_string()), ...]) -> String`（精准替换 `{{name}}` 占位符）；
     - 复用 `get_app_description(summary, locale)` 辅助（英文环境优先 `description_en`，回退 `description`）。
   - 移植基线 `countDisplay.test.ts` 的文案检查为 Rust 单测：验证 `zh-CN.json` 与 `en-US.json` 键集 100% 对等，且不存在被括号包裹的单个计数插值（如 `({{count}})`、`（{{count}}）`）；该测试即 `AGENTS.md` 计数规则的强制点；
   - i18next 复数后缀（`_one` / `_other`）若在基线文案中出现，`t_args` 按 `count` 选择对应键。
2. **GPUI 矢量图标资产源（`crates/yezi-gpui/src/assets.rs` + `assets/icons/`）**：
   - 使用 `rust-embed`（或编译期 `include_bytes!` 表）实现 `gpui::AssetSource`，按路径提供全部 SVG 资产，使 `gpui::svg().path(...)` 与 `gpui-component::Icon` 零磁盘 IO 直接渲染且完美继承 `text_color`（等价 CSS `currentColor`）；
   - 必须收录的矢量资产清单：
     - **品牌图标（ADR-0032）**：白底圆角卡片上一笔画成的绿色新芽 `brand/yezi-sprout.svg`（单一配色）；
     - **平台与托管源图标**：`platforms/{windows,macos,linux,android,ios,other,github,gitlab,codeberg,gitea}.svg`（路径数据取自 `gpui-baseline:src/components/icons/PlatformIcons.tsx`）；
     - **全站功能图标（`lucide` 1.5px 线宽风格）**：以 `gpui-baseline` 上 `src/` 内全部 `lucide-react` 导入的图标名实际集合为准（导航、窗口控制、通用操作等），SVG 取自 Lucide 官方源（ISC 许可，在 `NOTICE` 中登记）。
   - 定义强类型 `YeziIcon` 枚举（`impl Into<SharedString>` / `impl gpui_component::IconNamed`），杜绝拼错图标路径字符串。

## Acceptance Criteria

- [x] 单元测试验证 `zh-CN.json` 与 `en-US.json` 可无错解析、键集合 100% 镜像一致、`t_args` 插值正确、且无违反 `docs/count-display.md` 的括号计数文案。
- [x] 静态守卫测试：`crates/yezi-gpui/src` 中所有字面量翻译键（`t(..., "key")` / `t_args(..., "key", ..)`）均存在于两份 JSON。
- [x] 单元测试遍历 `YeziIcon::ALL` 所有变体，确认每个变体在 `YeziAssets::load()` 中均返回非空合法 SVG 字节。
- [x] `cargo test -p yezi-gpui` 全部通过。

## Comments

- Implemented `crates/yezi-gpui/src/i18n.rs`:
  - Compile-time embedded `crates/yezi-gpui/locales/zh-CN.json` and `en-US.json` (1,161 flattened keys each, zero extra Cargo dependencies) indexed via `LazyLock`.
  - Added `Locale` (`ZhCn` / `EnUs`, `"zh-CN"` / `"en-US"` conversions, GPUI `Global` registration), `t(locale, key)` (English fallback then raw key with debug `log::warn!`), `t_args(locale, key, args)` (single-pass `{{var}}` interpolation + `_one` / `_other` plural suffix fallback), `get_app_description(&AppSummary, locale)`, and `get_core_description(&AppCore, locale)`.
  - Added unit & static guard tests: JSON parse & 100% key parity, `docs/count-display.md` parenthesized count copy guard (`arch` whitelisted), `t` / `t_args` / fallback / pluralization, `Locale` GPUI Global test, and source scanner checking all literal `t(..., "key")` / `t_args(..., "key", ...)` keys in `crates/yezi-gpui/src`.
- Implemented `crates/yezi-gpui/src/assets.rs` and `crates/yezi-gpui/assets/icons/**`:
  - Added `YeziAssets` (`gpui::AssetSource`) backed by compile-time `include_bytes!` for all YeZi icons (`icons/brand/yezi-sprout.svg` from `packaging/icons/source/app-icon-small.svg`, 10 `icons/platforms/*.svg` from `gpui-baseline:src/components/icons/PlatformIcons.tsx`, all `lucide-react` 1.5px stroke icons from `gpui-baseline:src/`, shell/window controls, plus `gpui-component` default `IconName` SVGs).
  - Added strongly-typed `YeziIcon` (`YeziIcon::ALL`, `Into<SharedString>`, `gpui_component::IconNamed`, `RenderOnce`, `for_platform`, `for_forge`), registered `YeziAssets` and `Locale` in `crates/yezi-gpui/src/main.rs`, and added Lucide ISC / Feather MIT attribution in `NOTICE`.
  - Updated `.scratch/gpui-migration/parity-ledger.md` rows for i18n/icon modules and `src/i18n.test.ts`.

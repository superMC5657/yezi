# Issue 02: Linear D4 去彩单色主题系统与排版缩放

Status: done
Blocked by: 01

## Summary

构建 `crates/yezi-gpui/src/theme/` 模块，将 `gpui-baseline:src/styles/tokens.css` 与 `CONTEXT.md` D4 规范 1:1 映射为强类型 `YeziTheme` Tokens（`palette.rs` 从此成为色值单一真源，取代 `tokens.css` 与基线 `tokens.parity.test.ts`），并同步覆写 `gpui-component::Theme`，完整支持 `light` / `dark` / `system` 动态切换、`ui_scale`（100/110/125/150%）与 `font_size`（12..20 / small..large）实时响应，消除硬编码颜色散落。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/theme/**`（新建：`mod.rs`、`palette.rs`、`scale.rs`、`tests.rs`）
  - `crates/yezi-gpui/src/main.rs`（挂载主题初始化与系统外观变更监听）
- Do not modify:
  - `crates/yezi-core/**`

## Implementation Details

1. **强类型语义色盘（`palette.rs`）**：
   - 定义 `YeziPalette` 结构体，逐项精确映射 `git show gpui-baseline:src/styles/tokens.css` Light 与 Dark 两套全部色值（含 `var(--bg-acrylic-card)` 等间接引用解析后的最终值）：
     - 表面层：`bg_canvas` (`#F7F8F8` / `#1A1A1E`)、`bg_panel` (`#FFFFFF` / `#1A1A1E`)、`bg_card` (`#FFFFFF` / `#232327`)、`bg_hover`、`bg_input`、`bg_fill_control`、`bg_fill_control_hover`、`bg_nav_active`、`overlay_bg`；
     - 边框层：`border_subtle`、`border_default`、`border_highlight`、`border_nav_active`；
     - 排版层：`text_primary` (`#08090A` / `#EDEDF1`)、`text_secondary` (`#565A62` / `#A8A8B0`)、`text_tertiary` (`#8A8F98` / `#6E6E77`)；
     - 单色按钮层：`btn_primary_bg` (`#08090A` / `#EDEDF1`)、`btn_primary_text` (`#FFFFFF` / `#1A1A1E`)、`btn_primary_hover`、`btn_primary_active`、`btn_secondary_*`；
     - 语义点缀层（D4 唯一允许的彩色来源）：`brand_primary` (`#5E6AD2`)、`brand_subtle`、`status_success` / `_bg`、`status_warning` / `_bg`、`status_danger` / `_bg`、`verified_local_amber`（`verified-badge-local` 橘黄变体）。
   - 提供 `NoticeTone::colors(&YeziPalette)`（对应 `docs/notifications.md` 四档语义：`info` / `success` / `warning` / `error`）。
2. **`gpui-component::Theme` 同步覆写（`mod.rs`）**：
   - 将 `YeziPalette` 全量映射进 `gpui_component::ThemeColor`（`background`、`foreground`、`secondary`、`muted`、`border`、`input`、`ring`、`primary`、`popover`、`list_active`、`accent`、`danger`、`warning`、`success`）与圆角常量（`radius_xs = 4px`、`radius_sm = 6px`、`radius_md = 6px`、`radius_lg = 8px`）；
   - 监听 `window.observe_window_appearance`：当设置项 `theme == "system"` 时实时跟随系统深浅色刷新 `YeziTheme` 与 `gpui_component::Theme`；
   - `gpui-component` 默认主题中其余彩色槽位（如 `link`、`selection`、`chart_*`）同样覆写为 D4 值，防止组件内部漏出彩色。
3. **字体家族、字重与缩放体系（`scale.rs`）**：
   - 配置中英混排系统无衬线主字体（Windows: `Segoe UI Variable` / `Microsoft YaHei UI`，macOS: `.AppleSystemUIFont` / `PingFang SC`，Linux: `Inter` / `Noto Sans CJK SC`）与等宽字体（`Cascadia Code` / `SF Mono` / `Consolas` / `monospace`）；
   - 严格遵循 Linear 字重标准：提供 `FONT_WEIGHT_REGULAR (400)`、`FONT_WEIGHT_MEDIUM (500)`、`FONT_WEIGHT_SEMIBOLD (600)` 常量，禁止使用 `BOLD (700+)`；
   - 实现 `FontScale`（`12|small => 0.86`, `14|standard => 1.0`, `16|18|20|medium|large => 1.14`）与 `UiScale`（`100 => 1.0`, `110 => 1.1`, `125 => 1.25`, `150 => 1.5`，与 `yezi_core::window_size::ui_zoom_factor` 同口径），通过调整 GPUI `window.set_rem_size(...)` 与 `YeziTypography` 阶梯（`xs=11`, `sm=12`, `base=13`, `md=14`, `lg=16`, `xl=18`）实现无失真缩放。

## Acceptance Criteria

- [x] 单元测试校验 Light/Dark 色值、圆角、字阶缩放系数与 `yezi_core::window_size::ui_zoom_factor` 完全一致。
- [x] `ThemePreference` 在 `Light` / `Dark` / `System` 间切换及 `ui_scale` / `font_size` 变更时，GPUI 主题全局状态与 `gpui-component::Theme` 同步更新。
- [x] 新增源码静态守卫测试（对标基线 `notifications.test.tsx` 的硬编码色检查）：扫描 `crates/yezi-gpui/src/`，除 `theme/palette.rs` 与 `modals/developer_profile/model.rs` 语言色表外，禁止出现 `rgb(0x…)` / `hsla(` / `#RRGGBB` 字面色值。
- [x] 单元测试逐项断言 `YeziPalette` Light/Dark 值与本 Issue 列出的基线色值一致（取代 `tokens.parity.test.ts`），并在 `parity-ledger.md` 测试账本中标记对应行。

## Comments

### 实现摘要

- `crates/yezi-gpui/src/theme/palette.rs`：实现 `YeziPalette`（1:1 映射 `gpui-baseline:src/styles/tokens.css` Light/Dark 全部表面、边框、排版、单色按钮、品牌/语义点缀、阴影与 `verified_local_amber` / `DEFAULT_ICON_BG`），提供 `NoticeTone::colors(&YeziPalette)` 四档通知语义配色、`YeziRadii`（`xs=4`、`sm=6`、`md=6`、`lg=8`、`xl=8`、`pill=9999`）及 `YeziPalette::to_theme_color()` 全量映射（覆写 `link`、`selection`、`chart_*`、`info`、`list_active`、`drag_border`、`ring` 与基础彩色槽位为 D4 值）。
- `crates/yezi-gpui/src/theme/scale.rs`：定义跨平台无衬线/等宽字体候选及已安装字体回退解析（`resolve_ui_font_family` / `resolve_mono_font_family` / `ui_font_fallbacks`）、Linear 字重常量（`400`/`500`/`600`，无 `700+`）、`FontScale`（`12|small => 0.86`、`14|standard => 1.0`、`16|18|20|medium|large => 1.14`）、`UiScale`（`100 => 1.0`、`110 => 1.1`、`125 => 1.25`、`150 => 1.5`，与 `yezi_core::window_size::ui_zoom_factor` 同口径）、`YeziTypography`（`xs=11`、`sm=12`、`base=13`、`md=14`、`lg=16`、`xl=18`）与 `window.set_rem_size(...)` 更新辅助函数。
- `crates/yezi-gpui/src/theme/mod.rs` & `crates/yezi-gpui/src/main.rs`：注册全局 `YeziTheme` 与 `ThemePreference`（`Light`/`Dark`/`System`），启动时读取 SQLite `theme`/`ui_scale`/`font_size` 设置并同步 `gpui_component::Theme`；通过 `theme::attach_window` / `observe_window` 注册 `window.observe_window_appearance` 监听，在 `System` 模式下实时响应系统深浅色切换并保持窗口 `rem_size` 同步。
- `crates/yezi-gpui/src/theme/tests.rs`：覆盖 Light/Dark 全量 token 一致性校验、`NoticeTone` 校验、圆角/字重/字阶/`UiScale` 与 `ui_zoom_factor` 对齐校验、`#[gpui::test]` 主题切换与缩放热同步、DB 设置读取测试，以及 `crates/yezi-gpui/src/` 硬编码颜色静态守卫测试；同步更新 `.scratch/gpui-migration/parity-ledger.md`。

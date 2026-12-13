# Issue 03 · 统一控件尺寸与 UI 缩放，验证大字号布局

Status: resolved
Priority: P1
Blocked by: —
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

`YeziTypography` 与窗口 rem 随偏好变化，部分角标、按钮、输入框和命中区域使用固定高度。要保证大字号可读、可操作，并保持 100% 标准字号下的 Linear 外观。

## Scope

涉及 `theme/{mod,scale,tests}.rs`、`components/{count_badge,app_card,app_icon}.rs`、`shell/{titlebar,sidebar}.rs`、`modals/modal_shell.rs` 和相应列表布局。遵循[数量显示规范](../../../docs/count-display.md)，复用 `CountBadge` 和 `CountLabel`。

## Implementation Details

1. 定义统一的控件、图标、间距和布局尺寸读取方式。区分系统 DPI、应用 `ui_scale` 和字体偏好，逻辑尺寸只应用一次缩放。保留细边框与平台原生命中区的约束，使用现有主题色源。
2. 以标准档为基准。文字容器结合行高和内边距确定最小高度，计数角标全站采用同一比例，保留标准档 18 像素外观和列表图标 Md 基准 36 像素。优先覆盖卡片按钮、侧栏、标题栏搜索框与弹窗操作区。
3. 切换缩放时同步失效区域缓存、虚拟行高、布局断点和命中区域。核对窄窗口下必要的折行及省略策略，维持滚动、搜索输入和聚焦状态。

## Acceptance Criteria

- [x] 标准档尺寸与字阶基准测试通过。全部四档 UI 缩放和三档字号组合有尺寸断言，不重复乘 rem 与缩放因子。
- [ ] S5 下 0、999、999+、中英文搜索提示和按钮均可读可点击。角标零值显示、隐藏和宽度策略一致，无每页自定义角标。
- [x] 连续切换缩放、侧栏折叠与窗口宽度后点击位置匹配，长列表尾部可达。系统 DPI 独立于应用缩放记录，未测组合不宣称通过。

## Verification

运行 `cargo test -p yezi-gpui theme::`、`cargo test -p yezi-gpui count_badge`、`cargo test -p yezi-gpui shell::`。本轮 Issue 04–07 接入后统一复测 S4 页面，记录 150% 大字号的元素边界或截图。

## Comments

12 组尺寸断言、两种语言下搜索聚焦与弹窗关闭命中通过。可读性以实际布局边界为依据，未逐字检查截断。见[本轮实测和验证边界](../results.md)。

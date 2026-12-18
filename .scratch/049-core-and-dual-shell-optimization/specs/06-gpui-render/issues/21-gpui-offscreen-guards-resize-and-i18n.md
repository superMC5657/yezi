# Issue 21 · 离屏视图路由守卫、Resize/主题防抖与零拷贝 `i18n::t_static`

Status: ready-for-agent
Blocked by: 19

[S06 · GPUI 目录索引、图像与离屏视图](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [19](19-gpui-catalog-zero-clone-and-indexes.md)。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）。

## 目标与复现输入

1. 常驻 `ViewRouter` 的 4 个视图（`InstalledView`、`FavoritesView`、`PendingView`、`SettingsView`）在离屏时仍响应每次 `AppStore` notify 清空自身缓存并 `cx.notify()`。
2. `SettingsView`（`views/settings/mod.rs:299-304`）对其 6 个本身已是独立 `Entity` 的子分组又挂了 6 个 `cx.observe`，任一子输入变化引发整页设置重绘。
3. `FeaturedCardGrid`（`components/app_card.rs:1619-1639`）在 `(prev.width_px - width_px).abs() > 0.5` 时即 `cx.notify()`，即便列数 `cols` 未变且 `render()` 不读 `width_px`，导致每次 1px 拖动触发 6–7 次级联重绘。
4. `sync_library_settings`（`stores/app_store/settings.rs:47-65`）在每次任意设置保存时无条件重置 `Locale` 与 `YeziTheme` Global，触发 `MainShellView` 双次 `window.refresh()` 与 `gpui_component::Theme` 重建。
5. `MainShellView` 依赖 `ViewShell`/`Sidebar` 间接刷新挂载 `modal_host`；`AppIcon` 每帧解析被丢弃的 `icon_bg` 且有图时仍分配 `get_initials`；`i18n::t` 返回生命周期绑定 `&str` 导致视图大量 `t(...).to_string()` 分配。

## 生产入口

- `apps/gpui/src/views/{installed/mod.rs:130-145,favorites/mod.rs:228-242,pending/mod.rs:80-92,settings/mod.rs:288-310}`
- `apps/gpui/src/components/{app_card.rs:1615-1645,app_icon.rs:275-305,380-400}`
- `apps/gpui/src/stores/app_store/settings.rs:45-70`
- `apps/gpui/src/shell/{main_shell.rs:70-75,130-210,sidebar.rs:70-80}`
- `apps/gpui/src/i18n.rs:10-20, 115-180, 285-305`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **离屏视图路由守卫**：为 `InstalledView`、`FavoritesView`、`PendingView`、`SettingsView` 的 `app_store` observer 增加活跃路由检查（离屏仅标脏位、不调 `cx.notify()`，重新切回路由时若脏则重建缓存）。
2. **消除冗余刷新与 Resize 风暴**：
   - 移除 `SettingsView` 对 6 个子分组 `Entity` 的多余父级 `cx.observe`；
   - `FeaturedCardGrid` 仅当计算出的 `cols` 实际改变时才调用 `cx.notify()`；
   - `sync_library_settings` 对比当前 `Locale` 与 `theme`/`ui_scale`/`font_size`，仅当值真正变化时才更新对应 Global；
   - `MainShellView` 常驻挂载 `self.modal_host`（空栈时内部短返 `div()`）或显式监听 `modal_stack.is_empty()` 跳变，消除隐式刷新耦合。
3. **单帧微分配清理**：
   - 清理 `AppIcon` 中被丢弃的 `icon_bg` 解析，并将 `get_initials(&self.name)` 延后到 `decoded.is_none()` 占位分支；
   - 在 `i18n.rs` 新增零拷贝 `pub fn t_static(locale: Locale, key: &'static str) -> SharedString`，替换 `Sidebar`、`LatestView`、`CategoriesView`、`SearchResultsView`、`SettingsView`、`StarredFeed` 等渲染热路径中的 `t(...).to_string()`。

## 实施验收清单

- [ ] 单测验证当当前路由为 `Featured` 时，变更 `AppStore` 触发 `InstalledView`/`FavoritesView`/`PendingView`/`SettingsView` 离屏计数为 0，切回目标路由后数据立即可见且最新。
- [ ] 单测验证 `FeaturedCardGrid` 在同列宽范围内连续变化宽度不触发 `cx.notify()`，跨列宽断点时触发 1 次。
- [ ] 单测验证保存与主题/语言无关的设置（如 `auto_check_updates`）时不触发 `YeziTheme` / `Locale` 变更通知；保存主题或语言时正常刷新。
- [ ] 单测验证 `MainShellView` 在任意路由打开/关闭弹窗正常挂载与销毁；`cargo test --locked -p yezi-gpui` 全绿，并用 `YEZI_FRAME_TRACE=1` 记录帧耗时对比。

## 边界与交付

不改变视觉布局、快捷键与弹窗层级语义。

## Comments

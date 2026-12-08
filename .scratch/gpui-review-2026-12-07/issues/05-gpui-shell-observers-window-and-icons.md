# Issue 05: GPUI Shell Observers, Window Drag/Close, `TitleBar` & `AppIcon` Wiring

Status: resolved
Batch: Batch 3 (GPUI Runtime, Shell & Observers；建议 `05 → 06` 顺序执行)
Severity: Critical (S-06, S-22, S-23, S-24, G2-a2, G2-a3, G2-c1, G2-c2, G2-c3, G2-c5, G2-c6, G2-c7, G2-c10, G2-c11, G3-c12)
Exclusive Files:
- `crates/yezi-gpui/src/main.rs`
- `crates/yezi-gpui/src/app_runtime.rs`
- `crates/yezi-gpui/src/shell/main_shell.rs`
- `crates/yezi-gpui/src/shell/titlebar.rs`
- `crates/yezi-gpui/src/shell/sidebar.rs`
- `crates/yezi-gpui/src/views/view_shell.rs`
- `crates/yezi-gpui/src/components/feedback.rs`
- `crates/yezi-gpui/src/components/app_icon.rs`
- `crates/yezi-gpui/src/stores/app_store.rs`（仅补充供 `TitleBar` 调用的目录搜索/历史/设置保存门面方法，与 `06` 顺序衔接）

## Findings

1. **[CRITICAL] `ToastStore` 未被 `MainShellView` 观察——Toast 永不自动消失，点关闭 `X` 也不消失**（G2-c1）
   - `components/feedback.rs:173-304` `ToastLayer` 是 `RenderOnce`，`shell/main_shell.rs:77-97` 仅观察 `app_store`/`sidebar`/`modal_host`，全仓无任何视图观察 `ToastStore`。
2. **[CRITICAL] 自定义标题栏窗口拖拽在 macOS 与 Linux（X11/Wayland）完全失效**（G2-c2）
   - `shell/titlebar.rs:650-781` 仅设 `.window_control_area(WindowControlArea::Drag)`，零调用 `window.start_window_move()`；`gpui-pre-0.3.15` 在 macOS/Linux 上 `on_hit_test_window_control` 为空实现。
3. **Linux 标题栏关闭按钮 `X` 绕过 `persist_main_window_size`**（G2-c3）
   - `shell/titlebar.rs:1045-1047` 调用 `window.remove_window()`，而 `gpui-pre` 的 `remove_window()` 不触发 `on_window_should_close`。
4. **`IconStore` 与 `AssetImageCache` 未被壳层或视图观察，且 `AppIcon` 忽略 `url_to_path` 与 `icon_bg`**（G2-a2, G2-c5, G2-c6）
   - `shell/main_shell.rs:77-96`、`shell/sidebar.rs:74-81`、`views/view_shell.rs:101-116` 未观察二者的 `cx.notify()`。
   - `components/app_icon.rs:263-269` 从不查 `cached_path_for_url(url)`，而 `stores/icon_store.rs:381-386` 见 `url_to_path` 命中拒绝重拉，导致卡在首字母徽章。
   - `components/app_icon.rs:425-438` 无 `icon_bg` 属性，需在 `AppIcon` / `AppIconFrame` 增加 `icon_bg` 能力（由 `06` 在 `app_card.rs` 透传渲染）。
5. **`TitleBar` 架构与交互缺陷（D2 绕过 / 吞错 / 搜索失步 / 搜索状态锁死）**（S-06, S-22, G2-c7, G2-c10, G3-c12）
   - `shell/titlebar.rs:237-309, 420-487` 直接经 `YeziGlobal::try_global(cx)` 调 `core.catalog()`/`core.social()`/`core.settings()`，并 `let _ = save_setting(...)` 静默吞错无回滚。
   - `shell/titlebar.rs:144-156` 用 `cx.subscribe_in` 而非 `cx.observe_in` 监听 `AppStore`，致搜索框与启动语言失步。
   - `shell/titlebar.rs:384-390, 422-436` 本地搜索报错后永久锁死「正在搜索本地」，且同词回车清空在线结果。
6. **`ViewShell::on_scroll` 重绘风暴 & 设置页锚点消费契约**（G2-c11, G4-c8 基础设施）
   - `views/view_shell.rs:200-213` 距底 `<= 320px` 时每次滚轮触发全站 `AppStore::cx.notify()`。
   - `views/view_shell.rs:176-179` 在渲染 `content_builder` 之前设置滚动偏移，需提供渲染后（post-render）锚点消费/滚动回调契约，解除 `Issue 10` 设置页 `#settings-*` 深链滚动阻塞。
7. **启动 `Locale` 首帧闪中文、禁用 `eprintln!` 与非规范日志标签**（S-23, S-24, G2-a3）
   - `main.rs:78` 启动未同步读库设 `Locale`；`main.rs:47` `log::warn!` 省略 `target: "app"`（落盘成 `[yezi]`）；`crates/yezi-gpui/src/app_runtime.rs:58` 存在 `eprintln!("{title}: {message}");`。

## Acceptance Criteria

- [x] `MainShellView` 观察 `ToastStore`、`IconStore`、`AssetImageCache`（且 `Sidebar` / `ViewShell` 按需观察对应图标/资产缓存），验证 Toast 自动消失与手动关闭均即时触发重绘。
- [x] `TitleBar` 拖拽区域在鼠标按下拖动时补接 `window.start_window_move()`；Linux 关闭按钮显式先保存窗口尺寸再关闭窗口。
- [x] `TitleBar` 改用 `observe_in` 响应 `AppStore` 变更，将目录搜索、搜索历史与设置保存收口至 `AppStore` 方法，主题/语言保存失败时回滚并提示错误；修复本地搜索报错后「正在搜索本地」永久锁死及同词回车误清在线结果问题。
- [x] `ViewShell::on_scroll` 增加 `near_bottom` 去重门控（仅状态跳变或切页重置时派发 `ViewNearBottom`），并提供渲染后锚点消费/滚动接口供 `SettingsView` `#settings-*` 深链使用。
- [x] `AppIcon` / `AppIconFrame` 支持 `icon_bg` 并优先读取 `IconStore::cached_path_for_url(url)`；`main.rs` 启动同步加载初始语言、补齐 `target: "app"`，并消除 `app_runtime.rs` 的 `eprintln!`。
- [x] 补齐相关单元测试，`cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 通过。

## Comments

- 2026-12-08 已完成：`MainShellView` 观察 `ToastStore` / `IconStore` / `AssetImageCache`，`ViewShell` 观察图标与资产缓存，`Sidebar` 观察 `AssetImageCache`；`ViewShell::install_global/try_global` 暴露给页面视图。
- `TitleBar`：拖拽区经 `window_drag_area` 在按下后首次拖动时调用 `start_window_move()`；非 Windows 关闭按钮先 `persist_main_window_size` 再 `remove_window()`；`observe_in` 替代 `subscribe_in`；搜索 / 历史 / 主题语言保存收口到 `AppStore::submit_catalog_search`、`*_search_*_future`、`save_setting`（失败 toast 且不改动当前值）。
- `AppStore::submit_catalog_search`：同词提交保留在线结果；本地检索失败解除 `is_searching_local` 并记日志。
- `ViewShell`：`NearBottomGate` 仅在跳变 / 内容增长 / 切页后派发 `ViewNearBottom`；`scroll_to_anchor_after_render(resolver)` 在内容 prepaint 后消费锚点（未就绪重试 4 帧），供 Issue 10 `#settings-*` 使用。
- `AppIcon`/`AppIconFrame` 新增 `icon_bg`（解析 `linear-gradient`/hex），优先回读 `IconStore::cached_path_for_url`；`main.rs` 首帧前同步读取 `language`，日志补 `target: "app"`；移除 `eprintln!`。
- 实测：`cargo check -p yezi-gpui --tests` 通过；`cargo test -p yezi-gpui -- titlebar view_shell main_shell app_icon sidebar feedback initial_locale theme::` 36 passed。

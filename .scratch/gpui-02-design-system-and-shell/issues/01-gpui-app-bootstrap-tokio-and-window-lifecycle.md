# Issue 01: 能力 Spike、GPUI 应用引导、Tokio 桥与窗口生命周期

Status: done
Blocked by: gpui-01/03, gpui-01/04

## Summary

先用一次性 Spike 验证 `gpui` + `gpui-component` 对 YeZi 关键需求的支撑度，再在 `crates/yezi-gpui` 建立正式启动链路：Tokio 运行时与 GPUI 执行器桥接、`CoreRuntime::bootstrap()`、无边框窗口与尺寸记忆、`CoreEvent` 主线程事件泵。

## Scope

- Allowed to modify:
  - `Cargo.toml`（Workspace 钉版：`gpui`、`gpui-component`）
  - `crates/yezi-gpui/Cargo.toml`、`crates/yezi-gpui/build.rs`
  - `crates/yezi-gpui/src/main.rs`、`crates/yezi-gpui/src/app_runtime.rs`、`crates/yezi-gpui/src/window.rs`
  - `crates/yezi-gpui/examples/spike_*.rs`（Spike 产物，结论写入本 Issue `## Comments` 后可删除）
  - `.github/workflows/ci.yml`（补 Linux GPUI 编译依赖）
- Do not modify:
  - `crates/yezi-core/**`（缺口以附加式 API + 单测补齐，并在 PR 描述列出）

## Implementation Details

0. **能力 Spike（结论记录在 `## Comments`，含所选版本与每项 通过/替代方案）**：
   - `gpui-component` 输入框：中文 IME 组合态回车不提交、`Ctrl/Cmd+K` 全局快捷键聚焦；
   - 虚拟列表：`uniform_list` / `list` 承载 400 行紧凑行与 4 列卡片行，滚动不卡顿，可读写滚动偏移；
   - 窗口：`WindowDecorations::Client` 在 Windows / Linux（X11 + Wayland）可边缘缩放、`WindowControlArea::Drag` 拖拽、双击最大化；macOS 透明标题栏红绿灯位置；
   - `img()` 加载本地 PNG/ICO/SVG/WebP 路径；SVG 经 `svg().path()` 继承 `text_color`；
   - Markdown：可在渲染前改写图片 URL 为本地路径（或注入自定义图片加载），表格/代码块/任务列表可用；
   - `#[gpui::test]` headless 测试可创建窗口并驱动 Entity。
1. **依赖与二进制**：
   - Workspace 钉 `gpui-component` 版本，`gpui` 与之同源同版本；dev-dependency `gpui = { features = ["test-support"] }`；
   - `[[bin]] name = "yezi"`（安装器、协议注册、进程名、日志与基线一致）；
   - `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`；
   - `build.rs`（Windows）用 `winresource`（或同类 crate）嵌入 `packaging/icons/icon.ico`、`ProductName = YeZi`、版本号；
   - CI Linux 补 GPUI 依赖（`libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libxcb1-dev`、`libwayland-dev`、`libvulkan-dev`、`libfontconfig1-dev`、`libssl-dev`、`pkg-config` 等，以 Spike 实测为准）。
2. **Tokio ↔ GPUI 桥（`app_runtime.rs`）**：
   - 启动前创建多线程 Tokio `Runtime`，`block_on(CoreRuntime::bootstrap(...))`；`strict_errors` 下 bootstrap 失败时弹原生错误提示并退出；
   - `YeziGlobal { core: Arc<CoreRuntime>, tokio: Arc<tokio::runtime::Runtime> }` 注册为 GPUI `Global`；
   - `spawn_core(cx, fut, on_done)`：`tokio.spawn` 执行，经 oneshot 回主线程，弱引用 Entity 失效时安全丢弃结果。
3. **窗口（`window.rs`）**：
   - `gpui_component::init(cx)`；
   - 主显示器工作区 + `window_size::compute_startup_window_size(&db, work_area)` → `WindowOptions`：居中 bounds、`window_min_size = 1120×720`、`titlebar: Some(TitlebarOptions { appears_transparent: true, traffic_light_position: Some(point(px(12.), px(12.))), .. })`、`window_decorations: Some(WindowDecorations::Client)`；
   - 关闭钩子调用 `window_size::persist_window_size`（最大化/最小化不写）。
4. **`CoreEvent` 事件泵**：订阅 `core.events.subscribe()`，桥接到 GPUI 异步循环；`Lagged` 记录告警并调用 `resync_snapshot()`；向 Issue 05 暴露 `on_core_event` 挂载点。

## Acceptance Criteria

- [x] Spike 结论（版本号、6 项能力逐项结论）记录在 `## Comments`。
- [x] `cargo build -p yezi-gpui` 产出 `yezi` 二进制，零警告；CI 三平台构建依赖已配置（本地 Windows 验证通过，Linux/macOS 由 GitHub Actions CI 验证）。
- [x] 启动弹出 `1280×860`（或恢复上次尺寸）无边框窗口，最小 `1120×720`，关闭重启后 `window_size` 键正确。
- [x] `#[gpui::test]`：`spawn_core` 回主线程更新 Entity；Entity 释放后回调不 panic；模拟 `Lagged` 触发快照重拉。

## Comments

### Step 0 Capability Spike 结论

- **锁定版本**：`gpui` (`gpui-pre =0.3.15`), `gpui-platform` (`gpui-pre-platform =0.3.15`, `features = ["wayland", "x11"]`), `gpui-component =0.12.0` (`gpui-base =0.12.0`), `winresource =0.1.34`。
- **Spike 1 — 输入框 IME 与 `Ctrl/Cmd+K` 全局快捷键**：**通过（需业务层守卫）**
  - `gpui_component::input::{Input, InputState}` 暴露 `is_composing()`（内部检查 `ime_marked_range.is_some()`）与 `EntityInputHandler::marked_text_range`。
  - 实测关键发现：`InputBaseState::enter()` 本身**不**拦截组合态下的 `Enter` 动作，仍会触发 `InputEvent::PressEnter`；因此 `PressEnter` 订阅回调必须显式检查 `!state.read(cx).is_composing()`。另外，headless 测试中 `VisualTestContext::simulate_keystrokes("enter")` 会通过 `with_simulated_ime()` 注入 `key_char: Some("\n")` 并清理 `ime_marked_range`，测试 IME 组合态回车拦截需直接发送无 `key_char` 的 `KeyDownEvent`（贴近真实硬件按键）。
  - `KeyBinding::new("ctrl-k", FocusSearch, None)`（macOS 为 `"cmd-k"`）配合根视图 `.track_focus(...)` + `.on_action(...)` 可正常从任意子焦点冒泡并聚焦 `InputState`。
- **Spike 2 — 虚拟列表与滚动偏移读写**：**通过**
  - `gpui::uniform_list`（400 行紧凑列表）与 `gpui_component::v_virtual_list`（100 行 × 4 列 = 400 张卡片行）在 headless 渲染与滚动测试中均正常通过。
  - `UniformListScrollHandle` 与 `VirtualListScrollHandle` 均支持 `scroll_to_item(ix, ScrollStrategy::Top)` 以及通过 `offset()` / `set_offset(Point<Pixels>)` 读写滚动位置。
- **Spike 3 — 自定义无边框窗口、拖拽/缩放/双击最大化与透明标题栏**：**通过**
  - `WindowOptions` 配置 `WindowDecorations::Client` 与 `TitlebarOptions { appears_transparent: true, traffic_light_position: Some(point(px(12.), px(12.))) }`，根视图外包 `gpui_component::Root::new(view, window, cx)`。
  - Windows 通过 `WM_NCHITTEST` 处理 `WindowControlArea::{Drag, Min, Max, Close}` 及无标题栏顶边缩放，并由 Windows 默认非客户区双点击触发最大化；Linux（X11/Wayland）由 `gpui_component::Root` 内置的 `WindowBorder` 提供 20px 客户端阴影内边距、四边缩放命中带及 `TitleBar` 的 `start_window_move()` / `zoom_window()`；macOS 由 `appears_transparent` 与 `traffic_light_position` 控制透明标题栏与红绿灯位置。
  - 保存窗口尺寸时使用 `window.inner_window_bounds()` 以自动扣除 Linux 客户端阴影 inset。
- **Spike 4 — `img(PathBuf)` 本地图片与 `svg().path()` `text_color` 继承**：**通过**
  - `ImageAssetLoader` 对 `Resource::Path(PathBuf)` 读取本地文件并通过 `image::guess_format` 解码 PNG / ICO / WebP（及其他静态格式与 GIF）；格式猜测不命中时回退 `svg_renderer.render_single_frame` 渲染本地 `.svg` 文件。四类本地路径经 `ImageAssetLoader::load` + `img(PathBuf)` 实测解码渲染全通过。
  - `svg().path(...)` 配合自定义 `AssetSource`（后续 Issue 03 实现）继承 `text_color` 渲染单色矢量图标。
- **Spike 5 — Markdown 渲染与图片 URL 本地改写**：**通过**
  - `gpui_component::text::TextView::markdown(id, md)` 原生支持 GFM 表格、代码块与任务列表（`- [x]` / `- [ ]`）。
  - 提供 `.image_source(|uri: &SharedUri| -> gpui::ImageSource)` 钩子，可在渲染与尺寸测量前权威拦截并改写全部文档图片 URL（含外链与 data URL）为本地 `PathBuf` 或占位 `ImageSource`，满足 ADR-0025 严禁 UI 直连远端图片的约束。
- **Spike 6 — `#[gpui::test]` headless 测试与 Tokio 桥兼容性**：**通过（需 `allow_parking()`）**
  - `TestAppContext` / `VisualTestContext` 可正常创建带 `gpui_component::Root` 的 headless 窗口、驱动实体状态、模拟 resize 与按键事件。
  - 实测关键发现：`gpui-pre-scheduler` 的 `TestScheduler` 在默认严格模式下会因外部 Tokio 线程唤醒 `ForegroundExecutor` 报错（`Detected activity on thread "yezi-tokio"`）；在桥接真实 Tokio 运行时的 `#[gpui::test]` 开头调用 `cx.executor().allow_parking()` 即可稳定、无 panic 地完成跨线程测试。

### 正式实现摘要

- `crates/yezi-gpui/build.rs`：Windows 目标下使用 `winresource` 嵌入 `packaging/icons/icon.ico` 及 `ProductName = YeZi`、版本号、`OriginalFilename = yezi.exe`。
- `crates/yezi-gpui/src/app_runtime.rs`：提供 `build_tokio_runtime`、`bootstrap_core`、`show_fatal_startup_error`（Windows 使用 Win32 `MessageBoxW`）、`YeziGlobal`、`spawn_core` / `spawn_core_with`（经 `core.scope` 与 `oneshot` 回主线程更新 `Entity`，弱引用失效安全丢弃结果）、`CoreEvent` 主线程事件泵（`spawn_core_event_pump` / `on_core_event` / `on_resync_snapshot`，`Lagged` 记录告警并调用 `core.resync_snapshot()`）。
- `crates/yezi-gpui/src/window.rs`：封装 `init_components`、`compute_main_window_options`（最小 `1120×720`、`WindowDecorations::Client`、透明标题栏）、`open_main_window`（挂载 `gpui_component::Root` 与关闭前 `persist_window_size` 钩子）。
- `crates/yezi-gpui/src/main.rs`：配置 `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`，串联 Tokio 引导、`CoreRuntime::bootstrap`、GPUI 启动与窗口生命周期；strict 错误下弹原生提示并干净退出。
- `.github/workflows/ci.yml`：补齐 Linux `ubuntu-22.04` 下的 GPUI 系统依赖（`libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libxcb1-dev`、`libx11-dev`、`libx11-xcb-dev`、`libwayland-dev`、`libvulkan-dev`、`libfontconfig1-dev`、`libfreetype6-dev`、`libssl-dev`、`pkg-config`）。

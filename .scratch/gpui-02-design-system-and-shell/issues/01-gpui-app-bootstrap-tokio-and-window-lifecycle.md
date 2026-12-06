# Issue 01: 能力 Spike、GPUI 应用引导、Tokio 桥与窗口生命周期

Status: ready-for-agent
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

- [ ] Spike 结论（版本号、6 项能力逐项结论）记录在 `## Comments`。
- [ ] `cargo build -p yezi-gpui` 产出 `yezi` 二进制，零警告；CI 三平台构建通过。
- [ ] 启动弹出 `1280×860`（或恢复上次尺寸）无边框窗口，最小 `1120×720`，关闭重启后 `window_size` 键正确。
- [ ] `#[gpui::test]`：`spawn_core` 回主线程更新 Entity；Entity 释放后回调不 panic；模拟 `Lagged` 触发快照重拉。

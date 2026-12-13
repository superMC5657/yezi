# Issue 07 · 隔离 Toast 与弹窗，缓存固定尺寸的窗口区域

Status: resolved
Priority: P0
Blocked by: 06
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

主窗口为 Toast、侧栏、弹窗和图片转发更新，`ViewShell` 也观察同一批资源。将浮层生命周期与主内容分开，并在布局边界明确的区域复用 GPUI 渲染结果。

## Scope

涉及 `shell/{main_shell,sidebar,titlebar}.rs`、`components/feedback.rs`、`views/view_shell.rs`、`modals/modal_host.rs` 和主题、语言刷新入口。依赖本组 Issue 06 提供的定向通知。

## Implementation Details

1. 让 Toast 层持有自己的订阅与定时器响应，保持最上层显示和点击范围。弹窗栈的打开、关闭及焦点恢复由宿主管理。移除不再必要的壳层转发，确认每个资源仍有可见消费者。
2. 按 `gpui-pre 0.3.15` 的 `Entity::cached(StyleRefinement)` 契约复用边界可确定的标题栏、侧栏和内容区。由外层给出确定尺寸，内容自适应区域保留自然测量。先测缓存命中再扩大范围。
3. 主题、语言、缩放、窗口尺寸、侧栏折叠及最大化状态变动应更新相关区域。保持搜索历史浮层、标题栏原生命中、弹窗遮罩、Tab 焦点循环与输入法行为。

## Acceptance Criteria

- [x] S3 中 Toast 自动消失和手动关闭都只更新浮层，不新增背景卡片构建或侧栏计数。前景输入和导航不被透明层阻断。
- [x] 列表滚动时稳定的标题栏和侧栏不重新构建。测试窗口切换主题、语言、缩放、窗口尺寸及折叠侧栏后更新相关区域和命中范围。
- [x] Windows 原生窗口最大化及还原后，图标和命中区域随窗口状态更新。
- [x] 聚焦搜索、打开两层弹窗、连续按 Esc，每次只退出允许关闭的一层，阻塞弹窗保留，最终焦点恢复。滚动位置与分页仍正确。

## Verification

通过真实主窗口测试记录各区域 `render` 和行构建次数。预热后推进 Toast 时钟，局部更新测试不要手动调用全窗口 `refresh`。运行 `cargo test -p yezi-gpui shell::`、`cargo test -p yezi-gpui modals::`、`cargo test -p yezi-gpui view_shell`。

## Comments

- GPUI 主窗口用例通过。Toast 超时与手动关闭时，后台安装行、侧栏计数、内容区与标题栏构建均为 0 次。鼠标点击关闭另测，搜索输入、历史浮层与侧栏折叠可用。长 README 插图就绪时正文扫描 4 次，背景行和侧栏计数 0 次。
- 滚轮滚动时标题栏和侧栏均构建 0 次。切页后恢复滚动位置，连续两次滚到底部只发出一次分页事件。语言、主题、缩放切换均触发三个区域更新。验证了窗口缩放、折叠后的布局和 Windows 标题栏拖拽、三键及遮罩命中。
- 搜索焦点在两层弹窗依次按 Esc 退出后恢复。安装确认弹窗拦截 Esc 和搜索快捷键，Tab 与 Shift+Tab 保持焦点在栈顶。
- Verification 列出的三个筛选依次通过 12、33、6 项，另通过 5 项反馈组件测试。开启追踪的单线程 `runtime_scenarios` 含忽略项共通过 10 项，其中单独复测的 3 个固定场景见[实测](../results.md)。
- Windows 独立测试桌面运行 `cargo test -p yezi-gpui --bin yezi-gpui -- --exact shell::scroll_benchmark::native_maximize_and_restore --ignored --nocapture --test-threads=1`，通过 1 项。原生窗口逻辑尺寸为 1280×860 → 2560×1400 → 1280×860。各阶段核对系统最大化状态、窗口与视口尺寸、绘制选用的最大化或还原图标、标题栏拖拽区、搜索区和窗口三键命中。最大化调用 GPUI 的 `zoom_window()`，还原沿用 Windows 原生控制按钮的 `SW_NORMAL`，仅操作本进程测试窗口。

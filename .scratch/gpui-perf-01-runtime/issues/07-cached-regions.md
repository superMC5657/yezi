# Issue 07 · 隔离 Toast 与弹窗，缓存固定尺寸的窗口区域

Status: ready-for-agent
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

- [ ] S3 中 Toast 自动消失和手动关闭都只更新浮层，不新增背景卡片构建或侧栏计数。前景输入和导航不被透明层阻断。
- [ ] 列表滚动时稳定的标题栏和侧栏不重新构建。切换主题、语言、窗口状态及折叠侧栏后没有陈旧文本或命中区域。
- [ ] 聚焦搜索、打开两层弹窗、连续按 Esc，每次只退出允许关闭的一层，阻塞弹窗保留，最终焦点恢复。滚动位置与分页仍正确。

## Verification

通过真实主窗口测试记录各区域 `render` 和行构建次数。预热后推进 Toast 时钟，局部更新测试不要手动调用全窗口 `refresh`。运行 `cargo test -p yezi-gpui shell::`、`cargo test -p yezi-gpui modals::`、`cargo test -p yezi-gpui view_shell`。

## Comments

# Issue 06 · 按变化范围通知页面、任务和图标消费者

Status: ready-for-agent
Priority: P0
Blocked by: 05
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

`AppStore::handle_core_event` 多个分支无条件通知。过期图标即使被拒绝也会触发 `AppStore` 更新。把本组 Issue 05 中的批次变化分别交给真正依赖它们的视图。

## Scope

涉及 `stores/app_store/{events,mod,navigation,install}.rs`、`stores/{app_event,icon_store,catalog_store}.rs`、`shell/`、`views/view_shell.rs`、`modals/modal_host.rs` 及实际订阅进度和资源的页面。

## Implementation Details

1. 用现有 Entity、窄化的事件或可比较的轻量状态表达变化，按批收集任务 ID、图标 ID、更新检查和结构变化。保留同步命令、异步任务完成、`AppEvent` 与恢复快照等非批处理入口。不要为比较而深拷贝整个 Store。
2. 数值进度仅驱动相关任务、卡片和应用详情。状态转换还需覆盖按钮可用性、下载数量与更新集合。`UpdateItemFound` 的详情失效和 `UpdateCheckFinished` 的快照替换仍执行。
3. 图标保持逐条世代与优先级判定。仅对实际变化的目标更新目录、搜索列表缓存和 Star 列表镜像，同批多次命中可合并回写。无变化时跳过通知，不能漏掉强制轮换与显式徽标。
4. 使 `MainShellView`、`Sidebar`、`ModalHost` 与页面只处理各自依赖。`ViewNearBottom` 和 Toast 仍送达订阅者，避免无数据变化时唤醒所有页面。

## Acceptance Criteria

- [ ] S2 纯进度批次至多对每个受影响范围派发一次汇总更新。无关页面不重算平台计数，弹窗栈不重复同步，任务详情与卡片的最终进度正确。
- [ ] 四路图标中旧世代及重复结果不会造成可见状态变化，接受的新命中和显式徽标能同步到对应列表。不同任务与图标不会相互覆盖。
- [ ] 更新发现、检查结束、登出、数据导入、快照重建、打开及关闭弹窗不会因收窄通知遗漏刷新。页面释放后无残留回调。

## Verification

用测试观察者分别统计领域事件、汇总通知和选择器执行次数。运行 `cargo test -p yezi-gpui stores::`、`cargo test -p yezi-gpui shell::` 和 `cargo test -p yezi-gpui modal_host`。

## Comments

# Android 18 · 下载管理、后台任务与通知

[总规格](../android-client/spec.md) · 前置 [17](../android-17-management/spec.md) · [下一步 19](../android-19-share/spec.md)

**交付目标**　用户能离开页面继续下载，管理任务和通知，并在回到应用后恢复准确状态。

## 用户路径与行为约定

05 的核心任务仍是唯一进度来源。Kotlin 按系统版本和任务类型选择[数据传输与后台调度方式](https://developer.android.com/develop/background-work/background-tasks/data-transfer-options)，提供可取消的用户发起传输和可延迟的本地提醒计算。工作线程和界面不能各开一份下载或重复写库。系统延后任务时显示上次成功时间，不承诺精确唤醒。

按 [ADR-0019](../../docs/adr/0019-asset-manual-cache-and-non-asset-auto-fetch.md)，已装应用与关注项目的启动检查、每日汇总、规则变化和恢复补查均只读本地快照。只有用户明确手动检查时才联网查询版本。同步目录、继续用户发起的下载和检查叶子自身版本各走独立策略。

应用内提醒不依赖系统通知。按需请求[通知权限](https://developer.android.com/develop/ui/compose/notifications/notification-permission)，拒绝后保留应用内入口，遵守系统对后台任务的通知要求。任务完成只进入待确认，不从后台发起安装。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，核心拥有传输身份与恢复规则，原生调度、目录授权和通知独立适配。前台任务不依赖后台许可。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，下载任务按状态展示进度和当前动作。目录授权、后台调度与通知设置分开，失败原因靠近对应任务。

## 实施工单

- [01 · 下载列表、导出目标与文件访问](issues/01-storage.md)
- [02 · 后台传输与任务恢复](issues/02-transfer.md)
- [03 · 检查频率与通知操作](issues/03-schedule.md)

## 跨端验收

在真机切换网络、关闭通知、退后台、重建进程并再次打开。每个任务只有一个终态，系统通知、应用内快照和文件结果一致。

[hooks/useDownloadTasks.ts](../../apps/tauri/src/app/hooks/useDownloadTasks.ts) · [installed/download_task_row.rs](../../apps/gpui/src/views/installed/download_task_row.rs) · [src/event_stream.rs](../../crates/yezi-core/src/event_stream.rs) · [adr/0041-core-event-ownership.md](../../docs/adr/0041-core-event-ownership.md)

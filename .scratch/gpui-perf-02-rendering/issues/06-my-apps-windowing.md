# Issue 06 · 虚拟化「我的应用」变高行与下载列表

Status: resolved
Priority: P1
Blocked by: 04
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

「我的应用」按全部筛选结果创建应用行和下载任务行。更新日志、行内编辑与二次确认会改变局部布局，需要支持变高行及稳定的交互状态。

## Scope

涉及 `views/installed/{mod,manage_model,installed_row,download_task_row,inline_version_editor,changelog_drawer}.rs`。复用 GPUI-PERF-01 的目录和平台投影、本组 Issue 04 的滚动边界与测试。

## Implementation Details

1. 复用稳定的筛选与排序索引，按当前筛选签构建可见行。将仅供数量与按钮可用性判断的数据和行元素分开，下载字节变化不重新筛选已安装应用。
2. 用支持变高的列表或等效布局处理更新日志及异步内容。行高失效时以首个可见应用及相对偏移恢复位置，目标被删除或过滤后夹取到有效范围。
3. 版本编辑草稿、展开项、复制反馈和确认计时器按应用或任务标识持有。滚出视口不触发隐式保存，行复用不能把输入、计时器或操作传给另一个应用。下载与应用详情复用同一任务状态。

## Acceptance Criteria

- [x] 按 S4 测试 1,000 条已安装数据与独立的下载任务夹具。折叠、展开、异步变高和切换排序后，无重叠、空白区或锚点错误。
- [x] 滚动中编辑版本再返回，Enter 仅提交目标项，Esc 不保存。确认超时、取消任务、迟到进度及清理已完成任务不会误操作其他行。
- [x] `yezi://view/updates` 能定位更新筛选签。隐藏、锁定、平台过滤、页内搜索、侧栏角标与「全部更新」目标保持原口径。

## Verification

用 GPUI 测试窗口与可控时钟覆盖展开、滚动、编辑和并发进度。运行 `cargo test -p yezi-gpui views::installed`、`cargo test -p yezi-gpui download_store` 和 `cargo test -p yezi-gpui main_shell_navigating_to_installed_view`。

## Comments

长列表、日志变高、重排锚点、版本编辑、定时取消确认及下载任务隔离通过。版本保存测到命令入口。见[本轮实测和验证边界](../results.md)。

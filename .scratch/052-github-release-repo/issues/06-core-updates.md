# 06 · 统一已安装应用、关注与本地收录的发布来源

Status: resolved
Repository: superMC5657/yezi
Blocked by: 04

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

覆盖 `crates/yezi-core/src/services/updates_check.rs`、`crates/yezi-catalog/src/repositories/detail_service.rs` 及其 `updates.rs`、`github/update_releases.rs` 和 `github/local_releases.rs`。

- 匿名 REST、登录手动 GraphQL、缓存检查按有效发布仓读取版本、发布时间、更新日志和所跟踪资产的摘要。保留现有刷新模式、请求预算、会话隔离和批次错误隔离。
- 本地收录批量保鲜分别读取源码仓统计与发布仓信息。发布证据和更新结果在原应用 ID 下记录当前来源，向安装流程提供可核对的目标发布身份。
- 版本比较、冻结、跳过、关注基线与通知保留原 ID。检查到新版只代表版本变化，宿主选包交给安装流程。不可用时不以本地占位值确认新版本，不把部分失败视为版本撤回。
- 检查完成写入前再次核对目录映射，避免旧批次覆盖新结果。保持包管理器专用通道原行为。

## 验收

- [x] A01、A02、A08、A12。模拟已安装旧版，分别验证手动、后台及关注检查的来源、原 ID、冻结和跳过。
- [x] A07、A09、A10、A13。混合批次中单仓失败不污染其他应用。相同 tag 换仓、迟到回包和离线恢复不制造虚假更新。
- [x] 同一应用从更新列表进入详情时可核对目标记录，不能用源码仓版本替换更新目标。

## Comments

匿名、登录和缓存路径均按原 ID 返回目标。关注、已安装与本地保鲜见 A07、A12、A13。 [验收记录](../acceptance.md#执行记录)

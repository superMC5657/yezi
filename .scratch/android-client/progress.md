# Android 09A–22 · 执行进度

主控维护。工作会话只读此文件，结论写入各步 `evidence/` 和工单 Comments。[总规格](spec.md) · [功能对照](coverage.md)

本轮范围是 11 和 12，均已完成。下一步是 [13](../android-13-library/spec.md)，13–22 等待用户指示。

## 约定

- 每步两个会话：开发，Review & Fix。会话依次运行，共用 `dev-android` 检出目录，不推送远程。
- 审查基线是该步开发开始前的 HEAD，两轮审查都使用同一基线。
- 每步最多 Review → Fix → Review → Fix。第二轮修复后只跑测试。
- 恢复时先看下表，再核对 `git log` 和对应会话，从第一个未完成的行继续。

## 阶段

| 步骤 | 会话 | 审查基线 | 状态 | 审查轮次 | 提交 | 验收 |
| --- | --- | --- | --- | --- | --- | --- |
| 09A | 本轮之前完成 | 见证据 | 完成 | 2 | 截至 `1cf77df7` | [复验](../android-09a-platform/evidence/review/README.md) |
| 10 | 本轮之前完成 | 见证据 | 完成 | 2 | 截至 `62e51e35` | [复验](../android-10-account/evidence/review/README.md) |
| 11 开发 | `local_89d541f1-5e1c-4c40-b653-c467d77ae43e` | `d76de07c68731021c39284b23657554f9a1ded62` | 完成 | – | `00dbe41e`–`fe2499ef`，10 个 | 12 条中 11 条通过，11-01 第 4 条的分享留给 19。[证据](../android-11-discovery/evidence/README.md) |
| 11 Review & Fix | `local_1c983283-554c-44d2-b12e-7a41b73de800` | `d76de07c68731021c39284b23657554f9a1ded62` | 完成 | 2 | `526c0d63`–`90dc1cd5`，11 个 | Standards 25 项、Spec 22 项均已修复，最终产品 `a9b7d5af`。[复验](../android-11-discovery/evidence/review/README.md) |
| 12 开发 | `local_57c0e466-9937-4ddb-817b-3e00a1a1ae3d` | `23bbd4fb3ab8546a0b887864ed51c9ad8425b660` | 完成，中途因额度中断后续跑 | – | `23b8fa61`–`4949cabc`，12 个 | 13 条全部通过，iOS 为宿主模拟。[证据](../android-12-detail/evidence/README.md) |
| 12 Review & Fix | `local_e4a6cc87-c638-463b-a0e1-3da424f7762a` | `23bbd4fb3ab8546a0b887864ed51c9ad8425b660` | 完成 | 2 | `4a503a7b`–`3163b627`，9 个 | Standards 29 项、Spec 19 项已处理，最近浏览编排的合并登记为后续，最终产品 `f471c2a7`。[复验](../android-12-detail/evidence/review/README.md) |

## 阻塞与未验证

- ARM64 真机和正式发布条件未通过，沿用 [08 的结论](../android-08-release/evidence/decision.md)。
- 11-01 第 4 条的分享由 19-03 复验，「移入收录」由 15-01 接入。
- 11 没有真实 GitHub 登录、API 24 和 iOS 设备证据。整榜限流只用固定响应验证，桌面窗口没有人工操作。
- 12 没有真实 GitHub 登录、API 24、iOS 设备和写出时空间不足的设备证据，桌面窗口没有人工操作。
- 12 的后续有两项：两桌面端最近浏览的编排合并到核心，公共清单更新 FlClash 的发布仓。

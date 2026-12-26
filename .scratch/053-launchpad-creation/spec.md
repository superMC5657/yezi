# 053 · 广场第一阶段 · 作品与创作过程

**目标**　让用户在广场发现 Vibe Coding 作品，了解作者用过哪些工具、遇到了什么困难、做了哪些取舍，并能直接在项目下追问。

**状态**　需求待评审，等当前 UI 重构完成后启动。实施前对照重构后的界面和共享组件核实入口。此阶段沿用现有投稿、静态清单与 GitHub Discussions，无需新增在线服务。

## 用户如何使用

1. **作者投稿。** 展开可选的「创作分享」，主动标记 Vibe Coding，选填 AI 工具、模型、技术栈、开发耗时、创作动机、经验和公开提示词。允许只写手记。原有短自荐语和普通投稿流程保持不变。
2. **作者确认。** 预览实际公开的内容，确认没有密钥、私有代码或个人信息。区分投稿人与项目作者。第三方投稿不能代替作者发言，也不能覆盖已确认的经历。允许后续替换或撤回。
3. **读者发现。** 在现有分类和搜索之上增加 Vibe Coding 筛选。只有作者明确标记的作品才显示标签。没有标记不代表没有使用 AI。
4. **读者追问。** 详情按需展示手记，提供作者主页、复制公开提示词和原有讨论入口。讨论加载失败时仍可阅读清单里的内容。

不要求作者写教程，不开发课程或 AI 生成工具。项目群聊和离线提醒归入[第二阶段](../054-launchpad-chat/spec.md)。

## 工单与顺序

| 开发项 | 落点 | 前置 |
| --- | --- | --- |
| [01 定义创作信息和作者确认规则](issues/01-creation-contract.md) | Yezi 与数据仓 | UI 重构完成 |
| [02 扩展投稿审核、清单生成与撤回](issues/02-manifest.md) | yezi-launchpad | 01 |
| [03 实现共享投稿与清单读取](issues/03-core.md) | Rust 核心 | 01 |
| [04 接入两端投稿与预览](issues/04-submission.md) | Tauri、GPUI、Demo | 02、03 |
| [05 展示创作手记与筛选，验收第一阶段](issues/05-discovery.md) | 两端广场 | 04 |

01 先确定字段含义和共用样例，字段长度等数值待评审。02 与 03 可并行。先上线兼容的读取和审核能力，再开放客户端投稿。

## 实现边界

- 依照[广场现有约定](../../docs/adr/0029-launchpad-social-discovery-and-isolated-manifest.md)，独立仓库 `superMC5657/yezi-launchpad` 负责 Issue 表单、审核、生成与发布。02 在该仓库落地。两仓使用同一组脱敏样例。
- Tauri 的 `buildLaunchpadIssueUrl` 和 GPUI 的 `launchpad_submit.rs` 汇入[共享服务](../../crates/yezi-core/src/services/launchpad.rs)的 `build_launchpad_issue_url`。读取讨论和追问分别走 `get_launchpad_discussion`、`add_launchpad_comment`。共享核心负责校验、筛选与快照兼容。
- 请求键用 camelCase，响应和事件字段用 snake_case。Demo 使用相同契约和本地样例。界面遵循[计数规范](../../docs/guides/count-display.md)。

## 交付验收

- 用普通投稿和带创作信息的投稿各走一遍预览、审核、发布、浏览和追问，再验证补充、替换及撤回。JbGit 可作公开样本，未经作者确认的开发经历只用于虚构测试项目。
- 新旧清单双向兼容，原有浏览、安装、投稿和讨论正常。断网可读有效快照，延迟、失败和切换项目时不串内容。
- 在两端和 Demo 核对展示与交互，记录数据仓和共享核心测试结果。通过 [05 验收](issues/05-discovery.md) 后再启动实时交流。

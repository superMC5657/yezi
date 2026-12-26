# 02　扩展投稿审核、清单生成与撤回

Status: needs-triage

[第一阶段](../spec.md) · yezi-launchpad · 依赖 01

## 交付

在独立仓库 `superMC5657/yezi-launchpad` 修改 `.github/ISSUE_TEMPLATE/submit-launchpad.yml`、`schema/launchpad.schema.json`、投稿解析与审核、`scripts/issue-to-pr.mjs`、构建和校验脚本。现有 schema 禁止额外字段，须同时更新条目来源与导出清单。仅发布经确认的创作信息，记录审核依据但不导出私有材料。

## 验收

- 普通上架、补充、替换、撤回、旧客户端再次投稿和下架恢复各有构建测试。第三方投稿不覆盖已确认的手记。字段无效时标出错误与修正方法。
- 多行文本含 Markdown 标题、中文、表情、链接或表单同名字段时完整往返，不能改写其他字段。验证仓库审核后的清单及刷新热度流程均保留合法内容。
- 以现有清单版本做双向兼容测试。构建检查导出大小与客户端 512 KiB 快照上限，超限时保留上一次可用版本并报告具体原因。

## Comments

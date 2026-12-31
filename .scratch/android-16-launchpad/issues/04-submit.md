# Android 16-04 · 邀请校验、投稿预检与网页提交

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [16-03](./03-write.md)

## 交付

支持网页入口、应用内预检、仓库和分类、自荐语、免费和现有置顶档位、邀请校验、预览和 Issue 表单。保留现有讨论绑定流程。

桌面行为参照 `build_launchpad_issue_url`、`validate_launchpad_invites`、`preflight_launchpad_submission`。

## 验收

- [ ] 无效邀请、许可不符、无可用发布、预检失败时保留表单并定位原因。
- [ ] 修改内容后旧预检失效，只有用户明确选择才打开投稿页。返回不宣称上架成功。

## Comments

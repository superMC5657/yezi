# Android 16-03 · 评论、回复、顶帖与表情

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [16-02](./02-read.md)

## 交付

登录后支持发评论、回复、主帖及评论顶帖、表情反应和撤销。保存当前编辑内容，绑定账号、作品、讨论和回复目标。

桌面行为参照 `add_launchpad_comment`、`toggle_launchpad_upvote`、`toggle_launchpad_comment_upvote`、`toggle_launchpad_reaction`。

## 验收

- [ ] 同项目换帖保留文字并清空回复目标，明确确认后再使用。账号或项目切换不得转交草稿。
- [ ] 写失败保留文本并恢复计数，结果不确定先核对，不自动重复发送。

## Comments

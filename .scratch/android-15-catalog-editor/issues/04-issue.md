# Android 15-04 · 预填官方 Issue 与登记提交

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [15-03](./03-overlay.md)

## 交付

生成申请预览、可复制载荷与 GitHub 地址。用户在浏览器提交后填写并校验 Issue 链接，支持查看进度、撤回本地标记和重新申请。

桌面行为参照 `withdraw_submitted`、`mark_submitted`、`get_custom_app_pr_url`、`get_custom_app_pr_payload`。

## 验收

- [ ] 浏览器取消、错误仓库、重复提交与超长载荷均有处理。打开网页不写已提交。
- [ ] 已提交项目保持可搜，撤回本地标记不会关闭远程 Issue，转正后禁止重复申请。

## Comments

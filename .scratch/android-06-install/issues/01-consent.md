# Android 06-01 · 确认安装目标和来源授权

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-04](../../android-05-download/issues/04-progress.md)

## 交付

展示应用、包名、版本、来源及摘要结论。仅在具备安装能力的构建中声明 `REQUEST_INSTALL_PACKAGES`，在用户主动安装时才检查来源授权，提供可退出的系统设置流程。对照 02 的浏览构建核对合并后的 Manifest。

## 验收

- [ ] 缺少官方摘要时要求额外确认。包名冲突或文件变化时阻断。
- [ ] 拒绝授权、设置返回、旋转和重复点击均不自动提交或反复弹窗。

## Comments

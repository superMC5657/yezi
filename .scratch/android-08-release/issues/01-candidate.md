# Android 08-01 · 生成可复验候选包

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-03](../../android-07-updates/issues/03-upgrade.md)

## 交付

固定工具链和应用身份，独立构建 Android APK。核对包名、版本码、ABI、证书和摘要，记录签名材料来源类别，不记录私密内容。

## 验收

- [ ] 同签名旧版可以覆盖升级并保留数据。缺少正式签名时明确标记测试包和未通过项。
- [ ] 桌面标签、发布配置、更新清单不受影响。没有上传、标签推送或正式发布动作。

## Comments

# Android 07-02 · 手动检查发布版本

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-01](01-inventory.md)

## 交付

按关联项目和有效发布仓发起检查，复用更新规则与缓存。把发现新 Release 与包版本已确认可升级分开。

## 验收

- [ ] 部分失败保留其余项目。迟到批次、换仓、无候选均不能覆盖更可信的结果。
- [ ] 检查本身不下载 APK。桌面更新检查和规则测试继续通过。

## Comments

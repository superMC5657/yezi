# Android 04-01 · 保留 ABI 和构建资产证据

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [03-03](../../android-03-catalog/issues/03-favorites.md)

## 交付

把 Kotlin 提供的有序 ABI 与进程架构分开。对原始文件名和同版信息建回放样本，区分显式架构、显式通用和未知。

## 验收

- [ ] 无架构 APK 的旧展示字段不会变成设备兼容性证据。
- [ ] 对同一发布版本打乱输入顺序后结果一致，Android 设备能力缺失可表达。

## Comments

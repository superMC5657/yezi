# Android 05-01 · 提取共享传输与摘要校验

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [04-03](../../android-04-assets/issues/03-selection.md)

## 交付

补充 ADR-0035 的下载职责划分。从桌面下载路径提取传输、镜像、流式摘要、进度和取消语义，桌面落盘与安装执行保留原路径。

## 验收

- [ ] 本地 HTTP 样本覆盖重定向、截断、无长度、镜像及预期摘要缺失或错误。
- [ ] 两个桌面端仍能下载、取消并接收终态，Android 依赖树没有重新引入桌面包。

## Comments

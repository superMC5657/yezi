# Android 04-02 · 实现 Android 候选选择

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [04-01](01-evidence.md)

## 交付

在 yezi-assets 处理 Android 独立 APK 候选，在核心绑定有效发布仓和 ReleaseTarget。返回候选、排除原因、需用户选择的变体。

## 验收

- [ ] 逐项回放本步样例，未知架构、拆分包和多渠道均不误选。
- [ ] 有无可信包名映射分别测试。项目或发布仓变化时旧选择失效，未收录项目仍能浏览。
- [ ] 旧缓存、在线详情和刷新路径一致。桌面选包与仅下载回放不变。

## Comments

# Android 14-02 · 信号同步与画像看板

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [14-01](./01-shelves.md)

## 交付

实现本地和 GitHub 信号独立开关、计数、偏好摘要、最近同步时间、手动同步及登录后按策略更新 Star、Fork、自有仓库信号。

桌面行为参照 `get_affinity_profile_summary`、`sync_affinity_signals`。

## 验收

- [ ] 分别关闭任一来源后重算，双关后返回编辑精选，重新进入可读到已保存设置。
- [ ] 同步中退出、关闭来源、失败和 304 不会把过期信号重新纳入画像。

## Comments

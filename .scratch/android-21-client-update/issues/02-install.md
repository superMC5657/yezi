# Android 21-02 · 下载、取消与系统授权升级

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [21-01](./01-offer.md)

## 交付

直接分发渠道复用受控传输和安装会话，增加叶子专属的来源及签名核对。检查失败不得降级为普通下载后安装。

桌面行为参照 `client_update_download`、`client_update_cancel`。

## 验收

- [ ] 取消后可重试，摘要缺失或不符、错误签名和降级全部阻断。
- [ ] 商店渠道只触发允许的更新动作，用户拒绝不重复唤起系统页面。

## Comments

# Android 10-01 · 设备码登录与浏览器返回

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-03](../../android-09-settings/issues/03-sources.md)

## 交付

支持账号入口、默认与自定义 Client ID、复制用户码、打开系统浏览器和继续轮询。保持单个有效尝试，遵守轮询间隔、降速及连续错误处理。

桌面行为参照 `oauth_device_start`、`oauth_device_poll`。

## 验收

- [ ] 等待、拒绝、过期、取消和断网分别可恢复。旋转或重复点击不增加轮询。
- [ ] 旧登录完成不能覆盖第二次尝试，进程重建无法恢复时清晰提示重新登录。

## Comments

# Android 09-01 · 外观、语言与偏好持久化

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [08-03](../../android-08-release/issues/03-decision.md)

## 交付

接入深色、浅色、跟随系统、中英文、字号和界面缩放。复用可共享的文案键，处理系统字体缩放、返回焦点与读屏标签。

桌面行为参照 `get_runtime_config`、`get_settings`、`ui_prefs_get`、`ui_prefs_set`、`save_setting`。

## 验收

- [ ] 快速切换后最后一次确认值跨重启保留。模拟较早写入失败，不能回滚较新的成功值。
- [ ] 大字号、窄屏和横屏下主操作可见，布局与计数规则沿用仓库约定。

## Comments

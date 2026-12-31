# Android 12-02 · README 多语言和资源渲染

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [12-01](./01-metadata.md)

## 交付

复用正文准备与语言变体，实现章节锚点、相对链接、代码块、表格、图片、徽章、复制和外链。图片支持进入预览、前后切换、双指缩放、平移、复位和复制。远端内容不可调用本地命令。

桌面行为参照 `prepare_readme`、`get_readme_variants`、`fetch_or_cache_asset_url`、`open_url`。

## 验收

- [ ] 长文、缺图、畸形链接、切换语言和正文超时可恢复。缓存有旧正文时继续可读。
- [ ] 从预览返回原阅读位置，切换图片时重置缩放。图片缺失或系统复制失败可恢复。
- [ ] 不执行远端脚本，不把访问令牌送给外链。没有插件工具栏。

## Comments

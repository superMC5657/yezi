# Android 09-02 · 镜像、代理、测速与配额

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-01](./01-appearance.md)

## 交付

支持直连、切换和保存自定义下载镜像前缀、测速。该输入只设置 `active_mirror`，不修改系统代理。保存和测速复用 [镜像校验](../../../crates/yezi-net/src/mirror.rs)，自定义镜像只接受 HTTPS 域名，拒绝明文 HTTP、裸 IP 和内嵌凭据。

[系统代理探测](../../../crates/yezi-net/src/proxy/mod.rs) 在 Android 目标默认直连。由 Kotlin 提供能读取的代理配置和网络变化，核心按 ADR-0025 选择路由、刷新连接池。区分无代理与无法解析的配置，后者给出明确提示。显示各托管源配额及 GitHub REST Core、Search、GraphQL 的额度、重置和未知状态。

桌面行为参照 `switch_mirror`、`list_host_quotas`、`test_proxy`。

## 验收

- [ ] 切换网络验证系统代理生效、更新和取消。选择直连表示不使用下载镜像，仍遵循系统代理。镜像自身请求按核心规则处理。
- [ ] 固定请求验证登录与 API 不经下载镜像，校验清单与非 GitHub 文件不改写，测速失败保留上次有效配置。
- [ ] 网络切换或换账号后旧测速和旧配额事件不覆盖新会话。不得在提示或日志泄露代理凭据。

## Comments

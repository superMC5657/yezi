# Android 10 · GitHub 登录、账号与会话

[总规格](../android-client/spec.md) · 前置 [09](../android-09-settings/spec.md) · [下一步 11](../android-11-discovery/spec.md)

**交付目标**　用户能通过设备码登录、查看账号与授权状态、退出账号和重新授权。

## 用户路径与行为约定

「我的」的头像和设置账号卡使用同一会话。未登录时保留匿名浏览。需要授权的操作解释用途并保留返回位置，登录成功后由用户再次确认写操作。使用 [GitHub 设备流程](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow)，不在应用内收集 GitHub 密码。

区分设备码会话、GitHub 用户身份和托管源访问配置。凭据只能由核心持有或经受控系统接口保存。沿用 ADR-0020 的凭据隔离与备份白名单。若移动端采用 [Android Keystore](https://developer.android.com/privacy-and-security/keystore)，须先明确修订 ADR-0020 的存储决策，保留桌面兼容性。退出清理账号数据，保留本地收藏、草稿及应用管理记录。

## 实施工单

- [01 · 设备码登录与浏览器返回](issues/01-device.md)
- [02 · 账号快照、凭据保护与失效](issues/02-session.md)
- [03 · 统一登录提示与账号切换](issues/03-actions.md)

## 跨端验收

用两组模拟账号验证登录、拒绝、超时、401、退出、重登。旧账号的内容或操作不能写入新账号。

[components/OAuthAccountCard.tsx](../../apps/tauri/src/components/OAuthAccountCard.tsx) · [settings/oauth_account_card.rs](../../apps/gpui/src/views/settings/oauth_account_card.rs) · [services/oauth.rs](../../crates/yezi-core/src/services/oauth.rs) · [adr/0020-token-plaintext-risk-acceptance.md](../../docs/adr/0020-token-plaintext-risk-acceptance.md)

# Android 09 · 设置中心、网络与清单

[总规格](../android-client/spec.md) · 前置 [08](../android-08-release/spec.md) · [下一步 09A](../android-09a-platform/spec.md)

[两轮隔离复验完成](evidence/review/README.md)。原验收范围保持不变。

**交付目标**　用户能切换外观和语言、调整网络并管理额外收录源。

## 用户路径与行为约定

从「我的」进入设置，按外观、更新与规则、存储与安装、网络、用户画像、数据与备份分组。功能随对应工单接入，不展示空分组。10 补账号、13 补关注、14 补画像、17–18 补规则与存储、20 补备份、21 补客户端更新。组内锚点和返回位置可恢复。

按 [ADR-0008](../../docs/adr/0008-outbound-proxy-oauth-hardening-and-settings-restructure.md)，详情缓存期限取自核心配置，图标和通用资源自动淘汰，设置页不提供 TTL 调节或通用缓存清理。17 的清理操作仅适用于非活动下载副本。

设置取自同一份核心快照，编译锁和可用值由核心决定。持久化失败只回滚对应键，启动读取和导入前发出的旧请求不能覆盖新值。应用偏好与业务设置分开，手机导航状态不写入桌面窗口设置。

## 后续回归

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，由 [09A-03](../android-09a-platform/issues/03-regression.md) 承接。复核系统外观、代理和文档授权。设置按任务分组，常用值行内可见。编辑、授权和失败恢复保留当前上下文。

## 实施工单

- [01 · 外观、语言与偏好持久化](issues/01-appearance.md)
- [02 · 镜像、代理、测速与配额](issues/02-network.md)
- [03 · 清单源编辑、同步与详情缓存](issues/03-sources.md)

## 跨端验收

在慢网下换主题、切语言、切镜像并同步清单。杀进程后配置与已确认结果一致，断网可搜索旧目录。

[SettingsView/sections](../../apps/tauri/src/views/SettingsView/sections) · [views/settings](../../apps/gpui/src/views/settings) · [services/settings.rs](../../crates/yezi-core/src/services/settings.rs) · [adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md](../../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)

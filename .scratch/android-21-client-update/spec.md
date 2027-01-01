# Android 21 · 叶子自身更新与渠道隔离

[总规格](../android-client/spec.md) · 前置 [20](../android-20-data/spec.md) · [下一步 22](../android-22-parity/spec.md)

**交付目标**　用户可以检查叶子自身版本、查看说明、取消或重试更新，并在重开后确认升级结果。

## 用户路径与行为约定

设置中的「叶子更新」与「我的应用」明确分开。共用版本展示、检查、进度、取消、重试及失败语义。客户端发行来源只接受受信任的 Android 发布配置。不能把任意目录条目、桌面更新清单、桌面二进制或普通 APK 当成叶子自身更新。

首发直接分发渠道按 08 的包身份和签名归属设计。检查可信发布元数据、目标包名、签名兼容、递增版本码和摘要，再由用户确认进入系统安装。商店渠道按渠道提供的更新路径处理，遵守 [Google Play 安装权限政策](https://support.google.com/googleplay/android-developer/answer/12085295)，不以直接下载替代商店更新。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，客户端更新由分发渠道单独决定。第三方安装权限不授予自更新资格，版本展示不依赖 APK。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，叶子自身更新与第三方应用更新分开显示。版本、渠道和当前动作优先，更新说明可展开。

## 实施工单

- [01 · 客户端版本与更新来源](issues/01-offer.md)
- [02 · 下载、取消与系统授权升级](issues/02-install.md)
- [03 · 跨进程升级结果与数据保留](issues/03-recover.md)

## 跨端验收

用受控签名的两版叶子验证升级后重开、数据保留、取消和恢复。替换为错误包、旧版或桌面清单时必须拒绝。

[components/ClientUpdateRow.tsx](../../apps/tauri/src/components/ClientUpdateRow.tsx) · [settings/client_update_row.rs](../../apps/gpui/src/views/settings/client_update_row.rs) · [services/client_update.rs](../../crates/yezi-core/src/services/client_update.rs) · [android-08-release/spec.md](../../.scratch/android-08-release/spec.md)

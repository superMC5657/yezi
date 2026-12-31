# Android 08 · 首版候选决定

**不进入正式发布评审。** 2027-01-01，`dev-android` 本地验收。可以保留隔离包继续开发。未签发正式候选，未上架、发布、推送或创建标签。本阶段止于 08，完整候选仍需 [22 验收](../../android-22-parity/spec.md)。

[复验包 #4006 → #4007、系统升级、双壳复跑和 09–22 交接](review/README.md)沿用此决定。下表的设备和回放记录对应原交付 `df3d7424`，两批测试证书不同。

## 证据与判定

| 范围 | 结果 | 证据与剩余条件 |
| --- | --- | --- |
| [01 核心](../../android-01-core/issues/04-link.md) | ARM64 编译链接、Windows 回归通过 | [双壳、通道与 01 对照](desktop.md)、[移动依赖与 ELF](audit.md)。Linux、macOS 原生测试与远程 CI 未执行 |
| [02 壳与启动](../../android-02-shell/issues/04-device.md) | API 24 有条件通过，36 通过 | [API 24](api24.md) 在 WebView 113 可用，系统镜像的 52 只能提示更新。[API 36](device/README.md) 为 WebView 133。模拟器不能证明真机系统栏、回调或 ROM 行为 |
| [03 浏览与收藏](../../android-03-catalog/issues/03-favorites.md) | 模拟器通过 | 两台模拟器均完成离线 LocalSend 搜索、收藏、升级和进程恢复。[同条件性能](perf/README.md)单列 |
| [04 选包](../../android-04-assets/issues/03-selection.md) | 固定输入与模拟器通过 | [单 APK、同级变体和换仓](../../android-04-assets/evidence/review/README.md)、[本轮确认页](browser/mobile-recommended.png)。ARM64 实际 ABI 反馈受阻 |
| [05 前台下载](../../android-05-download/issues/04-progress.md) | 本地回放通过 | [传输、取消、中断、摘要及身份](managed/README.md)、[权限和离线 HTTPS](audit.md)。未连接实际发布仓或第三方下载服务 |
| [06 确认和安装](../../android-06-install/issues/03-reconcile.md) | 两台模拟器的自有样本回放通过 | [API 24 限制与修复](api24.md)、[API 36 拒绝、回收和核对](managed/README.md)。API 25、真实低内存压力和真机待补 |
| [07 管理与更新](../../android-07-updates/issues/03-upgrade.md) | 模拟器回放通过 | [发现更新、覆盖、启动、取消和卸载](managed/README.md)，[历史竞态与恢复](../../android-07-updates/evidence/review/emulator/README.md)。真机未通过验收 |
| 08 本地包 | 测试渠道通过，正式渠道受阻 | [包名、工具链、证书与校验](candidate.md)，[设备与回归](../issues/02-matrix.md)。签名归属、地区和渠道未决定。回放加入临时信任和自有项目，不能替代未改包的实际联网全链验证 |

## 三种身份与渠道

1. 本轮仅有 `com.yezi.mobile.test`，#4004 → #4005，临时证书，禁止作为公开下载。调试回放与磁盘回放有独立身份。`com.yezi.mobile` 是 [ADR-0044](../../../docs/adr/0044-android-shell.md) 规定的分发 ID，尚无本阶段的正式签名候选。没有已发布的 08 版本。
2. 直接 APK 分发仍待确定目标地区、责任人、证书长期保管与恢复办法，以及独立的版本码序列。按 [Android 开发者验证](https://developer.android.com/developer-verification) 与[登记指南](https://developer.android.com/developer-verification/guides)复核认证设备、分发方式和地区。官方列出的首批地区为巴西、印度尼西亚、新加坡和泰国，涉及 2026-09-30 起的参与商店和 API 26 以上认证设备，2027 年继续扩展。公开分发前核实适用规则、身份和实际签名包名归属。没有操作任何控制台或账户。
3. 若选 Play，另核对当时的目标 API、AAB、Play App Signing、上传证书和覆盖更新连续性。根据 [Google Play 安装权限政策](https://support.google.com/googleplay/android-developer/answer/12085295)，需要核实核心功能与允许用途、用户主动操作、权限声明和自更新限制。当前无资格认定、商店审核或分发许可。若该渠道不允许，须单独评估去除安装权限的浏览版并重跑对应矩阵，不能用本地安装结果替代。

## 复测与撤回

- 获准的空白 ARM64 测试机接入后，先核对两份双 ABI 文件的证书、SHA-256 和 `pm path`。按[指南](../../../docs/guides/android-shell.md)新装 #4004，飞行模式启动、核对 ABI、收藏。系统安装 #4005，复核实际版本、文件、收藏、缓存和冷开。另测 ARM64 单包全新安装。用受控仓和自有应用补齐拒绝、取消、断网、低内存回收、升级、签名冲突、打开、卸载及日志和请求，替换为正式身份后完整复测。原厂旧 WebView 不可更新的设备不能计可用。不得将 113 推断为所有机型的精确最低版本。
- 如出现启动、权限、身份核验、误报成功、丢数据或隐私问题，停止扩大发放，撤下渠道链接并保留问题包的版本、摘要和设备复现条件。通知受影响测试者暂停安装。修复包保持同一分发 ID 和兼容证书，版本码高于已发最高值，先验证原地覆盖、旧数据与未决会话，再逐步恢复。不强制降级、不清数据、不以重签替换证书。当前一次性测试证书已销毁，需使用留存配对文件复验或另建空白环境重做新的一对，不能声称能为这批包续签。

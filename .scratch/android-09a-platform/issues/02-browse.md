# Android 09A-02 · 浏览与 Android 操作隔离

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09A-01](01-capabilities.md)

## 交付

按[能力矩阵](../spec.md#能力矩阵)接入 09A-01 的只读快照。统一 [启动预览](../../../apps/mobile/src-tauri/src/session.rs)、[首页](../../../apps/mobile/src-tauri/src/session/browse.rs)和[发现页](../../../apps/mobile/src/DiscoverPage.tsx)的默认平台，清除条件时恢复运行平台，返回时保留用户显式选择。

沿用[核心门面](../../../crates/yezi-core/src/services/facades.rs)的 `browse_detail` 与 `browse_android_detail`。后者传入空设备仍会计算 Android 候选，通用详情须走前者。分别按能力启用设备信息、下载与安装监听，保留现有 Android 命令及回执。

## 验收

- [x] 用长名称、多候选、核验失败和待确认样本复核 04–07。任务行区分下载、核验和安装，确认视图能读全目标、版本、来源及风险。卸载与解除关联入口可辨。
- [x] 首页窄屏主推不挤占列表，详情保留来源、版本及风险。用同一目录对比浅色和深色截图，检查行对齐、重复标题与多余边框。
- [x] 固定 Android 独占、iOS 独占、双平台项目。模拟 iOS 时启动预览和首页不混入 Android 独占项目，发现页首次只见后两项。切换 Android 或选空后返回保持选择，重置后恢复 iOS。离线详情和收藏重启可用。
- [x] 模拟 iOS 时冷启动和详情不调用 Android 设备、下载、安装或已装应用查询，不显示 Android 设备文案。旧入口、迟到详情和直接调用不触发安装或清空记录。
- [x] 两版 Android 读取设备失败仍可浏览。浏览版能选包、下载与核验，无安装和管理入口。沿用 [06 的同签名切换场景](../../android-06-install/evidence/review/emulator/README.md)，浏览版保留未消费回执，换回安装版后只对账一次，不重复提交。安装版复验取消、拒绝、升级和卸载。

## Comments

### 2027-01-01 · 09A 本地开发验证

分诊后按原规格实施。基线 `4e49d3cd`，产品 `12039b9d`，仅本地 dev-android。

首页、发现、详情、我的、任务、确认和管理按能力分开，筛选不改设备能力。三组固定输入、缺设备读数、无桥、空筛选恢复、过期路由与迟到结果见[宿主矩阵](../evidence/README.md)。[前后图](../evidence/visual.md)含窄屏长名称、多候选、核验失败、目标与风险滚读、卸载与解除关联。

[两渠道和样本](../evidence/device.md)与[实际调用记录](../evidence/journey.txt)覆盖浏览版下载核验、拒绝直接请求，安装版拒绝授权、授权后再确认、取消、进程回收、同签名覆盖、恢复 #25、升级 #26、打开和卸载。浏览版保留未决行和回执，原样安装版无样本可见性时仍待确认，具备可见性后同一行只对账一次。固定响应回放与原样包分列。模拟 iOS 只验证宿主契约，未接入真实第三方仓库。

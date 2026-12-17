# Issue 03 · 自动更新保留已安装的发行版和构建变体

Status: resolved
Blocked by: 01

[S01 · deb 选包、封存与系统授权](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-02**。直接前置为 [01](01-deb-integration.md)。直接后续为 [10](../../03-deb-inventory/issues/10-deb-release-version.md)、[17](../../05-selection-results/issues/17-asset-compatibility.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

已装 Ubuntu 22.04 amd64 构建。新 Release 同时发布 Debian 12 与多个 Ubuntu 构建，默认排序曾选中 Debian 12。

## 生产入口

- `installer/{download.rs:145,deb/install.rs:45,plan.rs:982}`
- `crates/yezi-assets/src/{single.rs,rank.rs}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 构建资产的文件名解析和兼容度放在 yezi-assets，宿主环境与安装实例的选择规则留在安装引擎。用旧 asset_name、已核实的包身份、宿主发行版及架构共同判断。
2. 优先兼容的原变体，区分发行版、发行版版本、频道与架构。明确不兼容时排除，未知字段不得造成唯一合理资产被一概拒绝。避免按文件名字典序决定产品。
3. 仅当仍有多个不等价的合理候选时提供已有选包交互，批量任务跳过并说明原因。显式选择要经过下载后的控制字段核对。

## 实施验收清单

- [x] 固定 WezTerm 多发行版和同名 stable/canary 输入，打乱 Release 顺序，验证最终 HTTP 实际请求文件。
- [x] 验证仓库名、deb 包名、资产前缀不同，只有一个通用包，旧资产消失，以及 all、amd64、arm64 并存。
- [x] 缺少变体信息的单一正常包可安装。存在真实冲突时无错误自动安装，错误包或架构在授权前停止。

## 边界与交付

仅使用可离线复现的真实命名样例及合成包。不要维护所有发行版的推测映射表。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

- 从原资产名读取发行版/版本与频道，共享资产解析支持 Debian、Ubuntu 常见代号和独立版本段；缺少原发行版时再参照系统 os-release。结合已登记包名、原产品名和架构，无法区分时提示明确选包，封存后仍按真实 control 字段复核。
- 真实 Facade/HTTP 回归 1/1：合成包由 1.0→2.0，新增在前的 Debian 12 和在后的 Canary；请求日志确认只下载原 Ubuntu 22.04 通道，并实际配置/卸载。资产解析定向测试 1/1 含 WezTerm 命名；不是在真实 Ubuntu 上安装 WezTerm。

- 真实 HTTP 回归以 WezTerm-Ubuntu22.04、Debian12、Canary 为名，底层合成控制包为 review-ide。从 1.0.0 到 2.0.0 再到 2.0.1 翻转 Release 顺序，未请求错误资产。另验四名可不同、原文件消失、唯一通用包、amd64/arm64/all、多个不等价候选和控制字段不匹配。隔离 Core 5/5、Desktop deb 25/25，择包定向 1/1。

集成复核：cafd0acb 合并后的通用构建过滤位于 deb 专用架构与包身份匹配之前。单独的择包用例不能证明文件改名或已登记外来架构的完整自动升级，因此暂重开。须经 Core/HTTP 实际下载和最终 control 身份校验复测正反例。
- 与跨产品通用过滤整合后，补跑隔离外来架构回归：旧实现复现品牌改名后选择阶段失败。修复后以 dpkg 实际登记的外来架构安装旧包，品牌改名升级只下载匹配该架构的包；控制包名不符在系统动作前停止，两个陌生品牌及切换 enterprise 版本时连有效载荷都未请求。观察真实 HTTP、私有 dpkg 日志和数据库结果，未执行外来架构程序。重放整套隔离回归 Core 6/6、Desktop deb 27/27。

复核：a2e49a54 把 deb 专用规则接回实际选包入口；独立验收还运行了 Core/HTTP/隔离 dpkg 的外来架构改名升级、错误目标阻止流程，未在宿主安装软件。

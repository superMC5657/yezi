# Issue 10 · 分开比较包版本、展示版本和已部署 Release

Status: ready-for-agent
Blocked by: 03, 07

[S03 · deb 版本、外部盘点与 Orca 身份](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-05**。直接前置为 [03](../../01-deb-install/issues/03-deb-variant.md)、[07](../../02-deb-recovery/issues/07-deb-install-recovery.md)。直接后续为 [11](11-deb-inventory.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

标签 2.0.0 内含 Debian 1.0.0，重复更新后仍提示升级。1.2.3~rc.1-1 被清洗成正式版，日期标签也会丢失信息。

## 生产入口

- `installer/{deb/install.rs:332,engine.rs:894,managed.rs:74}`
- `crates/yezi-{scanner/src/linux.rs:83,model/src/version.rs:26,core/src/services/updates_check.rs:164,db/src/lifecycle.rs}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 保存原始包版本、用户展示版本和已部署的 Release 标识、构建资产及摘要关联。关联仅在安装效果核实后成立，旧记录来源未知时按证据逐步补齐。
2. 包先后顺序由 dpkg 判断。更新检查对已部署的相同 Release 和资产去重。没有实际升级时显示已是当前构建或待确认，禁止从标签伪造版本，修复和主动重装保留独立语义。
3. 事务内清理旧更新判定。流式更新检查、详情缓存及迟到的检查写回要校验安装实例与版本，保留锁定、跳过和隐藏等版本控制规则。

## 实施验收清单

- [ ] 验证 1:1.5.0-2 对 2.0.0 标签、~rc 到正式版、仅 revision 变化、含连字符的日期版本以及同标签不同资产。相同资产不循环，确定更新不丢失。
- [ ] 安装后执行两次真实检查，包括 304、强制重验及重启离线缓存读取。比对两个壳的版本、更新入口和数据库中的 has_update。
- [x] 暂停旧检查，完成两次快速更新后放行，旧事件与旧缓存不得覆盖新一代。未知远端结果不能凭空创建已部署关联。

## 边界与交付

避免为 deb 改写其他平台通用版本比较语义。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

本轮：实际安装 1:1.5.0-2 对标签 2.0.0，在本地 HTTP 端点进行连续 304、两次强制重验及重启离线数据库核对。同名同标签但不同 SHA 的重建发布能再次报更新。网络/离线更新服务基础 4/4，专用 CoreRuntime 回归 1/1。SHA 不可证实时不把文件名当摘要，回退既有版本比较。两壳原生界面、快速连续更新时序仍待复验。

- 独立读取者在 HTTP 首包前被有序暂停；另一 CoreRuntime/SQLite 连接经真实 dpkg 连续升级两代（显示版本始终 1.5.0）。新检查存下 3.0 后才放行 99.0 旧响应。读者未发 UpdateItemFound、未返回旧更新，数据库和新读缓存仍为新一代。

- 严格区分提交到 dpkg 的归档与外部完成：同 NEVRA 的另一份真实重打包替代了半安装包，原任务恢复时未重新运行 dpkg，展示实际版本，但不写原资产名/SHA、不得关联原 Release。真实更新检查仍返回 2.0 并写入更新缓存；历史上没有此标志且 unbound 的条目也不能据此去重。

# Issue 09 · 修复缺依赖、已解包及改名后的应用

Status: ready-for-agent
Blocked by: 07, 08

[S02 · deb 入口、安装记账与失败恢复](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-03**。直接前置为 [07](07-deb-install-recovery.md)、[08](08-deb-launch-entry.md)。直接后续为 [11](../../03-deb-inventory/issues/11-deb-inventory.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

v1 为 real-editor，v2 改为 new-editor 且缺少依赖。dpkg 已解包，重新尝试时旧路径的 -S 查询失败，盘点后记录又消失。

## 生产入口

- `installer/{deb/install.rs:96,engine.rs:329,managed.rs:676,deb/lifecycle_tests.rs:222,platform/linux.rs:410}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在可可靠判断时预检查依赖并展示具体缺项。已有发行包未配置、依赖可由系统解决时，接入宿主可用的依赖处理入口，完成后重新检查。禁止无提示地执行额外包变更。
2. 用 07 的操作意图和精确包身份恢复。识别待配置及部分安装状态，重新读取包文件清单，允许同包显式重新配置或同版本修复，不要求失效入口继续存在。
3. 部分安装期间保留可见记录、原版本与目标版本。两端提供检查和继续修复，成功后确认新入口与版本，再清除待修复状态。

## 实施验收清单

- [x] 构造两个真实合成包，让主包依赖副包。先重现缺依赖和入口改名，再独立补齐依赖，用同一摘要的原始主包或原有待配置状态恢复，不修改 Depends。
- [x] 分别在直接重试、先盘点、先重启和外部已配置完成后恢复，验证不会重复部署、不会误指向同名包。
- [ ] 覆盖新装缺依赖、旧入口保持、维护脚本失败、锁占用、重复修复。修复成功后可启动、查询更新及预览卸载。

## 边界与交付

不执行全系统修复、不静默加入额外删除或降级。已确认依赖满足的正常安装不增加弹窗。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux 隔离根下真实 dpkg 在缺依赖时将主程序从 real-editor 改名为 renamed-editor；旧记录保留。独立 dpkg 安装依赖后，不同摘要修复被拒，同一原归档恢复成功，卸载预览与正式移除完成；桌面 deb 子集 21/21。尚未覆盖各重启时序、维护脚本或图形修复交互。

- 真实 dpkg 解包后在子进程返回处终止，初始 SQLite 为 deb_wait；重开两次只得到 deb_partial，修改过的归档不执行；正常模式实装原包恢复。另例让外部 dpkg --configure 完成，再显式重试不重复部署并只生成 unbound 证据。

- 私有 dpkg 目录用独立进程持有真实 POSIX frontend lock，尝试安装明确报锁忙，不记录成功；含普通 postinst 的配置在无特权临时根真实失败（不改宿主执行策略），dpkg 读回 half-configured，重启保持 deb_partial 且不自动重放。隔离 Core 8/8、Desktop 32/32。原生图形依赖处理与专门的重复修复交互仍不在此项证据内。

# Issue 06 · 统一 deb 入口归属与卸载证据

Status: resolved
Blocked by: 01

[S02 · deb 入口、安装记账与失败恢复](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-02**。直接前置为 [01](../../01-deb-install/issues/01-deb-integration.md)。直接后续为 [08](08-deb-launch-entry.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

入口在 /usr/sbin 时安装成功但预览失败。merged /usr、alternatives、链接、hardlink 和文件模式可让两个阶段给出不同判断。

## 生产入口

- `installer/{deb.rs:214,deb/install.rs:96,deb/policy.rs:80,deb/system.rs:14,deb/transaction.rs:23}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 共享识别包清单逻辑路径、实际入口和可供卸载复验的文件证据。交叉核对 -S、-L、真实包名与架构。仅接受能由本包独立复核的别名关系。
2. 启动与移除证据分别判断。受支持的正常 sbin 和非标准目录可取得同包证据。共享解释器、跨包链接或不可信文件不能据此获得移除权限。
3. 预览、guard 重验和事后检查使用同一逻辑身份。旧凭据失配不回退到无凭据导入路径。明确向两端提供可用操作和具体原因。

## 实施验收清单

- [x] 真实隔离包覆盖 /usr/bin、/usr/sbin、/opt、/bin→/usr/bin、同包链接、alternatives、硬链接和模式 0775，分别断言安装、启动选择和预览结果。
- [x] 正常独占 sbin 包可以预览及移除。共享入口不能移除解释器或其他包。缺 Priority 的正常包可用，Essential、Protected、反向依赖保护仍生效。
- [x] 切换 remove/purge 后旧计划失效。连续更新相同大小且时间相近的状态文件，真实 apt-get -s 使用最新包版本。

## 边界与交付

不以放宽 root 属主、文件类型、依赖或最终包计划校验解决兼容性。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

048 本轮记录：Linux 真实隔离 dpkg 下的二进制位于 /usr/sbin；CoreRuntime 安装、重启、升级、卸载全链 1/1 通过。仅对可信 /bin、/sbin 合并目录放行，叶子文件仍须保留独占证据。尚未逐项验证全部目录、链接和权限矩阵，维持开放。

- 生产与临时根共用相同的属主、父目录、叶子链接和模式检查（生产固定 / 与 uid=0）；八种实际安装包经 CoreRuntime、dpkg、启动和预览。普通 bin、sbin、opt、合并 /usr 父别名、可独立核实的同包链接都能实际启动及移除；alternatives 指向的外部程序未启动/移除；硬链接和 0775 仅能启动，未授权移除。八个隔离 Core 回归全过。

- 真实无 Priority 的 /usr/sbin 包经双阶段确认移除（上面的路径矩阵）；单独真实 Protected、单独 Essential 仅做预览且 dpkg 日志不变。真实反向 Depends 阻止预览。两次真实 dpkg 更新用等长且复原相同 mtime 的私有状态库；真实 apt-get -s 的输出必须精确匹配当代版本。切换 remove→purge 和版本改变分别使旧 token 失效，复取新版本预览成功。隔离 Core 11/11。

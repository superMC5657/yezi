# Issue 01 · 打通隔离 deb 的生产调用链

Status: resolved
Blocked by: none

[S01 · deb 选包、封存与系统授权](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本工单提供可复用的测试入口。没有直接前置。直接后续为 [02](02-deb-no-downgrade.md)、[03](03-deb-variant.md)、[04](04-deb-process.md)、[06](../../02-deb-recovery/issues/06-deb-file-evidence.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

原测试覆盖 InstallEngine，但替代了详情重验、授权进程、文件凭据及部分 APT 查询。建立可复用的最小场景，后续工单逐个增加反例。

## 生产入口

- `crates/yezi-core/src/{lib.rs,installer_e2e_tests.rs,services/facades.rs:326}`
- `installer/{mod.rs:162,deb.rs:204,deb/lifecycle_tests.rs:81,deb/consent.rs:123}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 从临时 CoreRuntime、InstallerFacade 和本地 HTTP 的 Release、ETag、校验清单开始。走真实应用详情解析、选包、下载、封存、部署、SQLite、盘点、卸载和重启，不直接给测试写最终状态。
2. 保留现有快速测试。在最小的操作系统交接处切换到一次性根和非特权进程。隔离根、admindir、日志、APT 状态与缓存必须成套切换。禁止从生产 IPC、环境覆盖或发布配置指定测试根和 runner。
3. 隔离真实文件元数据与 root 信任检查的差异需逐项记录。设置独立 HOME、PATH、XDG 和工作目录，避免把宿主 opencode、/tmp 目录过滤当成安装行为。

## 实施验收清单

- [x] 本地服务记录请求及 304。已知好包在同一临时库经历安装、重启盘点、更新、预览、移除，检查实际 dpkg 状态、文件、凭据和缓存。
- [x] 错误摘要在调用安装进程前停止，篡改封存对象失败。替换源文件不影响已封存对象，runner 退出后描述符释放。
- [x] 专用 Linux 作业缺 dpkg、dpkg-deb、dpkg-query 或 apt-get 必须报告环境不完整。禁止用固定 Remv 行替代真实模拟后记为通过。
- [x] 保留测试替代位置清单，并证明本机包数据库、系统配置和授权代理未被使用。

## 边界与交付

隔离生产入口的正向链及失败保护。高权限、真实属主和跨 UID 访问交给 35。

只交付测试与必要的最小隔离能力，后续修复工单各自提交会在原缺陷下失败的用例。完成后在下方追加证据。

## Comments

- 云端 Debian / 非特权 UID，c7eda060 起：新增 `installer_e2e_tests::isolated_deb_facade`。临时 CoreRuntime/Facade 读取本地 HTTP Release、ETag 和 SHA256SUMS；真实 dpkg 安装、同版重装、重启盘点、更新，再经真实 apt-get -s 预览、隔离 dpkg 移除、SQLite 读回。原 fixture 在缺 APT 时拼 Remv 的分支已删除。真实 APT 暴露 3.0.3 的 RootDir 与空缓存路径冲突，3796ce2b 修复。
- 仅测试 dev feature 提供随机私有包根，替换系统授权进程、dpkg 数据/日志和 APT 配置/缓存位置。子进程用受控 PATH、HOME、XDG 与工作目录；发布 IPC、环境和 TOML 都没有引入选择器。数据库文件、可执行文件的 inode、ctime、链接数及模式取自真实临时文件，无 root UID：归档使用与执行者相同的非特权 UID。无真实安装授权、系统升级、跨 UID 或系统重启。
- 桌面隔离库定向测试 20/20；其中封存后替换源文件、保留 FD 至完成、拒绝覆写并释放 FD 已实跑。验收说明中的「重启」指重建 CoreRuntime。

补充验收（基线 b9a94c01 + 本提交）：运行 bash scripts/test-deb-isolated.sh。真实 CoreRuntime 2/2、桌面 deb 23/23 均通过。整个测试进程、封存 FD 所有者及 dpkg 在同一额外收紧的挂载空间内；宿主目录只读，临时 HOME/XDG/工作区、/etc、/var、/run 独立。测试开始验证系统 dpkg 配置、数据库与系统总线均不可见，真实 APT 模拟仍可移除。逐项缺工具诊断已测。此项不代替 35 的真实桌面授权验收。

# Issue 31 · 支持 macOS 独立命令和普通便携归档的完整生命周期

Status: ready-for-agent
Blocked by: 17, 21

[S08 · macOS 应用包、PKG 与独立程序](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · macOS 便携版。直接前置为 [17](../../05-selection-results/issues/17-asset-compatibility.md)、[21](../../06-linux-formats/issues/21-unix-permissions.md)。直接后续为 [37](../../10-native/issues/37-mac-native.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)。

## 用户目标

独立 Mach-O、Universal 二进制和带相对动态库的 CLI 都能按原布局安装与更新。把识别出的 .app 交回应用包流程。

## 生产入口

- `crates/yezi-desktop/src/installer/{plan,single_file,portable,inplace,terminal}.rs`
- `crates/yezi-desktop/src/installer/{platform/macos,bundle,managed,tools,recovery}.rs`
- `crates/yezi-scanner/src/{macos,executable}.rs`

## 共享核心的实施范围

1. 对无后缀工具、ZIP 和支持的 Tar 归档检查实际 Mach-O 主程序和可执行架构切片。区分 Intel、Apple Silicon 和 Universal。兼容执行能力可验证时允许使用，不能从文件名推断已具备转译环境。
2. 区分可独立运行的程序、需要相对 dylib 或资源的目录、嵌套的 .app 及 PKG。按对应布局完整部署。不要把应用包内部的命令或动态库当成独立应用。
3. 核实执行位、父目录权限、适用的代码签名及系统隔离结果。尊重系统安全提示，不自动移除隔离属性或改签程序。系统阻止首次启动时说明具体状态并允许解决后重试。
4. 保留用户重命名、工作目录、参数及已绑定路径。沿用同卷备份和恢复，终端入口与移除权限分离。自管、外部独立文件与 Homebrew 等外部包管理器分别沿用对应规则。

## 实施验收清单

- [x] 用最小真实 Mach-O 和 Universal 文件分别核实本机切片、缺失本机切片、错误架构和损坏文件。为 37 交付原生和兼容启动样例。
- [x] 裸 CLI、单文件归档、含私有动态库的归档经隔离下载、安装、盘点、启动规划、两次更新和卸载预览。核对私有依赖的相对路径和工作目录，.app 仍走应用包核验。
- [ ] 用系统检查结果样例及临时文件覆盖受系统隔离、签名异常、只读父目录、无执行位和备份后失败，未绕过系统保护，也未以错误更新替换可用旧件。重启核实恢复与实际版本。
- [ ] 改名后的外部程序保持位置和授权范围，用户 PATH 文件及同目录邻居保持不变。两个壳均能显示实际允许的启动、恢复和移除动作。

## 边界与交付

27–30 负责应用包和 PKG。此项只接入对应分流与回归，不重复维护另一套 Bundle 安装器。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- 新增 FAT32/FAT64 入口：按本机 CPU 解析真实切片，复核切片内 Mach-O 架构、类型、入口及依赖；校验摘要仍覆盖整个文件，不抽换切片、不启动或改签。Linux 用 LLVM 19 与 Darwin lld 交叉生成 x86_64 和 arm64 的最小 CLI，再组成 Universal；手动运行 native_and_universal_linker_products_are_inspected_without_launching，验证两个原生切片、拒绝错误架构以及完整文件哈希，1/1。没有在 Linux 执行 Mach-O。
- 在隔离 Mac 执行 `scripts/test-macos-portable-fixture.sh` 可用 Apple clang/lipo 生成同类样本再现这一检查。真实启动、Gatekeeper/签名、转译、跨重启更新仍归 37 原生验收。

- scripts/test-macos-portable-linux-fixture.py 用系统 LLVM 和 Darwin 链接器实际生成 x86_64、arm64 及 FAT 可执行夹具。程序检查本机切片、声明不含本机、薄程序架构错误、截断 FAT 和整个文件摘要。Mac 准备脚本也提供可用主机上的原生/已安装转译运行步骤（Linux 未运行它们）。

- [x] 真实 Darwin 链接器生成两种 CPU 的普通程序及带 @rpath 安装名的 dylib。完整目录的 @executable_path 搜索命中实际同架构文件，独立文件、缺库、同名错误 CPU 的库均拒绝。生产静态检查按每个 Mach-O 自身 LC_RPATH、@loader_path 等读取包内依赖，设有数量/读取上限，只校验本布局，不用系统全局目录猜测、不执行下载物。Linux 执行 python3 scripts/test-macos-portable-linux-fixture.py 通过；原生脚本在 Mac 上才会实际执行此私有库 CLI，未在云端运行。

### 原始验收逐项对照

1. 通过：两种薄程序和真实 Universal 样本均取正确切片；缺片/错架构/损坏拒绝，已备原生脚本。
2. 部分验证：可定位包内私有 dylib，缺失/错架构拒绝，原布局正确通过；静态检查不等于在 Mac 上完成启动、两次更新和卸载预览。
3. 未整体验证：未在 Mac 验证 Gatekeeper、签名、系统隔离及跨重启恢复；不会将 Linux 的 Mach-O 解析记为这些机制已通过。
4. 部分通过：三个真正独立链接、不同摘要的 Mach-O 由本地 Release 进入同一 Core 安装/更新入口；中文改名、两次更新、数据库失败后原样恢复、SQLite 重开行和邻接配置已在 Debian 实测。Linux 实际主机拒绝对该 Mach-O 发放移除授权；不替代 Mac 已绑定外部路径、原生激活、双壳可见动作或 PATH 的复核。

- [实际 Release 双布局用例](../../../../../crates/yezi-core/src/installer_e2e_windows_handoff.rs) 用 Darwin 链接器生成三代真正 Mach-O 及相对 dylib，分别从本地 Release 交付独立命令和含库归档，检查原位路径、实际库/程序字节、同级文件及版本。显式选择来自重新验证后的实际详情，不从过期缓存猜测新资产；固定 b8129699 的双布局及客体 CPU 实测均通过：Mac 的 Intel 兼容只有注入已证操作系统能力才能通过，保留未观察和错误动态库 CPU 的拒绝；真实缺执行位对照拒绝，无虚假登记。未执行 Mach-O，也不模拟已通过 Gatekeeper、代码签名、动态加载、本机 PATH 或双壳原生移除，仍由 37 验收。

### 分项证据与目标机复测（不改变上方原始验收项）

- [x] 裸 CLI 与含私有动态库归档，分别从真实隔离 Release 交付、重开盘点、原位完成两次更新；另外单文件归档经过数据库中断恢复。私有依赖相对路径与真实程序/库字节都核对。
- [ ] 在目标 OS 复核实际工作目录、启动及移除预览，.app 保持原应用包入口。
- [x] 缺可执行权限的包与错误架构的真实私有库拒绝安装；未观察转译时拒绝客体 CPU，保留原文件和登记。
- [ ] 只读父目录及目录备份后写库失败的复验；在 macOS 核验 Gatekeeper、签名、隔离限制和恢复。

- 在固定候选 `fc58c84b` 运行 Core 公开安装/更新入口的 `linked_portable_directories_keep_complete_versions_and_recovery_after_reopen` 成功。Mach-O、按包内相对路径加载的真实链接私有 dylib均使用三个可区分的发行版：逐字节核对整代主程序与库、旧资源退出清单、带空格及中文的原目录、用户自建配置与相邻文件；每次都重新连接 SQLite。只读目标拒绝，写库中断后记录待核实且旧整目录备份完整，不把失败说成成功或自动回滚。这是 Linux 侧对真实文件和数据库的结果，不代表在目标系统成功启动、遇到共享锁、通过签名/隔离策略或批准卸载。

- 第 4 项的壳层补验使用同一公共历史读回夹具 `tests/fixtures/macos_portable_shell_history.json`：改名的托管 CLI 获准恢复，但未获准删除备份；邻接外部 CLI 可见但不显示恢复/删除动作。Tauri 通过生产设置行与确认对话框实际点击，验证只按原托管历史 ID 发预览、确认前零写入、确认仅发送原 token，刷新后撤去已完成恢复入口且仍显示邻接外部记录。React 两个相关文件共 90 项通过。GPUI 的真实离屏设置历史面板用同样记录核对相应按钮是否存在，运行留固定工作区统一验收。此壳层证据不代替目标系统真实启动、PATH、授权或恢复。

**最终隔离验收（第 2 项）。** 从本地 Release 获取三代实际链接的 Mach-O 与相对私有 dylib，在真实临时文件系统和 SQLite 走公开 Core。核对入口及启动规划、工作目录、全部库和资源及公开卸载预览；跨代旧 token 被拒绝，原位外部改名与邻居保留。裸文件、单文件归档、目录布局以及双壳可恢复/外部无移除权由各自入口用例覆盖。未启动 Mach-O 或修改 macOS PATH；签名、Gatekeeper、平台隔离、真实权限与加载仍留 37。

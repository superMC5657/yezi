# Issue 25 · 验证 Windows 便携归档、独立 EXE 与目录升级恢复

Status: ready-for-agent
Blocked by: 17, 24

[S07 · Windows 安装器与便携版](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · Windows 便携版。直接前置为 [17](../../05-selection-results/issues/17-asset-compatibility.md)、[24](24-windows-pe.md)。直接后续为 [36](../../10-native/issues/36-windows-native.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)。

## 用户目标

同一产品分别提供裸 EXE、单文件归档与含私有 DLL 的多文件归档。用户能在原位置启动、升级和恢复，已有配置、相邻程序和外部文件权限保持不变。

## 生产入口

- `crates/yezi-desktop/src/installer/{engine,plan,pe_sniff,single_file,portable,inplace}.rs`
- `crates/yezi-desktop/src/installer/{protected,review,recovery,uninstall,paths}.rs`
- `crates/yezi-core/src/installer_e2e_tests.rs`

## 共享核心的实施范围

1. 贯穿 ZIP、.tar、.tar.gz、.tgz、.tar.xz 和直接发布的 EXE。区分单层文件、单一外层目录、多层目录、多个入口与安装器嵌套。复用 24 的 PE 结论，识别需要同目录 DLL、ConPTY、资源或启动器的程序，按实际布局完整部署。
2. 区分 YeZi 自管目录、已绑定外部单文件和外部独立目录。保留改名后的入口、原路径、应用私有依赖和可核实的自建快捷方式。升级基于旧清单处理过期托管文件，保留用户配置，不能把共享目录升级成可整目录移除的自管对象。
3. 沿用同卷暂存、备份、提交前复验和失败恢复。处理文件占用、只读目录、路径冲突、大小写冲突和重解析点。安装成功后核实入口与依赖，失败可继续用旧版或定位恢复材料。
4. 原位更新与移除授权独立。卸载预览只列经核实的受管内容，确认后检查程序、记录及自建快捷方式的实际结果。保留用户修改的链接和同目录其他文件。

## 实施验收清单

- [x] 由本地 Release 下载可运行的最小 GUI 和 CLI 测试程序，覆盖 x86、x64、ARM64 样本。核对部署后的 DLL、资源、启动目标和工作目录。将可运行程序交给 36 验证实际加载。错误架构和安装器伪装不会被当成普通入口。
- [ ] 自管目录及改名后的外部单文件分别完成首次安装或导入、重启盘点、两次更新及启动。含空格和非 ASCII 的路径保持一致。新旧清单差异、配置和邻居文件逐项核对。
- [ ] 故意占用文件，在移动旧件后、写库前分别注入失败并重启。核实旧程序可用或存在可核对的恢复记录，无虚假新版本和半套 DLL。
- [ ] 自管卸载、恢复与外部无移除权各走实际预览路径。旧授权不得删除新实例，用户文件及修改过的快捷方式不受影响。

## 边界与交付

复用 047 的便携及单文件恢复能力。24 处理安装器与裸程序的重新分类，本项验证真实部署后果。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- Linux 隔离 ZIP 生产入口回归 `strict_portable_pe_requires_a_matching_program_and_allows_a_private_dll`：普通 PE 发行包若漏装其直接导入的私有 DLL，则在发布暂存目录前提示具体库名；含 DLL 的目录完整保留，不能拆成单文件。只读检查导入表与同目录文件，未在 Linux 加载 DLL。
- 此处能证明直接依赖存在，不等于验证每个 DLL 的导出、传递依赖、Windows 原生加载或文件锁；这些仍归 36 的 Windows 矩阵。

### 原始验收逐项对照

1. 部分验证：ZIP/PE 的主程序静态校验与同目录私有 DLL 存在性；未在 Windows 加载 DLL 或完成三个 CPU GUI/CLI 的真实运行，已验证两层实际私有 DLL 的架构、位数、类型和布局，非内建系统 DLL 也必须实际读取并匹配 PE；这不等于核验全部导出。
2. 未整体验证：自管/外部/改名路径的两次更新与重启后的真实 Windows 入口、配置和邻居联合矩阵待 36。
3. 独立文件在 SQLite 写库中断后保持旧版，锁定边界由 Windows 实体运行验证；自管目录的持久恢复另用实际 SQLite，与 OS 共享锁、重解析点分开记录。
4. 未整体验证：同名新实例、快捷方式变更、外部移除权需在原生预览和恢复时对照。

- 回环 Release 的实际 Core 安装进入含空格和中文的改名单文件，三代 PE、二次更新、SQLite 拒写回滚、重开和用户配置保留已在 Debian 实测。公开卸载预览按实际主机再次验 PE，Linux 不能代 Windows 授权，确已验证拒绝且文件不变；Windows 原生占用、快捷方式及移除恢复仍交 36。
- `scripts/test-windows-portable-linker.py` 用 LLVM/LLD 生成 x86/x64/ARM64 GUI、CLI 和两级同目录 DLL；六套头部/依赖/归档发布经生产部署检查，不在 Linux 加载 Windows DLL。

- [隔离 Release 部署用例](../../../../../crates/yezi-core/src/installer_e2e_windows_handoff.rs) 为三 CPU 生成真实裸 CUI 与两级私有 DLL 的目录归档，从环回下载进入原入口，覆盖自动/明确选择、中文和空格改名、相邻文件保持、完整布局和禁止误交接系统安装器，固定 713b38b0 实测通过；同批覆盖三 CPU 各自的自动/手选裸程序与目录归档。Linux 不运行 PE，不把 POSIX 文件锁/重命名等同于 Windows 文件占用、重解析点、快捷方式或真实卸载恢复；原生验收仍留 36。

### 分项证据与目标机复测（不改变上方原始验收项）

- [x] 三 CPU 的真实 GUI/CLI 与两层 DLL 由链接器生成；经环回的真实 CLI 原位安装验证裸程序、资源、目录及错误架构/布局拒绝，交付 36 的程序样例。
- [ ] 在 Windows 测试 GUI/CLI 启动工作目录及真实加载。
- [x] 改名后的独立文件由实际 Release 首次安装，含空格和中文的原路径可经 SQLite 重开及两次更新保留，邻居不变。
- [ ] 完成自管目录的两次升级、整代 DLL/入口、配置和清单验证，再在 Windows 启动两个布局。

- 在固定候选 `fc58c84b` 运行 Core 公开安装/更新入口的 `linked_portable_directories_keep_complete_versions_and_recovery_after_reopen` 成功。Windows GUI/CLI、同目录两级真实链接的 DLL均使用三个可区分的发行版：逐字节核对整代主程序与库、旧资源退出清单、带空格及中文的原目录、用户自建配置与相邻文件；每次都重新连接 SQLite。只读目标拒绝，写库中断后记录待核实且旧整目录备份完整，不把失败说成成功或自动回滚。这是 Linux 侧对真实文件和数据库的结果，不代表在目标系统成功启动、遇到共享锁、通过签名/隔离策略或批准卸载。

**最终隔离验收（第 1 项）。** 真实链接的三种 CPU、GUI 和 CLI，通过公开安装入口取得裸 EXE/含两级 DLL 的包，读取实际字节、入口、工作目录与资源；同一批还核对普通向导不是便携入口。固定候选 `a0eaa765` 在无特权 Linux 跑过 `real_linked_windows_gui_portable_forms_keep_entry_directory_and_uninstall_boundary` 和 `linked_portable_directories_keep_complete_versions_and_recovery_after_reopen`。受管目录连续两次更新，公开预览与新一代绑定，旧 token 失败且文件/数据库不变。跨平台拒绝不能替代实际启动 Windows 程序、共享文件占用、恢复快捷方式与本机授权，故余下整格保持开放。

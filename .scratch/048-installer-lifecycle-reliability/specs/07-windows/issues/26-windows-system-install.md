# Issue 26 · 按 Windows 产品身份和安装范围核对系统安装

Status: ready-for-agent
Blocked by: 16, 17, 24

[S07 · Windows 安装器与便携版](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · Windows 系统安装。直接前置为 [16](../../05-selection-results/issues/16-external-outcome.md)、[17](../../05-selection-results/issues/17-asset-compatibility.md)、[24](24-windows-pe.md)。直接后续为 [36](../../10-native/issues/36-windows-native.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)。

## 用户目标

在相同展示名、不同位数、每用户和全机安装并存时，定位实际被更新的实例。启动安装器、系统部署完成及实际产品可用要分别核实。

## 生产入口

- `crates/yezi-desktop/src/installer/{platform/windows,engine,paths,managed,uninstall}.rs`
- `crates/yezi-scanner/src/{registry,executable,display_icon}.rs`
- `crates/yezi-core/src/{installer_e2e_tests,services/installer_install}.rs`

## 共享核心的实施范围

1. 覆盖 MSI、NSIS、Inno Setup、未知 Setup EXE、MSIX 与 MSIXBundle。核对用户级与系统级记录、32/64 位注册表视图、产品或包身份、版本、入口和范围。支持合法大版本升级改变产品代码的情况，避免只凭展示名选择第一个结果。
2. 复用 16 的结果模型。处理委托子进程、异步写入、系统应用安装器复用进程或没有可等待句柄、需要重启和原安装仍在。按产品证据重新检查，等待期间不能重复启动，未确认变更不报新版成功。
3. 区分 UAC 用户取消、系统拒绝、用户关闭向导、引擎失败和外部变化。按实际安装器解释退出状态，保留 16 的重启处理及 24 的 PE 重分类。
4. 把实际作用域和可验证的官方卸载信息绑定到同一实例。MSIX 采用对应系统包身份，不能降级为同名 Win32 卸载器。用户更换安装范围或系统外部升级后，复核入口、旧凭据和更新缓存。

## 实施验收清单

- [x] 在隔离注册表和包状态样例中构造同名两项及相同产品不同范围，验证用户级、全机版本的安装和更新计划。核实启动目标、实际版本与官方卸载预览只指向本次实例，另一项不变。
- [x] 用受控进程和前后状态快照测试安装器先退出、子进程稍后写入、完全无变化、重启后生效、拒绝和取消。结合实际调用次数、注册表或包部署证据，断言不会重复打开安装向导。
- [x] 核对 x86 兼容模式、x64、ARM64、MSIXBundle 设备选择、无版本资源和入口晚到的样例。真实部署和系统重启交给 36。
- [ ] 通过两壳正常入口和隔离执行器核对安装、启动、再次更新、重启盘点及官方卸载或系统处理结果。卸载未完成时保留记录，旧凭据不能移除另一范围的同名程序。

## 边界与交付

以平台已有官方机制处理安装和卸载，不自行编辑系统注册表来伪造部署结果。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- MSI 使用 Windows 系统目录中的 msiexec；UAC 在启动前返回取消与向导已经执行后返回 1602/1223 分开，后者保持待复核。NSIS/Inno 已知取消也不证明文件已回滚；1641/3010 传递重启状态。Linux 状态映射回归 `windows_exit_after_launch_is_not_a_prelaunch_uac_denial` 1/1，不代替原生注册表、包族、UAC 和 Installer 运行。
- 尚未验收 MSI 大版本产品码变更、完整 MSIX 身份与各注册表作用域；36 应在同名多实例环境复核安装后实际身份，不能凭展示名或进程退出作为证据。
- Windows 修订：同一个已校验下载在 OS 交接前及交接过程中保持路径与字节固定（父目录不能更名、文件不能改写或替换）。仅 CreateProcess 启动前返回 740 才通过系统 runas 请求用户授权，保留应用定义的参数；已返回的向导退出码不会触发第二次启动。当前 NSIS/Inno 保持原有交互式无参数策略。Linux 侧仅运行决策/参数与退出分类回归；Windows 真实授权、撤销和分离子进程待 native。

- 普通用户的 Windows 具备 PackageManager.RequestAddPackageAsync 时，MSIX / AppX 及其 Bundle 使用独立系统部署路径；固定下载和路径，读取微软 Appx 工厂清单，明确包族、发行者、嵌入主包全名和唯一 AUMID，再请求 SmartScreen 与 Windows 用户确认。仅依据本用户 Main 注册、选中的归档成员及实际版本入库。普通 Setup EXE 与包资产不能替换彼此；无能力、已提权、外置成员、多入口或无法核对的资产不走 Win32 安装器。
- 同一事务记录安装代与实际选中成员；启动前重新读取注册、入口及 AUMID，再走 AppListEntry.LaunchAsync。手动版本检查不运行包内 EXE。没有可原子绑定到原批准实例的卸载接口，转 Windows 设置；重新盘点只有本用户对应注册确定不存在才隐藏，不删除包文件。历史无凭据记录不获得启动/移除权。

### 较早候选的原始验收逐项对照（最终结果见文末和上方清单）

1. 未整体验证：跨用户/全机同名安装身份、官方卸载预览不会选错实例，需隔离注册表和真实系统核对。
2. 部分验证：740 是启动前且可请求一次系统授权；区分已启动后 1602/1223、1641/3010 和普通失败，持续持有下载身份。未实测 Windows 的分离子进程、真实 UAC 或重启。
3. 部分通过：官方包 SDK 与 WinRT 当前用户部署、注册、激活适配在 Debian 真正编译至 Windows GNU 目标。回环 Release + 替代包服务 + 真实 SQLite：延迟注册、不同 CPU/发行者/AUMID 拒绝，前两代延迟登记跨重开被核对，第三代当前调用即时成交且安装器不重发。未调用本地错误、明确取消、明确拒绝后，同一包可由用户重新操作；未知结果只复核不重发，授权状态变化不冒充取消；不能将其等同真实 Windows 选择 Bundle 设备或者 SmartScreen。
4. 未整体验证：无法以 Linux 状态夹具替代在两壳走完正常安装/更新/盘点/官方卸载，并确认目标范围。

- MSI 合法大版本可凭系统读到的 UpgradeCode 相关 ProductCode 证明前身，必须同时核对固定下载、原产品和 HKCU/HKLM 注册视图，不按名称合并；缺少可读入口/ARP 路径、程序字节及版本完全无可核对变化时可保守地保持待核实。
- Windows SDK 造样：`scripts/test-windows-portable-linker.py --generate-only <目录>` 生成自有无害测试 EXE/DLL，`scripts/build-windows-app-package-fixtures.ps1` 打包三种 CPU 及 bundle（不签名、不安装）。正例由一次性 Windows 环境使用已受信测试签名，不更改系统信任；用 `scripts/check-windows-package-registration.ps1` 独立比对清单及当前用户注册。

- 系统外升版：当前用户唯一且原产品家族、发布者、AUMID 都相同、版本实际提高，允许盘点为新的系统观察代；清空旧发行资产和 SHA，不授予卸载权。继续升级须由用户在详情重新选包，经官方系统确认。公开共享测试先经两次正常更新记录，再模拟 Windows 外部升到 v2，调用正式盘点、SQLite 重开并断言旧 SHA 已清；自动尝试、显式 MSI/EXE 不交接，显式选 v3 MSIX 异常前后能按新的发行凭据核对登记。替代点仅为 Windows 当前用户包服务；真实 Windows 外部升级、官方应用激活和当前用户独立登记仍由 36 接收。

- 第 4 项的两壳动作边界已有独立覆盖。Tauri `apps/tauri/src/app/hooks/useInstallState.test.tsx` 的 `keeps the targeted Windows instance when the official uninstall is unfinished` 对同名用户级/全机 MSI 条目实际调用安装管理 hook：预览保留原路径，只向该 app ID 提交原 token；系统返回未完成时，两条记录均保留、不发删除回调。GPUI `apps/gpui/src/stores/app_store/install/queue/tests.rs` 的 `unfinished_official_windows_uninstall_keeps_both_scope_rows` 通过生产状态入口核对原路径 + token、拒绝/失败后两范围都保留。共享 Core 另有 `win32_msi_pending_reopens_only_the_original_product_in_its_view` 与真实 PE/MSI 文件回环交接；不把壳侧替代结果当成已调用 Microsoft 系统卸载、启动或完成另一范围的拒绝验证。

**最终隔离验收（第 1、2 项）。** `official_win32_removal_resolves_the_exact_product_and_registry_view` 核对用户、机器 32/64 位视图、同 GUID 用不同字符串表示以及缺官方命令的重复注册；无法指定确切视图的通用 MSI 命令会拒绝。Core 的 `win32_msi_pending_reopens_only_the_original_product_in_its_view` 实际经过本地 Release、受控进程和 SQLite，关闭再打开、延迟登记、未改变、拒绝与系统待重启等均不重复打开向导，邻居不变。另跑 `current_user_appx_release_requires_the_exact_registered_member_across_two_reopens`，确认外部换代后显式请求和已登记成员匹配，不能把错架构、签名或 AUMID 认作成功。模拟系统登记不等于在 Windows 原生执行。双壳卸载未结束的相同界面合同已测试，不能由此宣布全部动作在同一真实 Windows 会话跑通。
- 第 3 项的版本资源边界复验：`python3 scripts/test-windows-setup-lifecycle.py --versionless-recheck` 为既有 `win32_msi_pending_reopens_only_the_original_product_in_its_view` 提供真实链接的无 PE 资源目录的 x64 GUI 文件。下载、固定目标及 SQLite 重开确认走现有路径；仅用隔离登记观察代替原生 Windows。迟到的主程序没有可读产品，或即使代入同身份也依然没有版本时，不会仅凭文件、展示名、内容变化或发布标签写入新版本；同名不同发布者及错误注册范围也不被采信。旧安装实例和移除权限保持，之后只有原范围、已关联产品且真实观察提供相符版本的夹具正例才核对完成；期间不会重下或重启安装器。生产同步确认允许在独立产品/原实例与字节变化均证明时接收无数值版本的已有安装，但保留旧显示版本；跨重启的待复核使用更严格的版本检查。真实 Windows 注册及资源查询仍归 36。

**最终隔离验收（原第 3 项）。** 候选 `31c1b120` 的 `scripts/test-windows-setup-lifecycle.py --versionless-recheck` 样例通过真实链接器产生 PE32+ GUI 文件，资源目录 RVA 与长度均为零。独立测试的原始产品还未出现、相同 ProductCode 仍在另一注册表范围、错版本和目标范围的延迟写入，分别在重开 SQLite 后复核；只有匹配者更新，未发第二次安装。与当前用户 AppX 的实际成员/两次重开对照，两项通过。三架构 PE 与可证实的来宾架构另走对应真实文件路径。本机未执行 PE、调用 WinRT、弹出 UAC 或重启 Windows；完整双壳官方动作链和 36 仍开放。

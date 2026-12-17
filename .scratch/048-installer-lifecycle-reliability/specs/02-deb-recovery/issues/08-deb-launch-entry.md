# Issue 08 · 从多桌面入口选择正确主程序并保留必要参数

Status: resolved
Blocked by: 06

[S02 · deb 入口、安装记账与失败恢复](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-01**。直接前置为 [06](06-deb-file-evidence.md)。直接后续为 [09](09-deb-repair.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

Editor 指向 real-editor，Preferences 指向 abc-tool。两个入口同分时字典序选了 abc-tool。

## 生产入口

- `installer/{deb/install.rs:171,managed.rs:877}`
- `crates/yezi-scanner/src/{linux.rs,executable.rs:684}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 扫描器解析 Desktop Entry 的 Name、Exec、TryExec、隐藏标记与合法字段码。安装引擎综合已核实的旧入口、多端应用标识符、应用名、包内主程序与桌面项。
2. 使用经过校验的程序和参数数组，区分 GUI、CLI、辅助程序及必要的 env 包装。不可把原始 Exec 拼入 shell，也不由共享宿主推导卸载权。
3. 保留唯一 CLI 的直接启动。多个确实等价的入口才要求一次选择，记住该安装实例的选择，入口消失后重新核对。

## 实施验收清单

- [x] 给 Editor 增加名称更靠前的 Preferences，重排 -L 输出后仍选 real-editor。覆盖不同仓库名、显示名、包名和实际可执行文件名。
- [x] 在隔离根启动无副作用的参数记录工具，验证关键 argv、空格和字段码。证明没有运行辅助工具或外部同名程序。
- [x] 首次安装、再次更新、重启及入口失效的行为一致。只有一个无 desktop 的 CLI 仍可用，歧义时返回已安装但入口待核对的结果。

## 边界与交付

不以直接执行真实第三方程序作为自动测试。安装后无法定位的持久化恢复由 07 承接。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

实测：两个真实 desktop、名称排序更早的 Preferences、名字不同的项目/显示名/程序以及升级后入口改名；用户态参数见证器实收 --mode、单个带空格参数、显示名，未运行 Preferences。22 项 deb 后端测试通过。尚未做双壳选择保存和所有 CLI/失效组合。

- 单一无桌面项 CLI 通过真实安装并启动；双 CLI 候选歧义时真实 dpkg 已配置，管理层保留“程序入口待核对”及历史，重启不凭空认领或启动。开发回归通过；显式选择并记住同一安装实例仍未实现，保持开放。

- 存在桌面项但 Exec 不能安全解释时，不回退裸启动；用依赖未知 env 变量且带关键命令行参数的无害包验证，重启仍为待定位。

双壳接线：沿用“从本机导入”现有来源选择，显示已核实的实际程序绝对路径。同一 Debian 包的歧义候选必须在原下拉中明确选择，默认勾选/全选不能替用户决定；仅将当前 `app_id`、所选 `install_path` 与 `package_name` 交现有导入 RPC，前端不提交 Debian 卸载命令。Tauri 的实际弹窗选择、未选/全选保护与异构 IPC 用例共 20/20，tsc 通过。GPUI `app_import_requires_explicit_deb_source_and_binds_only_the_selected_program` 等待集成执行；Core 扫描供给与绑定真实生命周期由独立阶段记录，未代替原生屏幕实测。
- 后续补齐共享显式选择：原扫描入口返回经 dpkg 与 Exec 核验的多个候选（Medium、实际程序路径与 package:arch），沿原导入提交选择。选择绑定当前安装实例，只授予启动，不凭同版本认领原 SHA、Release 或移除权。重新启动后同一路径仍生效；该路径失效不自动换成另一个，原扫描入口可再次选择。两条不同参数指令共用同一路径时，现有路径控件无法表达，保留待核对。
- 生产 ScannerFacade → 私有 SQLite/真实 dpkg：双 CLI、错包名/错路径拒绝、显式选择第二个、重启只启动第二个、未提升权限、原入口消失后再选第一个。子进程原子提交见证文件；整套 7+30 例连续三轮无错，另对「扫描→读取两候选→导入→启动」完整路径单独复跑。这里只涵盖 Linux 共享服务，原生 UI 与同路径不同 argv 选择未宣称完成。


- 同绝对路径的两条真实 Desktop Entry 现在有独立可选标签；两壳提交的是不含参数的选择键，Core 从本机重新核实程序和参数。固定集成 e0fb3eae 实测 Tauri 原弹窗、GPUI 实际选择回调及真实私有 dpkg/SQLite：先拒绝只给路径和错误键，再启动显式选中的 argv；重启、升级仍保留选择，删除该 Desktop Entry 后不能偷偷换成同程序的另一组参数，可在原导入入口重新选择。选择本身不授予卸载权。未当成发行版原生发布验收。

独立验收：真实私有 dpkg 安装、升级与 SQLite 重开后，实测再次选择同一路径的不同 Desktop Entry 和 argv；只有明确验证的候选恢复启动，失效不重绑。双壳原选择回调只传选择键，Core 持锁重新核对；不提升卸载权。见 scanner_selects_same_executable_with_distinct_desktop_argv_across_upgrade_and_restart。

- 实际固定集成 873727c6：已选入口在单包 -L 或 -S 暂时失效时保持原可见记录，失败不能替换/启动；真实私有 dpkg 外部升级同包改 argv 后，原扫描给当前版本的新选择，旧键拒绝。重开 SQLite 后只运行新明确选择的参数，未继承旧 Release、摘要或卸载凭据。

# Issue 11 · Ubuntu deb 归属、授权后复验和跨发行版分流

Status: claimed
Blocked by: 03

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

本工单负责 P1-09、P1-10、P1-11、P1-12、P2-02、P2-11、P3-07。

## 目标

让受支持的 Ubuntu 用户安全地选择普通卸载或清除软件包配置。保证预览、授权和实际执行针对相同安装实例、软件包、架构与系统根，避免其他 Linux 应用误入 deb 流程。

## 入口与实施

- 读 `crates/yezi-desktop/src/installer/{deb,engine,managed,paths,uninstall,platform/linux}.rs`、`crates/yezi-scanner/src/{linux,executable}.rs`、`crates/yezi-core/src/services/scanner.rs` 和 [ADR-0033](../../../docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md)。追踪安装归档取证、纳管、盘点修复、卸载入口、用户确认及后验。
- 先保留已验证的便携、Node 及外部包管理器布局，再对可能属于系统包的条目进行可信只读归属探测。导入记录附带的命令没有执行授权。无 dpkg、RPM、AppImage、Snap、Flatpak、自有单文件和未知来源保持各自语义，未知时可提示系统工具与「取消纳管」。
- 读取归档 Package、Architecture、Version，与安装后系统包及实际程序路径归属交叉检查。确认前再验。明确区分从未有凭据、已失配及查询失败。精确匹配唯一 dpkg owner 和具体安装包，处理原路径与解析路径、转移记录、多架构、虚拟包和 alternatives。未知或歧义时拒绝，不能靠同名文件自愈接管另一包。
- 对导入和无凭据旧记录，核实包文件清单内的桌面入口、入口自身归属、Name、Exec、TryExec、真实运行目标和参数。共享解释器、版本化别名、Wine、Java、Python、Electron、env 包装和链接不能凭启动器身份删除宿主包。多入口同包应在确认中显示影响。
- 固定可信系统工具路径、参数数组、受控环境和语言，处理 APT_CONFIG、DPKG_ROOT、DPKG_ADMINDIR 及会影响工具或查询目标的配置。查询、模拟、授权和事后验证指向同一系统数据库。限制等待和输出，异常不可当作目标缺失。
- 精确检查安装状态、Essential、Protected、Priority、反向依赖。对最终选择的 remove/purge 分别模拟。解析已知可忽略行与动作行，核实只有一个匹配包和正确操作，拒绝其他安装、配置、升级、删除及不明确架构。未知动作和无法可靠解释的计划均停止。仅执行批准的单包操作，不能追加自动清理或强制参数。
- 授权请求由受控执行入口处理，接口限定动作和可验证身份，拒绝调用方自选工具、脚本、环境、根目录和额外参数。授权成功后在能与包管理器协调的变更边界重验版本、架构、文件身份、保护与依赖。不能只在弹出授权框前检查，也不能靠应用级锁代替系统协调。若当前平台无法提供相应保证，拒绝变更并记录能力缺口。实现需证明正常授权路径可用。
- 区分 pkexec 取消、拒绝、工具缺失、dpkg 失败及目标已变化。操作后按精确包和架构核对状态，普通卸载可保留配置，purge 不能残留对应 config-files。查询异常、部分执行或状态未明保留可核对记录，禁止根据退出码单独宣告成功。

## 验收

- [ ] 使用可暂停的模拟工具链贯穿 `InstallerFacade` 到最终 DB。检查带命令的导入 deb、无命令的非 deb、同名异包路径修复、新装、旧记录和多入口应用。拒绝时授权执行次数为零。
- [ ] 用至少两种受支持 Ubuntu 版本的真实脱敏模拟输出作夹具，覆盖本机包、foreign arch、all、虚拟包、替代关系、受保护包、异常状态、未知操作、额外变更和混合语言。
- [ ] 注入目标环境覆盖，在确认、模式切换与授权等待时替换包、同版本重装、变化依赖或超时。过期授权不执行。取消后管理记录与历史正确。
- [ ] 只在隔离镜像中用可丢弃合成包验证 remove、purge、授权取消和无反向依赖破坏。非 deb 环境保留正确人工指引。测试说明明确维护脚本仍由 dpkg 执行。

## Comments

- P1-09、P1-10、P1-11、P1-12、P2-02、P2-11、P3-07：新装交叉核对归档、落盘包和程序身份仅模拟验证；自动安装和更新已停用，请选择「仅下载」后由系统包管理器安装。现有提权边界无法证明授权后重新打开的 deb 仍是原先核验的内容，此项未完成。受管实例凭据失配不走导入路径。历史命令不是卸载授权。只接受唯一归属、可信普通文件和单包单动作计划，导入另查包内桌面项。链接、可疑宿主、冲突参数、其他包管理器或未知配置转人工。查询工具用固定路径、系统根、受限环境和输出；每次查询最长 20 秒。
- 稳定版和预览版 deb 分别附带非 setuid 的受控助手。授权后持 dpkg frontend 排他锁，按包清单找回程序并重算身份、保护、反向依赖、配置及本次模式模拟。仅执行对应的单包 dpkg remove/purge，维护脚本仍由 dpkg 执行。授权后超期拒绝开始变更；已运行的 dpkg 不会被强杀。助手与调用端均检查卸载后状态。未安装可信助手、授权拒绝、取消或后验不明时保留管理记录。
- 红灯：旧计划解析器接受了附带 Upgrade 的交易（5 过 1 失败）。模拟执行路径初始不支持正常删除；多文件参数、nodejs 共享宿主、同名桌面项、配置覆盖在补保护前也分别触发失败。打包测试先复现预览通道缺失助手。
- Dot Linux，临时 SQLite、合成系统输出与可暂停授权器。执行 `cargo test --locked -p yezi-desktop -- installer::deb test_unix_real_impl_argv_locked rpm_uses_upgrade_flag_and_query_argvs_match`，13/13 通过。含 `imported_command_cannot_override_the_package_or_reuse_a_confirmation`、`failed_repreview_makes_old_consent_unusable`、`uncertain_owner_entry_state_or_plan_never_reaches_authorization`、`paused_authorization_rechecks_identity_protection_dependencies_and_request`、`remove_and_purge_complete_only_after_authorized_revalidation_and_postcheck` 和 `cancellation_and_uncertain_results_retain_the_record_and_write_history`。覆盖 InstallEngine 到数据库；无系统授权、真实软件包或配置写入。
- `cargo test --locked -p xtask macos_and_linux_bundle_assembly_preserves_identity_and_channel_deeplink_isolation` 1/1：仅合成字节组装 tar/ar，验证助手路径不冲突、属主和 0755 模式，不安装或执行。单独编译检查与模拟通过不等同于原生验收。
- 待验收：InstallerFacade 到双壳的真实路径、Tauri deb 实际打包、至少两个受支持 Ubuntu 镜像的真实脱敏 APT 输出及合成包安装/卸载、dpkg 竞争锁和交互授权、无显示环境及非 deb 发行版。本轮未使用真实工具链执行软件包变更，工单未关闭。

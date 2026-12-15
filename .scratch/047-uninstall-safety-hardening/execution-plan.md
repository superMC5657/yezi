# 047 · 执行计划与追踪表

[返回规格](spec.md) · [本地工单约定](../../docs/agents/issue-tracker.md) · [仓库规则](../../AGENTS.md)

## 1. 新会话如何开始

在同一工作区读取 `.scratch/047-uninstall-safety-hardening/spec.md` 和本计划。可在支持该命令的新会话中使用以下入口。

```text
/implement-spec .scratch/047-uninstall-safety-hardening/spec.md
```

若当前客户端没有该命令，直接按规格和本计划实施即可。原审查覆盖 `a9c84b90..5d1ab8eb`。核对 HEAD、分支、已有修改及未跟踪文件，读取 [CONTRIBUTING.md](../../CONTRIBUTING.md)、[领域约定](../../CONTEXT.md)、[ADR-0035](../../docs/adr/0035-unified-installer-and-inplace-update-engine.md)、[ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md) 和[现行卸载指南](../../docs/guides/uninstall.md)。基线行号供定位，代码变化后以函数与实际调用链为准。勿重置已完成的工单或用户修改。

1. 先做 01 的测试设施与复现。每项修复前先运行相关反例，记录实际失败，再按工单改到通过。后续工单可与对应回归测试一起提交，避免长期保留失败、忽略或反向断言的测试。
2. 顺序建议为 **01 → 02 → 03 → 04 → 05 → 09 → 06 → 07 → 08 → 10 → 11 → 12**。09 提供 06、08 和 10 共用的文件安全能力。11 在 03 后可独立推进。依赖仅表示所需的能力，不要求按编号逐一等待。
3. 每个工单完成时核对验收清单，在 `## Comments` 追加测试名称、命令与结果、涉及的审查 ID、行为证据及未验证范围。用 `Status: resolved` 表示验收完成。实现交接以工单记录和实际代码为准。受阻时明确还差哪项验证，继续不依赖该项的工作。
4. 先实现共享层，新增用户可见能力要接通两个壳。工单 12负责全链路验收。接口切换时保证工作区能构建，不留可绕过确认的旧入口。按仓库工作流完成测试及提交后停止，独立代码审查由用户另开会话发起。不自动合并、推送或发布。

## 2. 工单索引

| 工单 | 前置 | 审查主责数量或新增范围 |
|---|---|---|
| [01 · 固定审查复现样例和隔离测试边界](issues/01-regression-tests.md) | none | 测试基线 |
| [02 · 安装实例、证据、历史持久化与 Schema 迁移](issues/02-installation-identity-and-schema.md) | 01 | 2 |
| [03 · 统一预览、确认、撤销、并发与中断恢复](issues/03-operation-lifecycle-and-locks.md) | 02 | 8 |
| [04 · 识别裸二进制与压缩包，支持安全的单文件安装](issues/04-single-binary-install.md) | 03 | 单文件安装 |
| [05 · 原位升级单文件，保留命令名并在失败时回滚](issues/05-single-binary-upgrade.md) | 04 | 原位升级 |
| [06 · 自管及显式授权的外部单文件卸载](issues/06-single-binary-uninstall.md) | 05, 09 | 精确卸载 |
| [07 · 终端启动、工作目录与用户级 PATH 管理](issues/07-terminal-and-path.md) | 04, 06 | 终端与 PATH |
| [08 · 便携目录独占、快捷方式和官方卸载器身份](issues/08-portable-and-uninstaller.md) | 03, 09 | 5 |
| [09 · Windows 残留分级、文件身份及可恢复清理](issues/09-windows-files-and-recycle.md) | 03 | 5 |
| [10 · 注册表归属、事务、备份与恢复一致性](issues/10-registry-backup-and-restore.md) | 03, 09 | 8 |
| [11 · Ubuntu deb 归属、授权后复验和跨发行版分流](issues/11-deb-uninstall.md) | 03 | 7 |
| [12 · 双端交互、文档与跨平台验收](issues/12-dual-shell-and-verification.md) | 06, 07, 08, 10, 11 | 6 |

### 单文件需求的交付路径

| 用户操作 | 主责 | 验收时必须保留 |
|---|---|---|
| 初装与重新发现 | 04 | 裸文件、含文档的压缩包、依赖目录三种形态正确。安装后盘点和「我的应用」一致。 |
| 升级 | 05 | 同一目录、改名后的命令、相邻工具、用户数据和未校验资产确认。 |
| 卸载或取消纳管 | 06 | 只有明确授权的同一文件可移除。未授权的拒绝路径有独立回归测试。 |
| 启动与 PATH | 07 | 用户指定工作目录，命令冲突可见，系统 PATH 和用户既有条目保持不变。 |
| 完整工具生命周期 | 12 | 两端走 Core 实测初装 → 重启盘点 → 升级 → 启动 → 卸载 → 重装。 |

## 3. 原审查逐项追踪

**P0 0 项，P1 15 项，P2 19 项，P3 7 项，共 41 项。** 每项只分配一个主责工单。实测表示原审查曾用隔离夹具观察到相应行为，不代表全部后果已发生或本轮已修复。静态表示调用链可判定。条件表示需要指定环境或时序再验证。夹具只描述可人工重建的输入，未假定上次会话的临时文件仍在。

原审查的 Standards S1–S9 依次对应 P1-03、P2-01、P2-02、P2-03、P2-04、P3-01、P3-02、P3-03、P3-04。Spec F1–F5 依次对应 P1-09、P1-04、P2-01、P1-10 与 P2-02、P2-05。

路径简写相对 `crates/yezi-desktop/src/installer/`，其中 `windows.rs`、`registry.rs` 属于 `leftovers/`。`DB/`、`S/`、`scanner/` 分别指 `crates/yezi-db/src/`、`crates/yezi-core/src/services/`、`crates/yezi-scanner/src/`。`path_utils.rs` 位于 `crates/yezi-model/src/`。`T/` 和 `G/` 分别指 `apps/tauri/src/` 与 `apps/gpui/src/`。

| ID | 主责 | 证据与来源 | 5d1ab8eb 位置 | 复现输入与预期 |
|---|---|---|---|---|
| P1-01 | [09](issues/09-windows-files-and-recycle.md) | 实测·新增 | `windows.rs:185–235,373–415` | 持有属性句柄仍可改名。插入祖先和目标替换，确认不操作替代物。 |
| P1-02 | [09](issues/09-windows-files-and-recycle.md) | 条件·新增 | `windows.rs:389–428` | 回收降级、无可核实去向时原物保留或可恢复，全程无永久删除。 |
| P1-03 | [09](issues/09-windows-files-and-recycle.md) | 实测·新增 | `windows.rs:136–182,336–355` | 有效目录凭据中混入 other.cmd 或其他程序，不能整树清理。 |
| P1-04 | [10](issues/10-registry-backup-and-restore.md) | 实测·新增 | `windows.rs:357–368,449–473` | 一个路径匹配、另一个指向在用程序或其他产品子键时拒绝整键删除。 |
| P1-05 | [10](issues/10-registry-backup-and-restore.md) | 实测·新增 | `windows.rs:623–657` | 恢复后扫描登记写失败，旧凭据和再次重扫均不可删除已恢复键。 |
| P1-06 | [03](issues/03-operation-lifecycle-and-locks.md) | 实测·新增 | `windows.rs:573–598,608–620,680–688` | 两个 Runtime 共用库，B 重扫后 A 旧凭据必拒，另测两个进程。 |
| P1-07 | [10](issues/10-registry-backup-and-restore.md) | 条件·新增 | `registry.rs:160–180，DB/lib.rs:243–249` | 内存库、断电持久性不足或可信记录不可用时不删原键。 |
| P1-08 | [03](issues/03-operation-lifecycle-and-locks.md) | 实测·既有 | `uninstall.rs:550–588，T/views/InstalledView.tsx:391–406` | 确认 v1 期间同 ID 重装 v2，旧操作不得命中新实例。 |
| P1-09 | [11](issues/11-deb-uninstall.md) | 静态·新增 | `managed.rs:572–595,953–957，deb.rs:152–175` | 原 deb 路径自愈到同名异包，凭据失配不能走旧记录分支。 |
| P1-10 | [11](issues/11-deb-uninstall.md) | 条件·既有路径 | `uninstall.rs:574–586,627–635，S/scanner.rs:226–232` | 导入 deb 带非空历史命令，仍执行包归属与保护核验，旧命令不运行。 |
| P1-11 | [11](issues/11-deb-uninstall.md) | 静态·新增 | `deb.rs:7–19,212–259` | 变更查询环境变量时，预览、授权和后验只使用同一个可信系统根。 |
| P1-12 | [11](issues/11-deb-uninstall.md) | 条件·新增 | `deb.rs:159–202,238–270` | 授权等待中升级、重装或依赖变化，拒绝过期计划。 |
| P1-13 | [08](issues/08-portable-and-uninstaller.md) | 实测·既有 | `path_utils.rs:5–17，uninstall.rs:371–401` | foo/bar-baz 与 foo-bar/baz 碰撞时两者文件均保留。 |
| P1-14 | [08](issues/08-portable-and-uninstaller.md) | 实测·既有 | `paths.rs:556–597,705–770` | 同名、不同安装位置的卸载命令不被选中。原实验只解析未启动。 |
| P1-15 | [10](issues/10-registry-backup-and-restore.md) | 条件·新增 | `registry.rs:117–124,146–173,233–250` | 宽 ACL、替换或不可信备份文件不获删除许可，不外泄备份。 |
| P2-01 | [08](issues/08-portable-and-uninstaller.md) | 实测·回归 | `uninstall.rs:456–461,599–606,643–649` | 自建 .lnk 的目标消失后可清理，改指向、同名用户链接保留。 |
| P2-02 | [11](issues/11-deb-uninstall.md) | 静态·回归 | `uninstall.rs:574–586，deb.rs:156–166` | 无命令 AppImage、RPM、无 dpkg 环境给正确人工处理指引。 |
| P2-03 | [12](issues/12-dual-shell-and-verification.md) | 静态·新增 | `G/shell/uninstall_review.rs:21–28，T/app/UninstallReviewDialog.tsx:48–67` | 无关状态更新不清除错误，部分成功和失败使用相应语义。 |
| P2-04 | [12](issues/12-dual-shell-and-verification.md) | 静态·新增 | `G/views/settings/uninstall_history.rs:26–61` | 重扫成功、刷新失败仍展示对应预览及独立刷新错误。 |
| P2-05 | [10](issues/10-registry-backup-and-restore.md) | 实测·新增 | `registry.rs:43–80` | 值名与数据已满预算，再加一个子键名即停止，导出也受限。 |
| P2-06 | [10](issues/10-registry-backup-and-restore.md) | 实测·新增 | `registry.rs:173–180，windows.rs:712–738` | 删除提交后记账失败，明确已删、备份可用和待核对状态。 |
| P2-07 | [03](issues/03-operation-lifecycle-and-locks.md) | 实测·新增 | `uninstall.rs:651–657，windows.rs:547–587` | 卸载完成后扫描写失败，仍有持久恢复或重扫入口。 |
| P2-08 | [03](issues/03-operation-lifecycle-and-locks.md) | 条件·放大 | `mod.rs:133–142，G/app_runtime.rs:114–166` | 中断等待中的 Future，实际工作结束前不能释放操作权。 |
| P2-09 | [03](issues/03-operation-lifecycle-and-locks.md) | 静态·既有 | `managed.rs:185–250,572–595` | 盘点、启动路径回填与卸载竞争时不串装、不覆盖新记录。 |
| P2-10 | [03](issues/03-operation-lifecycle-and-locks.md) | 静态·新增 | `S/scanner.rs:291–324` | 准备导入期间卸载或重装，陈旧导入不能复活记录或删除凭据。 |
| P2-11 | [11](issues/11-deb-uninstall.md) | 条件·新增 | `deb.rs:104–140，scanner/linux.rs:57–60,190–200` | 共享启动器、链接、Exec/TryExec 歧义不能误认包。 |
| P2-12 | [12](issues/12-dual-shell-and-verification.md) | 静态·新增 | `G/shell/uninstall_review.rs:191–213` | 确认层拦截底层快捷键、管理焦点和 Esc，忙碌时避免误关。 |
| P2-13 | [02](issues/02-installation-identity-and-schema.md) | 实测·新增 | `leftovers.rs:76–89` | 坏 JSON 与有效备份共存时，有效记录仍可访问。 |
| P2-14 | [09](issues/09-windows-files-and-recycle.md) | 静态·新增 | `windows.rs:466–476,577–585,617–620` | 区分暂时占用与真实内容变化。只有重新核实且有基线的项可重试。 |
| P2-15 | [02](issues/02-installation-identity-and-schema.md) | 实测·新增 | `DB/apps.rs:152–170，managed.rs:61–81,941–957` | 卸载后清理活动凭据，历史可分页、备份有容量和保留管理。 |
| P2-16 | [08](issues/08-portable-and-uninstaller.md) | 静态·回归 | `platform/windows.rs:71–78，uninstall.rs:235–246,282–284` | 创建进程前的系统取消与退出码取消都显示已取消并保留记录。 |
| P2-17 | [08](issues/08-portable-and-uninstaller.md) | 条件·放大 | `uninstall.rs:149–185,252–318` | 两个 NSIS 及提前退出时，不误等待其他进程、不提前清理。 |
| P2-18 | [03](issues/03-operation-lifecycle-and-locks.md) | 静态·新增 | `deb.rs:63–88，G/stores/app_store/install.rs:274–295` | 关闭确认后原票拒绝，重开不继承上次勾选。 |
| P2-19 | [10](issues/10-registry-backup-and-restore.md) | 静态·新增 | `windows.rs:493–503,623–641,707–709` | 不同生命周期的备份按各自原始身份恢复，缺失绑定不借用最新扫描。 |
| P3-01 | [03](issues/03-operation-lifecycle-and-locks.md) | 静态·新增 | `engine.rs:163–182` | 预览、取消、失败和成功有可关联的脱敏终态。 |
| P3-02 | [12](issues/12-dual-shell-and-verification.md) | 静态·新增 | `G/shell/uninstall_review.rs:123–138` | 改用统一复选框或图标，具备键盘焦点和选中语义。 |
| P3-03 | [12](issues/12-dual-shell-and-verification.md) | 静态·新增 | `docs/guides/uninstall.md:11,16,25` | 公开行为与核心限制一致，避免多处维护硬编码阈值。 |
| P3-04 | [09](issues/09-windows-files-and-recycle.md) | 静态·新增 | `leftovers.rs:16–20，T/app/UninstallReviewDialog.tsx:63–65` | 核心返回强类型候选和允许动作，双端不猜测目标类型。 |
| P3-05 | [12](issues/12-dual-shell-and-verification.md) | 实测·新增 | `G/views/settings/storage.rs:49–52` | 新增行符合 rustfmt，单列基线中既有格式问题。 |
| P3-06 | [10](issues/10-registry-backup-and-restore.md) | 条件·新增 | `windows.rs:117–124,260–262,325–330` | 区分原生、重定向及共享视图，去重且不越界。 |
| P3-07 | [11](issues/11-deb-uninstall.md) | 静态·新增 | `deb.rs:39–55,221–235` | 模拟输出未知、架构歧义或额外动作时不执行。 |

## 4. 验证与交付

### 安全范围

常规测试只用临时文件、临时数据库、离线构建资产、本地模拟服务、模拟授权器和测试进程。Windows 真实注册表测试限定随机且确认新建的 HKCU 测试键，备份路径限定在临时根。所有目录和注册表清理须断言本次测试所有权。CI 和日常测试不得发现或运行宿主真实卸载器、修改用户 PATH、系统配置、真实回收站策略或真实包数据库。故障、断电、交互授权、全局环境变更使用可丢弃的虚拟机或受控模拟。宿主下无法执行的集成场景记录为待验证。

### 命令与证据

先按工单运行相关的最小测试集，检查实际选中的测试数量。全量前先确认 01 已隔离原来可能枚举宿主卸载器的测试。在仓库根按照 [CI 检查脚本](../../.github/scripts/check-rust.sh) 与贡献指南完成以下检查。

```text
git diff --check
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked -p yezi-core --test tauri_upgrade_bridge
cargo test --locked -p yezi-core --test architecture_guards
cargo test --locked --workspace
pnpm check
pnpm build
pnpm build:demo
```

Demo 构建前将 `DEMO_OUT_DIR` 指向本次新建的独立临时绝对目录，避免清空网站目录。记录宿主、工具链、命令、断言与退出结果。基线曾有 GPUI 全局格式差异，分别报告现有问题与本次差异，避免无关批量格式化。交叉编译只验证构建。未跑的目标、被过滤的用例和失败的门禁单列。

| 环境 | 必测路径 |
|---|---|
| Windows 隔离环境 | 文件替换与拒删、可恢复移动、回收不可用、取消、快捷方式、卸载器延迟、视图与注册表事务、两个进程竞争 |
| Ubuntu 至少两个受支持版本 | 合成 deb 的 remove 与 purge、取消、包保护、反向依赖、multiarch、授权中状态变化、无显示环境 |
| 非 deb Linux | 外部单文件、AppImage、无 dpkg、RPM 等安全回退，终端与 PATH 不污染宿主 |
| macOS | 裸二进制、归档权限、原位升级、终端启动、应用束及外部包管理器保护 |
| 两个壳及 Demo | 凭据、乱序、部分成功、历史重扫、恢复、焦点、语言、IPC、取消管理和陈旧 UI 不覆盖新结果 |

**合并前**，所有 P1、P2-01、P2-06、P2-07、P3-05 及其相依保护均需通过，任何实际误删路径均阻断。

**正式发布前**，核对全部 41 项、单文件需求与平台矩阵，无未解决的数据安全问题，未完成的系统验证不得计作通过。可延期的低风险项逐项说明影响与处置，不从追踪表删除。发布结论留给独立审查。

# Issue 23 · 补齐 RPM 安装、盘点、授权卸载与失败恢复

Status: ready-for-agent
Blocked by: 11, 16, 17

[S06 · Linux AppImage、便携版与 RPM](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · Linux RPM。直接前置为 [11](../../03-deb-inventory/issues/11-deb-inventory.md)、[16](../../05-selection-results/issues/16-external-outcome.md)、[17](../../05-selection-results/issues/17-asset-compatibility.md)。直接后续为 [38](../../10-native/issues/38-linux-formats.md)。原生验证见 [38](../../10-native/issues/38-linux-formats.md)。

## 用户目标

把 RPM 从现有安装及升级路径延伸到可核实的完整生命周期。支持的 RPM 环境必须有正常授权卸载的成功案例。系统包管理器不具备所需能力时仍保留适用的下载、安装、检查和取消纳管操作。

## 生产入口

- `crates/yezi-desktop/src/installer/{platform/linux,deb,engine,plan,managed,uninstall}.rs`
- `crates/yezi-desktop/src/installer/{coordination,review,recovery,startup}.rs`
- `crates/yezi-db/src/lifecycle.rs`
- `crates/yezi-core/src/services/{scanner,installer_uninstall,updates_check,facades}.rs`

## 共享核心的实施范围

1. 先核对当前 rpm -U、按文件查归属、系统导入和卸载分流。共享安装实例、操作意图、确认和恢复规则。将 RPM 元数据、事务与系统状态读取留在 RPM 平台实现，不复用 dpkg/APT 的包名、状态或删除动作。
2. 核对实际归档及本机包的名称、Epoch、Version、Release、Architecture 与文件归属，按 RPM 原生规则比较版本。处理 noarch、多架构共存、同版重装、发行变体和外部更高版本。授权后安装的输入必须与已校验的资产一致。
3. 用系统原生机制检查事务、缺依赖和锁冲突。由宿主提供认证界面。首次安装、原位更新、修复和取消分别读回真实结果，区分无变化、已生效未记账和待修复，不进行无关系统升级或强制忽略依赖。
4. 在盘点、启动和再次更新时按精确身份重验，检测外部升级、移除、路径变化与同路径复用。包版本与 Release 关联、预览失效及中断恢复沿用 07、10、11、16 的共同语义。保留用户数据和真实受管状态。
5. 接入已有预览、确认和撤销流程。用受支持的系统事务机制核对目标、反向依赖、保护包和完整变更集合。用户确认后在可协调的执行边界重验，限定已确认的单个包实例。不得附加依赖删除、自动清理或套用 deb purge。成功后核实目标已移除再清理对应凭据和缓存。
6. 若需要额外系统组件，明确两壳发行渠道的安装来源、权限、升级和缺失行为，验证实际可获得的构建。优先复用系统现有能力，不增加常驻特权服务。只有拒绝路径或手动指引时，本项不能记作完成。

## 实施验收清单

- [ ] 在非特权隔离 RPM 根用合成 RPM 和本地包库，从 Facade 下载、校验、安装、启动、重启、两次更新到单包卸载。只在系统授权边界接入隔离执行器。记录安装前后精确包、入口、版本、数据库和更新检查结果，使用真实事务而非固定命令输出。
- [x] 覆盖同名不同架构、noarch、epoch/release、同版本重新安装、低版本、依赖缺失后补齐、系统锁和脚本失败。确保原应用可核对并可继续恢复，未伪造升级。
- [x] 通过系统外部更新、卸载及替换旧入口，验证原实例与过期确认不再有效。系统导入的 RPM 不能误走 deb 删除或外部独立文件隔离。
- [ ] 在隔离执行器中核实确认后只移除目标包，另测取消、拒绝、保护包、反向依赖、附带删除、授权期间目标变化、执行后写库失败。取消或失败不误清记录，不影响邻居包。
- [x] 在没有 RPM 工具的 Linux 和两种包管理器并存的环境检验分流。缺少卸载能力只限制该动作。真实系统授权和两壳发行构建的证据由 38 负责。

## 边界与交付

本项是 048 的新增产品范围，047 没有要求 RPM 自动卸载。保持 deb 已有流程独立，35 不以本项为前置。实际支持的后端和发行版按原生验收结果登记。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- 实施：Linux RPM 授权前以下载时 SHA-256 检验并封存字节，经可信绝对路径的 rpm 读取包 NEVRA；交接系统认证后，以同一目标数据库查询 name.arch，仅唯一且完全相同的 NEVRA 能通过，否则保留待核实。未将 .deb 路由用于 RPM。
- 普通用户验证：`cargo test -p yezi-desktop --lib rpm` 核对明确 root/dbpath 的执行参数、epoch/release/arch 不一致、多行状态以及封存后替换原下载的情况。此组不等价于原生安装验收。尚缺单包卸载确认/系统导入和反向依赖、跨中断事务、两壳实际出包，不声明本工单完整通过。
- 真实 RPM 4.20.1 隔离事务：运行 sh scripts/test-isolated-rpm-lifecycle.sh。以普通用户构建 3 个脚本为空的 noarch 包；bwrap 独立 user namespace + 只读宿主 + 专用临时 root/rpmdb 中首次装 1、更新 2 与 3，每次验包/文件归属、NEVRA 和实际 version 文件，最后仅移除目标并读回数据库和文件均不存在。没有更动宿主包；这是原生 RPM 工具在隔离环境的证据，不替代 YeZi Facade 卸载预览、授权和状态写回。

- S16 适配：读取封存归档 NEVRA，同一快照交系统。只在已配置的发行版系统数据库查询 name.arch 的实际文件；用 rpm -qf 精确验证候选入口的包身份、完整 epoch:version-release 与路径。重启继续读 SQLite 里的期望包身份；同名或同版本不同 release 不作为证据。无可执行入口、多个候选或未知数据库均不提升为成功。
- [x] 普通用户运行 YEZI_RUN_RPM_CORE=1 sh scripts/test-isolated-rpm-lifecycle.sh：回环 Release → Core 安装入口 → SHA 封存 → 真实隔离 rpm 归档/数据库/文件所有者 → 首装实际 CLI → SQLite 重开 → 两次原位更新。第三代 GitHub tag 3.0.0，真实本地仍 2.0.0、仅 RPM Release 从 2 改成 3；程序字节不必改变。读回展示本地 2.0.0，完成回执独立记录 release 3.0.0 和同一 NEVRA 目标，新程序可实际启动。第四次同名资产实际为另一个包，在授权前退回；交接次数仍为三，另一个包未进库。替代点：系统认证和查询命令的地址改为私有命名空间的真实 rpm；卡片/桌面壳与原生发行版未跑。
- [ ] 现有“原生卸载命令执行器”没有可跨用户认证把受审的 rpmdb 实例号/安装事务号、依赖/保护策略和实际擦除原子绑定的接口。预览 rpm -e --test 再交 pkexec rpm -e <NEVRA> 是两个事务：同名同版本重装后路径/NEVRA 一样，旧授权会作用于新实例。在有发行渠道支持的可信 rpmts 辅助端、事务锁内实例和影响清单复核、以及同 NEVRA 更换实例的零副作用测试之前，保留系统手动卸载。脚本中的私有 rpm -e 不是产品卸载能力。预览/确认/权限级单包卸载不进通过项；外部更新盘点有独立回归。

- [x] 同一无脚本 noarch 归档使用隔离 rpm 重装，NEVRA 相同但 DBINSTANCE 确实改变。再装一个明确依赖它的普通邻包，真实 rpm -e --test 拒绝；目标 DBINSTANCE 和邻包文件均不变。这是原生命令边界的证据，不是 YeZi 提供了原子卸载确认。

### 原始验收逐项对照

1. 部分通过：真实 Core 首次装 + 实际 CLI + SQLite 重开 + 两次更新已证。缺产品单包卸载及完整双壳/Facade 组合；工具夹具的直接 rpm 擦除不是该产品能力。
2. 通过（隔离 RPM 4.20.1）：noarch、Epoch/Release-only、同 NEVRA 重装见主生命周期夹具。实际并装 x86_64/i686 时生产预检拒绝，两个 DBINSTANCE 及文件均保留；明确去掉自建 i686 夹具后，缺依赖的升级不覆盖旧 x86_64，补装依赖成功更新。独立进程争用同一真实 rpmdb 写锁时不改实例，释放后可重试。一个仅返回 42 的私有测试回调令真实 RPM %pre 失败，旧实例、内容未变；正常包重试到 v3，尝试降到 v1 被拒绝，保持 v3 的实例和文件。复测：scripts/test-rpm-coinstall-retry.sh 与开启 YEZI_RPM_TRANSACTION_FIXTURE 的 scripts/test-isolated-rpm-lifecycle.sh。没有实际系统授权或宿主包变更。
3. 部分通过：已验证错产品归档前置拒绝；未贯穿外部包管理器替换/卸载后的完整系统导入与旧授权失效。
4. 部分通过：开启 YEZI_RPM_TRANSACTION_FIXTURE 后，真实 librpm 写锁内核对 NEVRA、DBINSTANCE、INSTALLTID、依赖及唯一 TR_REMOVED，拒绝同版更换实例；在隔离库实际擦除目标后核对邻包。另启 YEZI_RUN_DNF4_POLICY=1 时在同一夹具内验证 DNF4 真实 solver、protected_packages、反向依赖和目标保留。生产仍缺受信发行版事务适配：不能把自己的 rpmts 写锁等同 DNF 的插件、状态和历史提交，预演后再跑普通 rpm -e 也没有同一事务身份。无授权时仅限制该动作，已导入 RPM 不经 deb 或文件隔离。
5. 部分验证：路由绑定真实可用的 RPM 工具、固定系统路径，缺工具时不经 deb 替代；双包管理器共存、原生授权与发行壳待 38。

安装交接防止已知跨包覆盖：封存归档若声明 Obsoletes、存在同名异架构/多实例，拒绝交接；当前未安装用 -i，对生产升级同样拒绝交接并提示“用系统包管理器更新，可以先下载”。因为前置探测与授权后的 rpm 不同锁，即使唯一同架构也不能证明待替换的实例。仅供隔离样例使用的 -U 不是生产能力。


公共盘点复测：原 YEZI_RUN_RPM_CORE=1 sh scripts/test-isolated-rpm-lifecycle.sh 覆盖真实 RPM 同 NEVRA 重装、外部升级/移除、非支持入口位置及邻包同路径复用。盘点用 name.arch、DBINSTANCE、INSTALLTID、NEVRA 与入口归属分开确认；外部变更不得继承原发布 SHA 或旧确认，已装却无可信入口时保留本机版本但不能启动。主动导入的已核实 RPM 也不走 deb 或外部可移除文件；缺工具或查询失败不被解释成已卸载。夹具另有真实私有 deb 数据库，分别验证两工具共存、只有 RPM、只有 dpkg 时的归属与动作。若没有 dpkg 工具，脚本会报告跳过共存分项；不把私有数据库结果写成宿主发行版和授权验收。

**最终隔离验收（第 3、5 项）。** 原生工具运行在私有库：先把同一 NEVRA 重装为新的 DBINSTANCE，再从外部更新至无已知可启动入口，最后移除并由邻包占用原路径。通过公开盘点、启动和移除预览确认实例换代后旧确权失效、无可信入口不冒充未安装，且旧路径不会路由到邻包。另在这一个进程实际安装普通测试 deb 和 rpm，分别关闭一种及保留两种查询，核对路由、无卸载能力和归属。真实 Core 及多架构两套用例、DNF4 的 protect/依赖、同库写锁和无特权的事务工具都运行成功。原第 1、4 项仍未签：产品不自动升级或擦除已安装的 RPM。上文的直接 rpm 事务或测试执行器不得解释为生产能力。

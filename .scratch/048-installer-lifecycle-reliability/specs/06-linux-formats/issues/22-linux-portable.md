# Issue 22 · 验证 Linux 独立 ELF、便携目录和运行时兼容性

Status: resolved
Blocked by: 17, 21

[S06 · Linux AppImage、便携版与 RPM](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · Linux 便携版。直接前置为 [17](../../05-selection-results/issues/17-asset-compatibility.md)、[21](21-unix-permissions.md)。直接后续为 [38](../../10-native/issues/38-linux-formats.md)。原生验证见 [38](../../10-native/issues/38-linux-formats.md)。

## 用户目标

让用户能在 glibc、musl 或静态发布的程序中选到可运行构建，区分裸 ELF、需要配套文件的便携应用和 AppImage。

## 生产入口

- `crates/yezi-desktop/src/installer/{single_file,plan,portable,inplace,platform/linux}.rs`
- `crates/yezi-desktop/src/installer/{terminal,managed,tools,uninstall,recovery}.rs`
- `crates/yezi-scanner/src/{linux,executable}.rs`

## 共享核心的实施范围

1. 在 17 的选包之后用文件内容复核 ELF 类别、机器类型、入口、程序头、动态加载器和可判断的本地依赖。涵盖普通可执行程序、PIE、静态程序和去除节区信息的有效样本，不能只看后缀或某个节名。
2. 根据实际解释器及库可用性处理 glibc、musl、静态构建和合法兼容环境。检查阶段不执行刚下载的程序。将需要相对共享库、资源或启动脚本的构建保留为完整目录，避免拆散依赖。
3. 识别 AppImage 后交给 19、20。系统包或外部包管理器的入口不进入普通文件替换。对不可执行挂载点、目录权限及未满足的运行条件给出原因和可用动作。
4. 打通自管目录、已绑定的外部单文件、改名、终端启动及工作目录。保留用户配置和邻居，替换失败可恢复，卸载以独立权限与实例凭据为准。

## 实施验收清单

- [x] 通过本地 Release 提供 x86_64、aarch64、多种 libc、静态程序及错误标注的文件。自动选择和下载后的判断一致，明确不兼容时不覆盖旧版。未标注 ABI 的正常文件仍能使用。
- [x] 独立 ELF、ZIP、.tar、.tar.gz、.tgz 和 .tar.xz 的有效样本经实际解压，至少用一个依赖私有 .so 的可运行应用核实目录布局、启动参数、执行位和运行版本。
- [x] 覆盖普通和不可执行目录、缺解释器、缺本地库、只读位置、文件替换冲突、更新中断及自然 umask 002/022。确认旧件可恢复、没有越权改权限、没有残留虚假任务。
- [x] 通过双壳重启盘点后再更新，测试自管卸载与恢复、外部绑定无移除权和 PATH 冲突。deb、RPM、AppImage 不走这条独立程序流程。

## 边界与交付

与 21 共享权限和用户命令判断。不得通过试运行未知第三方资产来猜测依赖，原生测试只启动预制的无副作用样本。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- Linux/x86_64 隔离生产入口：`cargo test -p yezi-desktop --lib program_headers_validate_sectionless`。用本地 cc 建立依赖私有 libsample048.so 的最小 PIE，去掉非运行所需的节头，再经真实 Tar 暂存、入口校验、清单、提交，临时目录中的原程序与部署程序均实际返回成功。单文件模式拒绝丢失私有库的部署。生产检查不启动下载物；PT_LOAD、PT_INTERP 和 PT_DYNAMIC 提供入口、加载器与依赖证据。
- 本轮未覆盖非 x86_64 原生内核、全部 libc/挂载条件、两壳两次连续更新及 38 的发行版验收。系统库白名单仍不等于完整动态加载器模拟。
- 补充：实际 C 编译器/链接器生成的无节头 PIE 与私有 SO，经生产 TAR 暂存、校验和发布入口验证三种归档：缺库、库在未声明搜索的子目录均未生成安装目录；按 $ORIGIN 放置的正确归档成功部署并运行。DT_RUNPATH 优先于 DT_RPATH，只承认可解析且仍在该包暂存根内的 ORIGIN 路径；不借宿主当前目录推测。此用例验证直接依赖，不声称覆盖全部 ELF 动态加载器行为。

- 复核第二项：真实主程序（参数 --version 输出 fixture-v42）、私有库与 standalone。普通 TAR、ZIP、tar.gz、tgz、tar.xz 均走实际生产解包到独立临时目录并运行，检验运行版本、参数、目录和执行权限。

- [x] 用普通 C 链接真实的 CLI → 私有 libsample048.so → 私有 libleaf048.so；每层按其声明的包内 $ORIGIN 路径定位并核对 ELF 字宽、字节序、机器类型、ET_DYN 和间接依赖。拒绝归档缺一级或二级库以及库放错目录，先于发布；完整 ZIP/TAR 系列解压后的 CLI 实际执行 --version 成功。只核实静态可见的 DT_NEEDED，未声称遍历运行时 dlopen 或支持所有系统加载器搜索规则。

### 原始验收逐项对照

1. 通过（CPU/ABI 文件与 Release 选择）：scripts/test-linux-runtime-releases.sh 实际生成、链接并运行 x86_64/aarch64 × GNU/musl/静态六份独立程序，ARM 使用用户态 QEMU。Core 经同一回环 Release 看到六资产，真实动态 GNU 宿主自动选本机 GNU；不存在所需原生 musl 解释器时，显式选择无写库；临时只读命名空间可正常运行有匹配 musl 的自制样本。只模拟另一 CPU 没有运行时证据，三构建间自动选取保持歧义且不写安装行；显式选择依次核对三种 ARM 归档的实际内容，成功项经 SQLite 重开读回。另一个 Release 只有每 CPU 一个静态候选，可自动选 ARM，不把本机 GNU 假定为其运行时。既有测试覆盖错标构建自动/手选均不覆盖旧版与未标 ABI 的普通文件。这不是 ARM 原生内核或发行版验收。
2. 通过：见原始勾选，使用实际归档、执行位与 --version。
3. 部分验证：缺直接/间接私有库、包内放错路径不会部署。不同挂载权限、替换冲突/更新中断与两种 umask 未在本样本形成完整矩阵。
4. 部分通过：回环 Release 经 Core、SQLite 多次重开，三代 C 编译 ELF 实际运行报版本；写库失败回滚旧件，再更新。过期二代卸载令牌不能删三代，自管入口成功移除和恢复，相邻配置保留。不同 UI 原生重启及全部 PATH/外部权限组合仍未合验。

- 固定 b8e0f9ce 在 Linux x86_64 用真实 cc ELF、Zip、本地 HTTP 和 SQLite，从 Tauri 实际 install_app IPC 及 GPUI 真实队列分别安装、重开、原位更新，二次运行核实程序版本及用户邻居；分别从公共 Facade 确认并恢复。Tauri 1/1 与 GPUI 用例通过。Desktop11/11 同组含实际 noexec 挂载、自然 umask 002 与 022、PATH 相邻碰撞、外部绑定无移除权、恢复时不覆盖已有文件，及中断/迟到写库回滚。此前六个真链接架构、运行时正反样本、私有间接库及错目录与真实只读父目录失败见上；只启动自制的无害 fixture。原生其它发行版桌面、封装包和 FUSE 另归 38。

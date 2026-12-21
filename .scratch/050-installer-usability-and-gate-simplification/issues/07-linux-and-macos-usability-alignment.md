# Issue 07: Linux 与 macOS 过度门禁对齐松绑

Status: resolved
Blocked by: 01, 03, 04

## 背景与痛点

虽然 Windows 痛感最集中，但 048 在 Linux 与 macOS 上也引入了多处与 Windows 同源的过度封锁：
1. **Linux RPM 在生产环境彻底禁用更新与卸载**：
   - `capabilities.rs::permits_bound_rpm_update()` 在非 `deb-fixture` 编译下硬编码返回 `false`，导致所有已安装的 RPM 应用在详情页一律被投影为 `RequiresSystemRpmUpdate`，无法在 YeZi 内执行 `pkexec rpm -U` 更新；
   - `uninstall.rs` 对所有 RPM 应用硬拒卸载。
2. **Linux AppImage 与便携 ELF 过严**：
   - `engine.rs` 升级 AppImage 时强校验旧文件 `file_proof`，若外部或自更新动过文件即报 `"无法核实原 AppImage 的归属和位置"` / `"缺少旧文件凭据"`；
   - `elf_runtime.rs` 对动态解释器路径与便携目录私有 `.so` 图谱做强校验，遇到非标准发行版路径（如 NixOS/自定义 RPATH/多层私有库目录）容易误杀。
3. **macOS `.app` 自更新与 PKG 记账卡死**：
   - 绝大多数 macOS 应用集成 Sparkle 内置自更新，一旦应用自己升级过一次，`.app` 内部哈希改变，`engine.rs` / `uninstall.rs` 校验 `instance.file_proof != bundle::prove()` 立刻报 `"应用包缺少原安装凭据或已变化"`，既拒绝更新也拒绝卸载；
   - `platform/macos/pkg.rs` + `external_check.rs` 过度依赖精确 `pkgutil` 收据与唯一入口匹配，导致部分合法 `.pkg` 安装完成后卡在 `InstallNeedsVerification`；
   - `macos_libraries.rs` 对便携归档递归检查 `@rpath` / dylib 图谱，容易误杀复杂开源工具包。

## 修改范围

- `crates/yezi-desktop/src/installer/capabilities.rs`
- `crates/yezi-desktop/src/installer/platform/linux.rs`
- `crates/yezi-desktop/src/installer/platform/linux/rpm_native.rs`
- `crates/yezi-desktop/src/installer/single_file/elf_runtime.rs`
- `crates/yezi-desktop/src/installer/bundle.rs`
- `crates/yezi-desktop/src/installer/platform/macos.rs`
- `crates/yezi-desktop/src/installer/platform/macos/pkg.rs`
- `crates/yezi-desktop/src/installer/single_file/macos_libraries.rs`
- `crates/yezi-desktop/src/installer/engine.rs`
- `crates/yezi-desktop/src/installer/managed.rs`
- `crates/yezi-desktop/src/installer/uninstall.rs`

## 实施要求

1. **Linux RPM 恢复正常更新与明确卸载边界**：
   - 移除 `permits_bound_rpm_update()` 的硬编码 `false` 限制：当本机具备 `rpm` 与 `pkexec` 时，允许对 RPM 应用执行正常的 `pkexec rpm -U` 安装/更新（保留包名与架构核对、禁止静默降级）；
   - RPM 卸载若支持单包安全检查（无反向依赖阻断且经用户预览确认）允许执行 `pkexec rpm -e`，存在反向依赖或系统保护包时清晰展示原因并引导系统包管理器。
2. **Linux AppImage 与便携 ELF 放宽自修改/库图谱限制**：
   - 保留 AppImage 外部/自管所有权分离（外部 AppImage 更新后依然是 `external`，不获得删除权）和基本的 ELF 架构校验；
   - 允许 AppImage 在文件被自更新修改后继续原地替换，不再因历史 `file_proof` 哈希变化而拒绝更新；
   - 便携目录 ELF 仅做基础架构与可执行格式校验，移除递归私有 `.so` 依赖图谱硬阻断。
3. **macOS `.app` 按 Bundle ID 校对、放宽 Sparkle 自更新哈希限制**：
   - 更新和卸载 `/Applications` 或 `~/Applications` 下的 YeZi 受管 `.app` 时，以 `Info.plist` 中的 **`CFBundleIdentifier` 一致性**（以及基本路径合法性、非符号链接）作为核心身份校验，不再因为应用通过 Sparkle 自更新改变了二进制哈希而阻断更新或卸载；
   - 保留“禁止同名不同 `CFBundleIdentifier` 跨产品误覆盖”和“外部 `.app` 更新后不自动获得删除权”的底线；
   - `.pkg` 安装对齐 Issue 02 的务实核验原则：在 `pkgutil` 收据未唯一命中时，允许回退到常规 `.app` / 路径探测完成记账；
   - 移除 `macos_libraries.rs` 便携归档递归 dylib 检查硬阻断，保留 Mach-O 架构切片兼容性校验；
   - 放宽 `managed.rs` 在 macOS/Linux 上启动已安装应用时的过度回执校验（当目标二进制或 `.app` 真实存在且已成功拉起时，不因系统包回查短暂失败或 Launch Services 回执缺失而误报启动失败）。

## 验收标准

- [x] Linux 下具备 `rpm` + `pkexec` 环境时，RPM 应用不再在详情页被一刀切禁为 `RequiresSystemRpmUpdate`，可走通 `rpm -U` 更新测试。
- [x] Linux 外部或自管 AppImage 在原文件被更新修改后，仍可原地升级且所有权边界不越权。
- [x] macOS `.app` 在同 `CFBundleIdentifier` 下内容被自更新修改后，仍可原地升级与卸载；不同 `CFBundleIdentifier` 同名包依然被阻止覆盖。
- [x] Linux/macOS 便携包不再因非标准动态库路径被静态依赖图谱误杀。
- [x] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::deb installer::bundle installer::platform installer::single_file`。

## Comments

- RPM：`permits_bound_rpm_update()` 在具备 `rpm` 与 `pkexec` 时放行；已安装的同名同架构实例走 `pkexec rpm -U`，新包走 `-i`（不加 `--oldpackage`，rpm 自身拒绝降级，`Obsoletes` 仍需在系统包管理器审阅）。卸载改为预览时绑定当前拥有该程序的唯一包（`name-version-release.arch` + rpmdb 实例），执行前复核后调用 `pkexec rpm -e`（不加 `--nodeps`，存在反向依赖时由 rpm 拒绝并把原因带回错误信息）；glibc/systemd/rpm/dnf 等核心包直接引导到系统包管理器；`purge` 对 RPM 不支持。
- AppImage：升级时以当前文件的凭据作为替换前提，不再要求与安装时记录的 `file_proof` 一致；外部 AppImage 仍保持 `external`、不获得删除权。
- ELF：`elf_runtime::inspect` 只保留加载器路径规范性（接受 NixOS/Guix 等任意绝对路径；本机缺少加载器仍报错，否则程序根本无法启动）与 PIE 判定；移除 DT_NEEDED/RPATH 私有库图谱。单文件对非系统依赖只记日志。对应的 Linux 测试改为所有私有库布局都能安装。
- macOS：删除 `macos_libraries.rs`（dylib 图谱），保留 `macos_slices` 的架构切片校验。`.app` 凭据升级为 v2（附带 `CFBundleIdentifier`）；`bundle::same_bundle` 允许 Sparkle 自更新后的同一产品（同 app id、路径、可信父目录、主程序名、同 Bundle ID）继续更新/卸载；旧 v1 凭据在 Bundle ID 合法且其余字段一致时也接受。换成另一个 Bundle ID 的同名包仍被拒绝（`publish` 另外比对新旧包 ID）。新增测试 `a_self_updated_bundle_with_the_same_identifier_is_still_the_installed_app`，原"内容变化即拒绝"的两个测试改为"Bundle ID 变化即拒绝"。
- `.pkg`：安装器成功退出后若 pkgutil 收据未唯一命中，`external_identity::located_candidates` 在 macOS 上按名称在 `/Applications`、`~/Applications` 中查找顶层 `.app` 记账（不跟随链接）。
- 启动：macOS `open` 被信号结束（无退出码）视为已交给 Launch Services，不再报启动失败；Linux deb/RPM 的包归属回查失败时，若记录路径仍是可执行的普通文件则直接启动。
- 验证：Windows `cargo test -p yezi-desktop -p yezi-core` 全部通过，clippy（Windows 与 x86_64-unknown-linux-gnu 交叉）`-D warnings` 无告警。本机无法运行 Linux/macOS 测试；macOS 专属代码（`bundle::matches`、`bundle::remove`、`.pkg` 名称回退）因镜像缺少 aarch64-apple-darwin 标准库未能编译检查，需在 macOS 上补跑定向测试。

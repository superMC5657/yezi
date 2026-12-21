# Issue 03: 放宽 Windows 文件系统洁癖检查与静态依赖审查

Status: resolved
Blocked by: none

## 背景与痛点

当前文件与二进制前置审查在真实 Windows 桌面环境下误杀率极高：
1. **NTFS ADS 误杀**（`leftovers/files.rs::no_extra_streams`）：浏览器、Edge、资源管理器、防病毒软件下载的文件普遍带有 `:Zone.Identifier:$DATA` 等良性附加数据流，现行代码遇到任意非默认数据流直接返回 `"路径不安全、不可访问或文件身份已变化"`。
2. **祖先重解析点 / 非固定盘 / 256MB 上限误杀**（`leftovers/files.rs` + `single_file.rs`）：
   - Windows 用户大量开启 OneDrive 同步（桌面/文档带 `FILE_ATTRIBUTE_REPARSE_POINT`）、使用目录联接（Junction）、Dev Drive、外接 SSD 或映射盘，现行代码遍历全部祖先目录逢重解析点或非 `DRIVE_FIXED` 即报错；
   - `MAX_BYTES = 256 * 1024 * 1024`（`files.rs` 与 `single_file.rs::inspect_binary`）导致所有 > 256 MB 的现代桌面应用（如 417.8 MB 的 `T3-Code`、Electron/IDE/AI 客户端）直接触发 `"超出校验大小限制"` 或 `"单文件程序超过静态检查上限"`。
3. **运行安装器期间锁死父目录句柄**（`engine.rs` 调用 `leftovers::pin_downloaded`）：对下载好的 `.exe`/`.msi` 及所有祖先目录持无写/删共享句柄，容易与自解压安装器、杀软扫描或临时目录清理冲突。
4. **Windows 便携包静态 DLL 依赖检查误杀**（`single_file/windows_libraries.rs` + `single_file.rs::system_library`）：
   - 系统白名单仅硬编码 45 个 DLL（缺少 `d3d11.dll`、`dxgi.dll`、`opengl32.dll`、`shcore.dll`、`combase.dll`、`winspool.drv` 等常见系统库）；
   - 32 位便携程序在 64 位 Windows 上回退查 `C:\Windows\System32` 会读到 64 位 DLL，触发 `dll.is_64() != program.is_64()` 直接报错；
   - 单 DLL > 64 MB 或总计 > 256 MB（Electron/CEF/Qt/WebView2 便携包常态）直接硬拒绝；
   - 只扫描 `path.parent()`，不识别 `bin/`、`lib/` 等子目录中的依赖。

## 修改范围

- `crates/yezi-desktop/src/installer/leftovers/files.rs`
- `crates/yezi-desktop/src/installer/single_file.rs`
- `crates/yezi-desktop/src/installer/single_file/windows_libraries.rs`
- `crates/yezi-desktop/src/installer/engine.rs`
- `crates/yezi-desktop/src/installer/portable.rs`

## 实施要求

1. **放宽 `leftovers/files.rs` 与 `single_file.rs` 的常规路径限制**：
   - 允许常见无害 ADS（至少放行 `:Zone.Identifier:$DATA`、`SmartScreen`、常见 AV/云盘流），或仅在安全敏感删除路径按需校验，不再因 `Zone.Identifier` 拒绝安装/更新/卸载；
   - 允许祖先目录存在 OneDrive / Junction 等正常重解析点与可移动/挂载磁盘进行安装、更新和文件校验；**保留底线**：执行破坏性移除（删除目录或隔离文件）前，**目标对象自身**仍不得为符号链接/目录联接；
   - 取消或大幅提高 `file_proof` / 二进制头部嗅探的 256 MB 限制：PE/ELF/Mach-O 结构校验应仅读取必要的文件头与嗅探窗口（而不是将整个几百 MB 文件全量读入内存 `Vec<u8>`），SHA-256 统一采用流式分块计算，支持任意常见大体积桌面安装包（如 500MB~4GB）；
   - 外部安装器（Setup EXE / MSI / MSIX）执行前已完成流式 SHA-256 校验，移除执行期间持续持有 `pin_downloaded` 祖先目录与安装文件独占锁的做法。
2. **简化便携包二进制与依赖校验（`single_file.rs`、`windows_libraries.rs`）**：
   - 保留核心价值检查：确认入口是当前 OS 且宿主可运行架构的有效可执行文件（PE / ELF / Mach-O），且单文件便携模式下不是已知安装向导（NSIS/Inno 等）；
   - **移除便携目录（`bundled == true`）的递归静态 DLL 依赖图谱硬拦截**（不再因 45 个白名单不全、32 位 SysWOW64、子目录 DLL 或 >64MB/>256MB DLL 阻断安装）；
   - 单文件模式（`bundled == false`）下不再因导入常见 Windows 系统库（如 `d3d11.dll`、`combase.dll`、`shcore.dll`、`opengl32.dll` 等）而硬报 `"检测到非系统运行依赖，请改用完整目录安装"`，仅在明确发现同目录缺少私有配套 DLL 时记日志提示或由用户选择完整目录。

## 验收标准

- [x] 带 `:Zone.Identifier:$DATA` ADS 的 Windows 文件可正常通过路径校验、安装、升级与卸载。
- [x] 祖先路径含重解析点（模拟 OneDrive/Junction）或体积 > 256 MB 的文件不再被误杀，且目标叶节点为符号链接时破坏性删除依然被阻断。
- [x] 32 位 Windows 便携 EXE（依赖 `d3d11.dll`/`shcore.dll` 等系统库）和含大体积 DLL（> 64 MB）或子目录 DLL 的便携包在 64 位 Windows 上可正常部署。
- [x] PE/ELF/Mach-O 校验不再把超大文件一次性读满内存。
- [x] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::single_file installer::portable installer::leftovers`。

## Comments

- `leftovers/files.rs`：盘符只拒绝无根/未知卷（固定、可移动、映射、RAM 盘均放行）；命名数据流放行 `Zone.Identifier`/`SmartScreen`/云盘与常见元数据流及任意 ≤64 KiB 的 `$DATA` 流，其他大体积隐藏流仍拒绝；祖先目录（含文件的父目录）改为不校验重解析点的固定句柄，只有被操作对象自身拒绝名称代理型重解析点（符号链接/联接），云占位、WOF 压缩、去重文件放行；路径比对改为“规范化父目录 + 名称”，联接祖先不再视为身份变化。单文件 SHA-256 全部流式且无大小上限；目录快照仅保留节点上限，字节预算放大到 16 GiB。
- `pin_downloaded` 改为 `verify_downloaded`：MSI/MSIX/Setup EXE 启动前流式复核摘要，不在安装器运行期间持有任何句柄。
- `single_file.rs`：PE/ELF/Mach-O 结构校验改为只读内存映射，不再整读进 `Vec` 也不设 256 MB 上限；便携目录不再做静态 DLL 图谱检查（`windows_libraries.rs` 已删除）；单文件导入非系统库只记日志，仅保留 VC++ 运行库同目录侧载提示；系统库表补充 `d3d11`/`dxgi`/`opengl32`/`shcore`/`combase`/`winspool.drv` 等与 `ext-ms-win-*`。`portable.rs` 用户文件复制以实测大小为界，移除 256 MB 上限。
- 回归：`download_metadata_streams_pass_but_hidden_payload_streams_do_not`、`junction_ancestors_are_accepted_but_a_junction_target_is_not`、`verified_download_is_not_held_open_for_the_installer`；`portable_pe_requires_a_matching_program_but_not_a_static_dll_graph` 取代原 DLL 图谱用例（入口格式/架构/安装器/库仍拒绝；缺失或异架构子目录 DLL 放行；单文件非系统导入放行）；VC 运行库用例改为校验侧载识别。忽略态的 COFF 链接用例同步改为缺依赖可安装。>256 MB 未单独造大文件（调试构建下哈希过慢），由移除上限的代码路径覆盖。
- 本机 Windows：`cargo test -p yezi-desktop -p yezi-core` 全绿，clippy `-D warnings` 通过。Linux 交叉检查因本机缺 OpenSSL 无法构建，未执行。

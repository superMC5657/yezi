# ADR-0004: 流式安装引擎与零信任 SHA-256 完整性校验

- **状态**: Accepted
- **日期**: 2026-09-03
- **决策者**: 架构与安全团队

## 上下文

从第三方公共加速镜像下载二进制安装包存在中间人篡改或恶意投毒的风险。开源应用商店必须建立严密的零信任安全防线。

## 决策

1. **强制 SHA-256 流式校验与零信任状态判定**：
   - 安装引擎在分块下载网络流的同时实时计算 SHA-256 哈希值。
   - 文件下载完成后，若 Release 资产或 `checksums.txt` / `SHA256SUMS` 提供了官方预期哈希，必须进行强制比对：一旦哈希不匹配，立即无条件阻断安装、销毁临时文件并向前端告警；
   - 若上游官方未发布任何校验哈希，流式哈希仍会计算并持久化至本地数据库以备审计，但事件状态必须明确标识为未校验（`completed_unverified`），禁止向用户虚假声明“已通过官方校验”。
   - **hash-skip 不等于本次下载校验通过**：`should_skip_download` 仅当本地存在且大小>0、期望哈希非空、本地 SHA-256 与期望一致时命中；`SkipDone::finish` 零网络直接返回并补发终态事件（`verified` / `completed_unverified`）+ `download skipped`（info），不得把跳过读作“本次传输通过了校验”。
2. **应用内仅下载模式（`download_asset`）**：
   - 宿主原生不可安装的资产类型（如 `.7z`、`.rar`、`.tar.bz2` 或与宿主不匹配的发行包；Windows 具备能力时的 MSIX/MSIXBundle 属于系统安装路径，见 ADR-0035）经应用内同一镜像改写、流式下载、SHA-256 校验与 `yezi://download-progress` 进度通道落盘至用户下载目录，不调用安装器或外部浏览器；
   - 落盘后经 `show_file_in_folder` / `open_folder` 调起系统文件管理器定位文件（Windows `explorer /select`、macOS `open -R`、Linux 打开父目录）。
3. **多平台安装引擎与系统提权规范**：
   - **Windows MSI**: 先以 `msiexec.exe /i <file> /qn /norestart`（附 `MSIFASTINSTALL=7` 跳过系统还原点）尝试静默安装；若返回 `1602`/`1223` 视为用户取消，`1641`/`3010` 记为待重启；其余非零退出时自动唤起一次 `msiexec.exe /i <file> /norestart` 交互向导（可触发 UAC）。交互向导不再二次重试。
   - 安装成功后固定等待 800ms 让系统落盘（注册表/文件写入），再嗅探安装路径；外部向导异步落盘导致的路径晚到，由 5×500ms 重试循环兜底。
   - **Windows Setup EXE**: 交互式拉起——setup_exe 无 NSIS/Inno 引擎可调用（exe 本体即安装器），Nsis/Inno/Unknown 一律返回空参数、不带静默开关，由其自带向导控制流程（可见进度、可取消），调用方 `.wait()` 等待完成；退出码 1602/1223 映射为用户取消，NSIS 另识别 1，Inno Setup 另识别 2/5。未知引擎的 1/2 保留为错误。嗅探/分类逻辑与 App 层确认弹窗不受影响。
   - **便携版 ZIP / 二进制 Tarball**：ZIP 自动安全解包、Tarball（`.tar.gz`/`.tgz`/`.tar.xz`/`.tar`）剥顶层（strip首层）+ 防路径穿越 + Linux/macOS chmod兜底解包至 `%LOCALAPPDATA%\Programs\yezi-apps\<owner>-<repo>\`（tar权重+5垫底、仅本平台可装），利用 PowerShell COM 组件自动在桌面建立快捷方式，并写入数据库以便后续无残留清理；`.tar.bz2`/`.7z`/`.rar` 归 Other 仅下载不安装。
   - **单文件便携二进制（`portable_binary`）**：Linux/macOS 上无后缀的裸可执行资产（文件名含平台词，体积过 1MB 门槛），打分低于 tarball；经同一 SHA-256 校验后，复制至便携根目录下的 `<owner>-<repo>/`（macOS `~/Applications/yezi-apps`，Linux `~/.local/bin/yezi-apps`，可由 `portable_dir` 设置覆盖），文件名剥离平台/架构/版本后缀并设 `0o755`，升级时原子替换旧文件、失败回滚；不创建快捷方式，Windows 上跳过；卸载沿用便携隔离目录清理策略。
   - **共享目录安装**：压缩包或单文件也可以只把程序放进共享目录（`shared_dir` 设置，默认 `~/.local/bin`）。程序由 `installer/single_file/program.rs` 识别，全程只读文件，不运行任何内容：
     - 忽略说明、许可证、补全脚本与手册。所有程序候选均须通过本机校验，不能丢弃安装器或校验失败的程序后改选辅助程序。同目录下仅有主程序与配对的 Windows 控制台版本时可取主程序。文件名去掉平台、架构与版本后缀。
     - 有多个程序，或程序旁还有 DLL、数据等文件时拒绝，并提示改用便携版。共享目录通常在 PATH 里，放进去的 DLL 可能被其他程序加载，所以只放程序本身。
     - 同名文件已存在时拒绝，不覆盖。更新沿用原来的文件，不能改放位置。
   - **macOS DMG**: 执行 `hdiutil attach -nobrowse -readonly` 挂载 -> 探测卷内 `.app` 目录 -> 拷贝至 `/Applications`（无写权限时降级为 `~/Applications`）-> 强制调用 `hdiutil detach -force` 卸载释放卷。
   - **macOS PKG**: 优先通过 `installer -pkg <path> -target CurrentUserHomeDirectory` 或唤起系统 `open` 安装向导。
   - **Linux AppImage**: 执行 `chmod +x` 赋予可执行权限后直接启动，无需提权。
   - **Linux DEB / RPM**: 通过系统标准 `pkexec dpkg -i` / `pkexec rpm -i` 触发 PolicyKit 图形化提权交互，向用户清晰告知授权意图。

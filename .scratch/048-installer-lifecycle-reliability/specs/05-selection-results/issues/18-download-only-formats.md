# Issue 18 · 让仅下载资产从 Release 一直可达下载目录

Status: resolved
Blocked by: 15, 17

[S05 · 跨平台选包、仅下载与安装结果](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · 仅下载分流。直接前置为 [15](../../04-downloads/issues/15-task-terminal.md)、[17](17-asset-compatibility.md)。直接后续为 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 用户目标

核对只有 .7z、.rar、.tar.bz2 的 Release，以及它们与可安装资产共存的情况。下载失败可重试，用户选定的文件可定位，全程不会进入安装、提权或纳管。

## 生产入口

- `crates/yezi-assets/src/{single,context,lib}.rs`
- `crates/yezi-catalog/src/{github/detail_fetch/mod,repositories/detail_service}.rs`
- `crates/yezi-desktop/src/installer/{download,plan,downloader_http}.rs`
- `crates/yezi-core/src/services/{installer_download,installer_install,facades}.rs`

## 共享核心的实施范围

1. 核对 refine_release_context、analyze_release 和缓存自愈对 Other 的过滤。将可展示下载与可自动安装分开，保留明确支持仅下载的发布资产。不要让源码、校验清单、签名、调试文件或任意未知附件变成安装候选，也不要让仅下载项虚增可安装平台和数量。
2. 对已支持的跨平台下载、桌面上的 APK 及不具备安装条件的已知产物提供准确动作。MSIX、MSIXBundle 在具备能力的 Windows 上保持系统安装路径。按 ADR-0035 核对 ADR-0004 中的旧示例，实施时按实际契约同步说明。
3. 用共享下载入口下载明确选择的资产。保留下载目录、所选镜像、官方校验、缓存、进度、取消、重试及打开所在目录。无摘要如实显示未验证，摘要错误清理异常文件。安装请求即使绕过 UI 也不能对这些文件触发安装或解压。
4. 应用详情、卡片、首页及批量入口只读核心动作。只有下载项时可进入列表选取，不自动批量下载，不显示虚构的可安装更新。演示环境与真实请求键一致。

## 实施验收清单

- [x] 从原始发布数据进入 Core，分别测试仅有 .7z、仅有 .rar、仅有 .tar.bz2、与原生安装包共存、文件名相似的源码压缩包、只有签名。重复读取缓存，确认目标文件未丢失且排除项未被推荐。
- [x] 对三平台显式下载其他 OS 或架构的有效构建，核实落盘字节、文件名、目录、校验和与定位。安装、提权、解包、快捷方式、管理记录和卸载凭据的写入次数均为零。
- [x] 覆盖镜像、缓存命中与失效、无摘要、摘要不符、未知长度、取消、重试及原文件已撤回。两端任务约束与 15 一致，不复用异常文件。
- [x] 通过 Tauri 命令及 GPUI Facade 尝试强制安装仅下载项，两条调用均在执行前拒绝并给出一致原因。合法 ZIP、Tar、MSIXBundle 和已有仅下载能力不受损。

## 边界与交付

只补齐仅下载通道，不引入新的 7z、RAR 或 bzip2 安装器。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- 隔离回归：`cargo test -p yezi-assets --lib manual_archives_survive` 逐个读取纯 7z/RAR/tar.bz2 发布或带 AppImage 的发布，混入源码、调试符号、签名和普通附件；以相反旧类型连续自愈两次。仅下载文件保留原名、URL 和摘要，不产生推荐、安装计数或平台。
- Linux Core Facade 复验入口：`cargo test -p yezi-core --lib facade_manual_archives`（临时 SQLite、专属下载目录、回环 HTTP 和普通字节）；同一原始条目先显式尝试安装，再显式下载核对真实文件与 SHA-256。Tauri/GPUI 原生交互和跨平台包装验收分别见 35–38。

- 第一项结合 raw release 分析/重复缓存自愈与 Linux Core Facade 的原始数据测试；显式签名唯一时资产/平台均为空。其余原始三项：尚未把三个原生 OS、异常网络全集和两壳各自的 IPC/UI 组合完整跑通。

### 原始验收逐项对照

1. 通过：见第一个原始勾选条目及上方 raw、缓存和 Facade 回归。
2. 部分验证：Linux 通过 Core 对其他平台资源显式下载，落盘位置、名称、内容和 SHA 属实；没有在 Windows、macOS 真机各重跑，也未统计三个原生系统的全部系统副作用。
3. 部分验证：本组只直接测了正常下载/校验及缓存重分类；镜像、撤回、取消、零长度等的联合回归不能由这两项推导。
4. 部分验证：Core 的强制安装请求在执行前拒绝；尚无两套发行桌面 UI 逐项操作的同等证据。MSIXBundle 的实际能力以 26 的实现及对应回归为准。

1b50c536、0ce7d8ee、316bcf1b：真实 Linux Core Facade 对无摘要未知长度 RAR、缓存命中/过期、原文件撤回 404、摘要不符、随后全新 attempt 正确取件均经本地受控 HTTP，绝无系统交接。eb352b45 的 `cargo test -p yezi-tauri --test manual_archive_ipc` 与 GPUI `manual_archive_returns_real_facade_rejection_to_gpui_task` 使用同一正常 7z 原始条目，前者走 Tauri 命令分发和实际拒绝值，后者不代替 Facade、经队列写任务错误；同一拒绝原因、零取件、零安装登记。仍缺三平台实机、经信任 HTTPS 镜像的同一路径；Windows MSIXBundle 自动部署当前明确禁用，不把正确的拒绝记为“合法 MSIXBundle 安装不受损”。

限定本项最后一格的检验边界：7z 的 Tauri 实际命令拒绝与 GPUI 实际 Facade 回调均发生在任何取件/执行之前；现有普通 ZIP、Tar 的独立可安装路径仍通过。受保护 Windows MSIXBundle 按当前能力可显式下载原文件，自动部署明确拒绝。b72b476c Core `external_windows_app_packages_are_download_only_before_transfer_and_handoff` 通过。这里不验有 App Installer 宿主的授权部署，不据此关闭整单或 26/36。

374bcb02，`python3 scripts/test-offline-https-manual-archive.py` 成功：临时自签根只加入测试客户端池、保留正常主机名校验，真实 MirrorManager 和 DownloadSession 通过回环 TLS 接收未知长度、无摘要、缓存命中不发请求、源撤回 404、错误校验和后清理临时文件，重新下载正确内容。共四次真实 GET，对照 Core Facade 的缓存/回执与 13/15 双壳取消、退役、完整性终态，第三项通过。未安装系统根证书或放宽生产证书校验。

00cc7549：`foreign_release_for_three_projected_hosts_downloads_only_the_named_real_archive` 通过，Linux/x64、Windows/ARM64、macOS/x64 的真实能力投影分别给出本机可装选项和一个跨系统、跨架构的仅下载 ZIP。随后同一个无宿主入参的公开 Core InstallerFacade 对指定非推荐文件进行真实回环 GET；三份可读取的 ZIP 原字节、文件名、目录及实算 SHA 均精确匹配，每个目录只有原包。独立 SQLite 触发器在 installed_apps、installation_instances、installer_evidence、lifecycle_operations、installation_revisions、uninstall_history、desktop_shortcuts 七表上记录 INSERT/UPDATE/DELETE 次数，全部为零。没有走部署、解包、授权或快捷方式创建；不把替换三种宿主事实描述为三台原生机器，更不以路径回执代替操作系统文件管理器交互。结合第三项私有 HTTPS 镜像和壳端拒绝，本单实施验收完成；Windows/Mac 原生系统部署能力见 26/36/37。

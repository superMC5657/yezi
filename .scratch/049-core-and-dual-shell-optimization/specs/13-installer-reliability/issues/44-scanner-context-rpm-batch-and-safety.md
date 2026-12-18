# Issue 44 · `yezi-scanner` 共享 `ScanContext`、批处理 `rpm -qf` 与防 symlink 越界

Status: resolved
Blocked by: none

[S13 · 安装恢复、扫描与错误分类](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。没有直接后续。

## 目标与复现输入

1. `yezi-scanner/src/lib.rs:76-137` 与 `executable.rs:592-659`：每个缺失路径的应用触发 `ensure_import_path` → `resolve_installed_app_path`，在 Windows 上每次从头重扫全部 3 组注册表卸载项 + 5 个盘符 `C..G` + 4 个快捷方式目录，在 Linux 上全量读取所有 `.desktop` 并无超时循环跑 `dpkg -L`；
2. `linux.rs:298-313`：`rpm -qf` 未像 `dpkg-query`（256 路批处理）一样批处理，而是逐应用串行 fork 最多 256 次且无超时；
3. `custom_paths.rs:41-48,399-519` 等目录枚举无条目上限（若用户添加拥挤下载目录会全量读 PE VERSIONINFO），且 `entry.is_dir()` 会跟随符号链接/目录联接跳出配置根目录；
4. `registry.rs:47-85` 手写 `extern "system" { fn RegQueryInfoKeyW(...) }`，与工作区已引入的 `windows-sys::Win32::System::Registry` 重复。

## 生产入口

- `crates/yezi-scanner/src/{lib.rs,executable.rs,linux.rs,custom_paths.rs,registry.rs,macos.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 新增 `ScanContext`：一次采集并复用本轮扫描的 Windows 注册表卸载项快照、Start Menu/Desktop 快捷方式列表、Linux `.desktop` 索引，`ensure_import_path` 与 `resolve_installed_app_path_with_ctx` 共享同一上下文，消除 $O(N)$ 全系统重扫。
2. 将 `linux.rs` 的 `rpm -qf` 改为 256 路径批处理（与 `dpkg-query` 一致），并为 `dpkg -L` / `rpm -qf` 子进程增加超时保护（如 5s，超时终止子进程不挂死扫描）。
3. 为 `custom_paths.rs`、`list_lnk_dir`、`scan_unregistered_shortcuts`、`scan_linux_desktop`、`scan_applications` 增加单目录最大条目数上限（如 2,000 项，超限记录 debug 日志并截断）；在 `custom_paths.rs` 中将 `entry.is_dir()` 改为 `entry.path().symlink_metadata()` 拒绝跟随符号链接/目录联接目录。
4. 在 `registry.rs` 删除手写 `extern "system"` `RegQueryInfoKeyW` 声明，改用 `windows_sys::Win32::System::Registry::RegQueryInfoKeyW`。

## 实施验收清单

- [x] 新增单测验证 10 个缺失路径应用共享 `ScanContext` 时底层快照仅构建 1 次（非 10 次）。
- [x] 新增 `custom_paths` 安全单测：含指向外部目录的 symlink/junction 时不会遍历越界目录；目录含 >2,000 项时在上限处平稳截断不卡死。
- [x] Linux `rpm -qf` 批处理解析逻辑与超时处理有单元测试覆盖。
- [x] `cargo test --locked -p yezi-scanner --lib`（含 `matcher_eval_tests`）全绿。

## 边界与交付

保持 `yezi-scanner` 零 DB/HTTP/Tokio 依赖约束（`architecture_guards.rs:409-413`）及所有匹配打分评测基线不退化。

## Comments

- 代码基线 `78bd06c8`：一个扫描中的每个失效主候选重新调用全系统探测；Linux 在发现阶段读过的 desktop 文件在补路径时又枚举；rpm 在 256 个候选时至多启动 256 个子进程。这是调用路径/上界，不是已测耗时。
- 每轮发现、匹配、补路径传递同一个惰性快照；Windows 复用三棵注册表的原始/过滤后数据和快捷方式，Linux 复用 stem/Exec/解析后的 desktop 条目。目录按实际枚举数量截断至 2,000；自定义根、标准子目录、Node 自定义目录分别检查链接（Windows reparse point 包括 junction）。rpm 输出按实际文件名映射，丢弃不明确的多所有者版本；子进程按 5 秒、16 MiB 输出上限处理。
- 回归夹具覆盖十个失效候选、外部目录链接且保留正常候选、2,007 项截断、RPM 混合命中/丢失/冲突及子进程超时。尚未把源码或夹具视作测试通过；本机无 rpm、Windows 或 macOS 原生环境。

- Dot Linux，`cargo test --locked -p yezi-scanner --lib`：78 passed、0 failed、3 个仓库已有 ignored、0 filtered。matcher_eval 全量通过；10 个缺失应用一份 snapshot、256 个 RPM 路径单次调用构造与混合行解析、实际终止超时子进程、2,007 项截断、外部链接与正常候选并存全部通过。单独 Rust 超时夹具 1/1 (30 ms)；未声称 rpm 数据库真机、Windows junction 或 macOS 原生验证。

- 独立实施提交：`4ce7f99a`。

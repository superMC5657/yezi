# Issue 44 · `yezi-scanner` 共享 `ScanContext`、批处理 `rpm -qf` 与防 symlink 越界

Status: ready-for-agent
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

- [ ] 新增单测验证 10 个缺失路径应用共享 `ScanContext` 时底层快照仅构建 1 次（非 10 次）。
- [ ] 新增 `custom_paths` 安全单测：含指向外部目录的 symlink/junction 时不会遍历越界目录；目录含 >2,000 项时在上限处平稳截断不卡死。
- [ ] Linux `rpm -qf` 批处理解析逻辑与超时处理有单元测试覆盖。
- [ ] `cargo test --locked -p yezi-scanner --lib`（含 `matcher_eval_tests`）全绿。

## 边界与交付

保持 `yezi-scanner` 零 DB/HTTP/Tokio 依赖约束（`architecture_guards.rs:409-413`）及所有匹配打分评测基线不退化。

## Comments

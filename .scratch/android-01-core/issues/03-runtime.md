# Android 01-03 · 拆分启动、事件恢复与关闭

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-02](02-targets.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核启动、事件恢复与关闭。

## 交付

在 AppState、CoreRuntime、启动快照与事件流集中装配平台状态。保留公共目录、详情、收藏、缓存及信号，分离安装核对、扫描、插件和窗口写入。

## 验收

- [x] 隔离目录下完成离线查询、收藏写入、重开和退出。路径不可写时报错，不回退到桌面目录。
- [x] 模拟初始化失败、延迟任务、滞后事件及关闭。桌面快照字段和插件关闭顺序保持兼容。

## Comments

### 2027-01-01 · 通过

核心被测提交 `9af294745ce6c6d5e948ee81202ba45cd6714573`，Windows 10 x64 MSVC，rustc/Cargo 1.101.0。隔离环境同 01-01 的复测。执行 `cargo test --locked -p yezi-core`，398 通过、0 失败、7 忽略，含 363 个单元测试和 29 个架构测试。日志 `Z:\rust_workplace\yezi-01-logs\verify-test_--locked_-p_yezi-core.txt`。

- `runtime::private_tests` 三项均通过。用生产私有目录准备函数和共享初始化入口，在独立临时目录依次测试缺失、空、相对路径、普通文件占位及数据库无法打开，修复后重试成功。首次离线搜索 LocalSend、详情摘要、收藏幂等写入、关闭两次、删除缓存后重开并核对收藏。无默认目录回退。
- 同组测试用真实同步锁使清单请求保持待处理，关闭取消并拒绝新写入。广播溢出后补发信号，旧确认不能抹去新一代同步标记。`delayed_daily_sync_cannot_roll_back_manual_release_but_updates_other_repositories`、`recovery_resumes_after_cancel_without_losing_the_cut_or_reordering_frames`、`failed_snapshot_read_does_not_clear_updates_or_drop_live_frames` 均通过。
- 桌面 `grouped_projection_is_local_tri_state_and_preserves_unaffected_fields`、`lag_recovery_discards_only_covered_plugin_revisions` 和 `issue34_shutdown_cancels_reads_drains_real_sqlite_and_tracks_running_blocking_work` 通过。维持停止接收、关闭窗口写入、并行排空任务与关闭插件的顺序。移动端没有安装、插件及窗口装配，快照不输出对应字段。
- 上述运行证据来自 Windows，含桌面装配。Android 分支由 01-04 编译及最终链接验证。未在设备执行沙盒权限、进程回收或日志落盘测试，本步没有手机壳。

### 2027-01-01 · 复审通过

被测 `982a1651`、`14d56af6`，Windows 10 x64 MSVC，Rust/Cargo 1.101.0。按 01-01 隔离环境运行 `cargo test --locked -p yezi-core`，分别 399、400 通过，0 失败，7 忽略。见复审目录 `fix1-core.log`、`final-core.log`。

- 私有路径强制数据库打开失败返回错误。私有日志在数据库和目录就绪后绑定，由运行时持有。独立子进程验证数据库打开失败不先创建日志、日志文件被目录占用时报错、修复后能启动、退出释放后换路径重开，两份日志互不串写。桌面仍在打开数据库前按原策略挂载日志。
- `private_paths_reject_existing_directories_without_file_creation_rights` 在三个临时目录逐一用 icacls 禁止创建文件，实测 PermissionDenied 并检查错误中的目录种类与路径。逐个还原权限后启动、关闭通过。未修改任何真实用户目录权限。
- 同组 5 项均通过，含离线 LocalSend 查询、缓存丢失后重开与收藏持久化、延迟清单同步取消、滞后信号及过期确认。桌面安装历史维护仅在桌面编译，公共缓存维护保留。启动快照三态、取消后恢复、失败读与桌面排空回归通过。
- 以上为宿主运行。Android 测试仅交叉编译，沙盒、系统回收与设备日志未运行，本步没有移动壳。

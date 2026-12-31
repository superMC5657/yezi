# Android 07 验收记录

2027-01-01，Windows 10.0.19045 x64，`dev-android`。固定起点 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`。被测实现 `0a4b7c917e2b3181ff64707bb79b42d5c9f82e47`。两版调试壳在自有单 APK 上完成跨进程衔接。没有专用 ARM64 真机，真机验收受阻。

[宿主摘要和用例节选](host.txt) · [最终 APK 和 JVM 测试](build.txt) · [Tauri 和移动浏览器目视对照](browser/README.md) · [模拟器步骤、截图及回执](emulator/README.md)

## 调用路径

- Tauri 的 `InstalledView` 经 `commands.rs` 调用 `installer()` 与 `updates()`。GPUI 的 `views/installed` 经 `stores/app_store/{library,install}.rs` 进入同一组门面。两端共用 `installer_query`、`installer_uninstall`、`updates_check` 和 `updates_rules`。进入资产页面只读本地，主动操作才检查发布。两端继续使用桌面安装引擎。
- Android 的 `InstalledApps`、`useInstalls` 经 `apps/mobile/src-tauri/src/session/installs.rs` 调用 `yezi_core::services` 导出的契约与 CoreRuntime。核心持有受管包证据、活动会话、检查代次及操作目标。换仓复核与选包复用 04 的项目映射、单包规则和选择凭据。05 按尝试隔离文件，06 按系统会话核对结果。查询受限、失败、取消均不删除上次确认的安装证据。
- 原有更新批次与有界并发的发布请求在 `yezi-catalog` 复用。冻结和跳过规则在 `yezi-model`，设备候选判断在 `yezi-assets`。检查只获取发布信息，不传包名、签名或本地版本清单。受管记录和更新结果在本机 SQLite 的 `apk_inventory`。未确认的发布提示不能授权覆盖安装。

## 复验命令及结果

使用独立 APPDATA、LOCALAPPDATA、TEMP 和 TMP，外部配置隔离，Cargo 和 pnpm 使用本地缓存。Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Python 3.13.0。以下统计按命令分别计数，补跑不重复合入工作区总数。

| 命令 | 结果 |
|---|---|
| `cargo test --locked --offline --workspace --no-fail-fast` | 2,911 通过，0 失败，59 默认忽略。核心 417、架构守卫 29、移动壳 20、Tauri 库 35、GPUI 主程序 712。含桌面事件积压恢复、来源复核、更新检查及规则 |
| `cargo test --locked --offline -p yezi-core --lib -- apk_download::updates:: updates_check:: updates_rules::` | 39 通过，分别为 8、25、6 |
| `cargo test --locked --offline -p yezi-mobile -p yezi-core --lib -- session::installs apk_download::` | 5 和 26 通过，1 个私有 HTTPS 用例单独补跑 |
| `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings`、`cargo build --locked --offline -p yezi-tauri -p yezi-gpui` | 均通过，桌面默认特性 |
| `pnpm --dir apps/mobile check`、`pnpm --dir apps/tauri check` | 移动 123 通过。Tauri 2,591 通过、1 跳过，含 InstalledView、IPC 命名、布局及角标 |
| `python -B apps/mobile/tests/https_download.py`、`python -B scripts/test-offline-https-manual-archive.py`、`python -B scripts/test-release-corpus.py` | 隔离 TLS 两项与固定语料 4 项通过 |
| `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build` | 未见 yezi-plugins、yezi-desktop、yezi-scanner、GPUI、rfd、openssl-sys |

另将 `tests/fixtures/split_release.json` 包成单元素数组放在独立 `YEZI_052_FIXTURE_DIR/catalog.json`，直接运行同次工作区测试生成的三个可执行文件。核心过滤 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart`、Tauri 过滤 `split_draft_keeps_the_same_release_repo_in_both_issue_paths`、GPUI 过滤 `split_confirm_displayed_release --ignored`，各 1 项通过。

## Android 构建

Tauri CLI 2.11.4，Tauri 2.13.0，OpenJDK 24.0.2，Gradle 8.14.3，AGP 8.13.2，Kotlin 2.3.10，SDK 与 Build Tools 36.0.0，NDK 29.0.14206865。按[移动壳指南](../../../docs/guides/android-shell.md)在 apps/mobile 串行构建。每次先保存对应 APK，再执行该次检查。

- `pnpm exec tauri android build --debug --apk --target x86_64` 与 `--target aarch64`。安装版设 `ORG_GRADLE_PROJECT_yeziInstall=true`，浏览版设为 false 再构建 x86_64。用 `python tests/check_apk.py <apk> <x86_64 或 arm64-v8a>`，浏览版追加 `--browse`。执行 `apksigner.bat verify --verbose <apk>` 和 `zipalign -c -P 16 4 <apk>`。三份原样包全部通过，均不含回放证书、地址和测试包标记。
- 安装版两个 ABI 各有 43 个显式查询包名、一个私有回执接收器、安装及请求卸载权限。浏览版没有这些声明。三份原样包均无 QUERY_ALL_PACKAGES。浏览版调用安装快照得到 disabled，管理命令也检查构建能力。
- 在 `src-tauri/gen/android` 执行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks`。写入与系统回调 9 项、可见性与包身份 4 项全部通过。另以 `-PyeziInstall=false` 运行浏览版同一组 JVM 测试通过。

## 失败、修正与边界

- 初测 06 的旧请求被挡下但返回 unlinked，预期 already_started。核心在判断升级前核对前序安装标识，保留数据库事务内的防重约束，原测试和新增回归通过。一次新测试缺少类型路径、一次格式检查提示换行，修正后均通过。桌面专项初次把 LOCALAPPDATA 设在临时目录内触发路径保护，改用独立的非临时位置复验通过。
- GPUI 测试日志含测试资源未找到的输出，Tauri 部分测试有 React act 提示，Demo 有分块体积提示。Gradle 有弃用和 JDK 原生访问提示，均未造成最终失败。回放夹具和设备操作中断见[模拟器记录](emulator/README.md)。
- 未执行真实对外提交、线上账号请求、真实项目 APK 安装、发布或推送。没有执行与本阶段无关的其他默认忽略测试。ARM64 只验证了构建、签名和静态检查。未实跑 API 24–25、厂商定制系统或签名轮换设备。当前只接受相同的签名证书集合，轮换无法证实兼容时停止。06 既有回执缺少 Release ID 时以已知标签比对，相同标签不会单独证明有更新。

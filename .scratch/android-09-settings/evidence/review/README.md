# Android 09 · 两轮复验

2027-01-01，Windows 10 19045 x64，本地 dev-android。固定基线 `6f2ce716428078e9064660c02d4ecf15bd1747b7`，开发交付 `abf2e30b99730236c401e5b882f4fcaef20d2d7a`，第一轮 `77a45c7189d37cd48c7990f683f16af86358f4d7`，第二轮 `f5d4f6e17a5975faf10ee7f74eacedbb77232510`。每轮在基线执行 `git rev-parse`、`git diff --merge-base`、`git log <基线>..HEAD --oneline`、`git ls-files --others --exclude-standard`。第一轮 3 个提交、99 文件，第二轮 4 个提交、101 文件，均无未跟踪文件。两轮分别运行独立的标准和规格评审。末轮修复后只做验证。

## Standards

| 轮次 | 标准与判断项 | 处理及测试 |
| --- | --- | --- |
| R1 | ADR-0007/0041，目录提交后等本地库导致通知丢失。仅文档检查误清全源日期。ADR-0044，联网复用文档回执 | 核心先通知已提交目录，独立补查本地库。保留全源周期、分离回执。测阻塞发布请求、同日不重复请求、离线任务期间重新加载并联网 |
| R1 | ADR-0041、0025，旧网额度重开恢复，原生观察注册失败不可重试，缺少代理变化摘要 | Android 按会话展示配额，首个路由也退休旧观测。注册成功才记为完成，复用脱敏日志。测延迟队列、重开及失败和超时后并发重试 |
| R1 | ADR-0040，宽屏设置列超宽 | 复用桌面 settings-view。读取配置断言宽度、居中和窄屏可达性 |
| R1 | 判断项为 SessionState 重复、来源字符串判断及固定官方源提示、选包失效文案重复 | 共用类型、来源判断和动态文案。由核心投影官方、自定义、关闭三态，不传主源地址 |
| R2 | ADR-0025，复用存活的旧客户端时请求与配额代次不一致。ADR-0044，pagehide 未解除监听。计数指南，额外源数量与草稿不一致 | 请求及重试从同一路由取池与代次。页面离开即解绑，返回只重新订阅一次。角标按当前行数。覆盖存活旧代理、503 重试、隐藏期间零 IPC、增删和取消 |
| R2 | 判断项为双语字典映射和延迟阈值重复 | 共享字典投影与一次速度判断。语言与测速用例覆盖 |

## Spec

| 轮次 | 工单与发现 | 处理及测试 |
| --- | --- | --- |
| R1 | 01 导入回读遇到单键写入，其他键未更新 | 外观快照因写入失效时补读。挂起导入回读，分别让主题写入成功和失败，核对语言、字号与确认值 |
| R1 | 02 旧网配额跨重启恢复，网络观察失败不再注册 | 旧基线不可归属当前网络时显示未知。新观测恢复显示，桌面持久化不变。观察任务保持单实例 |
| R1 | 03 慢源取消整批，离线保存中重连漏同步 | 在 15 秒壳守卫内给来源分配 13 秒取源预算，至多并行 3 个，按原顺序合并。补查独立于提交。按最新联网状态和来源修订号决定是否补同步。测两个停滞源和三个成功文档、保存前后重连回执 |
| R2 | 03 排队后来源改变可能重复同步，重连中再次断网丢文档请求，混合草稿提交失败丢临时选择 | 核心校验调度时的来源修订号。再次离线时仅补本地文档。回滚释放持久授权并保留临时选择，正式删除时清除。测过期调度零请求、旧重连成功及失败、改正草稿后免重选 |

两轮未发现越界功能。两个轴分别计数。标准 10 + 5，其中 5 条为判断项。规格 5 + 3。设备另发现 API 24 动态跟随失效，浏览器另发现大缩放时镜像地址可见区过短。

## 复跑环境与入口

Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、OpenJDK 24.0.2、Gradle 8.14.3、Kotlin 2.3.10、NDK 29.0.14206865、Build Tools 36.0.0、adb 37、Emulator 36.4.9、Python 3.13.0、Chromium 141.0.7390.37。参见[移动构建指南](../../../../docs/guides/android-shell.md)。大文件、原始日志及完整截图留在本机 `C:\Yezi09Review`。宿主 Cargo 进程单独指定 APPDATA、LOCALAPPDATA、TEMP、TMP 为该目录下的同名子目录，离线，编译和测试各 6 线程。

复核 [Tauri 注册表](../../../../apps/tauri/src-tauri/src/lib.rs) 与 [commands](../../../../apps/tauri/src-tauri/src/commands.rs)，对照 [GPUI 外观](../../../../apps/gpui/src/views/settings/appearance.rs)、[网络](../../../../apps/gpui/src/views/settings/network_account.rs)、[清单](../../../../apps/gpui/src/views/settings/network_account/catalog_sources.rs) 和 AppStore 启动令牌。两端共用 [settings、network、catalog 门面](../../../../crates/yezi-core/src/services/facades.rs)。Android 只提供受限编辑，原生提供系统主题、代理和文档读取。未增加叶子插件或桌面专属入口。`git diff --exit-code <基线> HEAD -- apps/tauri apps/gpui config scripts Cargo.lock pnpm-lock.yaml .github` 返回 0。

## 浏览器与界面

- `pnpm --dir apps/mobile check` 第一轮 166/166，第二轮 [170/170](mobile.txt)。`pnpm --dir apps/tauri exec vitest run SettingsView settingsStore src/styles/layout.test.ts countDisplay ipcArgsNaming noDirectInvoke` 两次均 184/184。有 React act 提示。
- 指定 DEMO_OUT_DIR 后运行 `pnpm --dir apps/tauri build:demo`，另运行 `pnpm --dir apps/mobile build`。第二轮取 dist 副本，在根目录运行 `python -B apps/mobile/tests/render.py <demo> <输出> --settings`，再分别改为无场景、`--apk`、`--downloads`、`--installs`、`--updates`。六组共 74 张，全部退出 0。只使用构建文件和固定响应，启动失败为注入场景。保留设置组 14 张。
- 对照 Tauri [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)，移动[设置](browser/mobile-settings-light.png)和[配额](browser/mobile-quotas-dark.png)保留标题、无框分组、内缩分隔线、图标和卡片层级。[选项弹窗](browser/mobile-theme.png)系统返回恢复触发焦点。挂起[确认后同步](browser/mobile-sources-confirm.png)，测速、保存镜像、切语言与主题，再切页返回查看[英语结果](browser/mobile-network-en.png)。
- [横向宽屏](browser/mobile-settings-tablet.png) 1280×800 设置列按配置居中。舒适字号和 150% 下，[320×644](browser/mobile-narrow.png) 的[镜像动作换行](browser/mobile-narrow-network.png)，地址过长仍会省略，聚焦输入框可滚动编辑。[667×320 弹窗](browser/mobile-wide-dialog.png)内可滚动，重载后[主题和缩放](browser/mobile-wide.png)保留。[我的](browser/mobile-mine-en.png)与[发现](browser/mobile-discover-en.png)同步为英文深色。浏览器不证明 Android 原生操作。

## 隔离设备与应用身份

从 C 盘开发期 Yezi09 和 Yezi09Min AVD 复制到本轮独立目录，核对设备名、包名和摘要，仅用 x86_64 一次性覆盖层。参数 `-read-only -no-window -no-snapshot -no-audio -no-metrics -gpu swiftshader -cores 2 -dns-server 127.0.0.1`。两台均确认飞行模式 1、Active default network: none。用 `adb -s <串号> shell input` 操作，用 `adb -s <串号> exec-out screencap -p` 留图。Home 后执行 `am kill --user 0 com.yezi.mobile.debug`，核实 pidof 为空后重新启动。没有在日常设备上安装或更改配置。

- **API 24**，emulator-5582，Android 7.0，1080×1920 / 420 dpi，WebView 113.0.5672.136。恢复时原测试 SDK 缺失，单独取回同版 [Android 官方镜像](https://dl.google.com/android/repository/sys-img/android/x86_64-24_r08.zip)，419261998 字节，SHA-1 与 SDK 清单 `f6559e1949a5879f31a9662f4f0e50ad60181684` 一致。应用内测试始终离线。
- 开发包 09-clean.apk 摘要与[开发记录](../README.md)一致。API 24 在选择跟随系统时，系统 0x11 变为 0x21 后[画布仍浅色](device/24-before.png)，PID 2519 → 2831 后才变暗。反向也失败。77a45c71 在 PID 3125 下[跟随深色](device/24-r1-night.png)，切回浅色也生效。原生通过 Activity 当前配置决定系统主题，WebView 只接收生效结果。该镜像使用 `service call uimode 4 i32 2` 和 `service call uimode 4 i32 1` 并核对 dumpsys uimode。命令只适用于本测试镜像。
- **API 36**，emulator-5590，Android 16，1080×2400 / 420 dpi，WebView 133.0.6943.137。恢复后重启只读副本，核实旧测试包 SHA-256 与 [03](../../../android-03-catalog/evidence/README.md) 相同后移除。安装 [77a45c71](77a45c71-apk.txt)，设备 base.apk SHA-256 与输入一致。推入一条沿用开发夹具的 Android 清单 Review09.json（fixture/yezi09，无包名映射）。在系统下载目录选择它并[确认风险](device/36-r1-confirm.png)，[离线同步](device/36-r1-sync.png)得到 434 项。替换为非法 JSON，[重新同步报错](device/36-r1-broken.png)，回收 PID 2127 → 2538 后[断网搜索命中](device/36-r1-offline-search.png)，只读 SQLite 计数仍为 434。随后还原文件。
- 系统代理只连接两个监听 127.0.0.1 的固定 502 响应器。通过 `adb reverse` 映射 65532 → 48532、65531 → 48531。模拟器 `settings put global http_proxy` 依次设置 127.0.0.1:65532、127.0.0.1:65531 和 :0。每次使用空镜像输入测速。只计明确的 github.com:443 CONNECT，不向上游转发。首次两个端口各收到两次连接。

## 最终包与回归

`f5d4f6e1`，两次构建均先在原生工程执行 `./gradlew.bat --offline :app:clean`，再在根运行 `pnpm --dir apps/mobile exec tauri android build --debug --apk --target aarch64 x86_64`。仅本地调试包 com.yezi.mobile.debug 0.4.3 #4003。使用 `python -B apps/mobile/tests/check_apk.py <apk> arm64-v8a x86_64` 和 Build Tools 36.0.0 的 `apksigner.bat verify --verbose <apk>` 核对。最终 [187785958 字节双 ABI 包](f5d4f6e1-apk.txt) SHA-256 为 `0c05170e6a997bd709248cce79a40c9f0084d8c3b7a4daaeb2410d47d4040267`。两台设备安装后核对 base.apk 摘要一致。v2 通过，30 个主窗口命令、43 个具名包、5 项权限、1 个私有接收器。Gradle 有弃用和 JDK 原生访问提示。两台只读实例均已关闭，结束时 adb devices -l 为空。

- API 24 仅移除已核实的旧调试包后重新安装。复跑脚本位于本机 `C:\Yezi09Review\min`。执行 `python -B replay.py f5d4f6e1 C:\Yezi09Review\f5d4f6e1.apk`、`python -B live.py f5d4f6e1`、`python -B colorcheck.py f5d4f6e1` 均退出 0。PID 3677 → 3828 后跟随系统，3828 → 4275 后恢复[英文深色](device/24-restored-settings.png)。[下载任务](device/24-downloads.png)、[离线 LocalSend 详情返回](device/24-back-search.png)保留语言和搜索条件。同一 PID 4275 下[手动深色](device/24-manual-day.png)不随系统切换。切换为跟随后依次[浅色](device/24-follow-day.png)、[深色](device/24-follow-night.png)、[浅色](device/24-follow-back-day.png)，画布 (4,218) 和状态栏 (539,26) 在 22 张截图的 44 个采样点均为预期的 #fafafa 或 #0f0f0f。
- API 36 用 `adb install -r` 覆盖第一轮调试包。[端口一](device/36-final-proxy1.png)、[端口二](device/36-final-proxy2.png)、[撤销](device/36-final-proxyoff.png)均在同一进程。[固定响应记录](proxy.txt)前 4 行为 77a45c71，第 5–8 行为最终包，other 不归因。两条 reverse 均已移除。仅查测试包 UID 10152 的 1092 行 logcat，镜像测试域名出现 3 次，Authorization、Bearer、user:pass、token=、content URI、FATAL EXCEPTION、Fatal signal 模式命中均为 0。
- 从[系统选择器](device/36-b-picker.png)新增 B.json，使用第一份夹具的另一条独立标识 fixture/review09。再新增无主机的 https:// 行并确认。得到[保存失败](device/36-b-error.png)，草稿保留 3 行。仅移除无效行，再次确认，无需重选文档，[离线同步成功](device/36-b-saved.png)，角标 2，SQLite 计数 435。将 B.json 移为 B.moved 再同步，[第 2 个来源不可用](device/36-final-missing.png)，仍显示 435 项。
- 保存 mirror.example 后[离线测速失败](device/36-final-mirror.png)。系统字号 1.4、缩放 150% 下使用[横屏](device/36-final-wide.png)和[滚动弹窗](device/36-final-wide-choice2.png)切换[深色](device/36-final-wide-dark.png)。恢复竖屏并触发文档刷新，回收 PID 2921 → 3565，再开[恢复网络组及镜像](device/36-final-anchor.png)。[离线搜索 Review09](device/36-final-search.png)仍命中 1 项。

| 验证命令 | 实际结果 |
| --- | --- |
| `cargo fmt --all -- --check` 与 `cargo clippy --locked --offline --workspace --all-targets -- -D warnings` | 均退出 0 |
| `cargo test --locked --offline --workspace -- --skip test_proxy_ping` | 编译期间完成最后几项测试代码，提交后完整复跑。两次均 2940 通过，0 失败，59 默认忽略，1 过滤。最终含核心 434、架构守卫 29、移动宿主 27、GPUI 主测试 712、Tauri 库 35，[节选](rust.txt) |
| `cargo test --locked --offline -p yezi-core -p yezi-net -p yezi-mobile -p yezi-catalog --lib -- services::catalog_sync proxy:: session:: mirror:: signals::request_auth android_system_proxy checksum_manifest_fetched_from_original_url catalog_ttl_never --skip test_proxy_ping` | 103/103，目录库 2、核心 38、移动会话 25、网络 38。含登录、API、校验文件、非 GitHub、304、写库失败、过期令牌、详情 TTL 和资产页手动刷新 |
| 原生工程 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` | 18/18，文档 3、网络 1、传输 10、包可见性 4 |
| `python -B apps/mobile/tests/test_check_apk.py` | 7/7 |

## 限制与交接

- 无获准 ARM64 真机。两架构编译链接通过，只有 x86_64 模拟器安装和运行。Android 7.0 原厂 WebView 52 限制沿用 08，未复测，设备使用已验证的 113。
- 未实测 TalkBack 语音、蜂窝网络与 Wi-Fi 漫游、实际账号更换、完整导入、真实在线第三方清单、系统撤销持久授权或真实内存压力。以固定身份、导入事件、受控回环、临时授权与文件移走验证相应边界。后续在账号与导入入口实际接入时复测打开的设置、配额、迟到请求及重启恢复。
- 禁止公网测速，本轮过滤 test_proxy_ping。未运行 Linux/macOS、远程 CI 或正式签名分发。未操作真实项目或用户数据，未推送。沿用 [08 发布阻塞](../../../android-08-release/evidence/decision.md)，止于 09。

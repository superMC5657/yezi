# 09A · 移动平台契约与回归

本地 dev-android，开发前基线 `4e49d3cdb2792dacbb3608b300fb54d52fd52069`，产品 `12039b9d4c5a280038bc1d83b4f93c880c93bfed`。基线与本地 09 末轮产品 `e0a0fac5` 的 apps/mobile、assets/data、crates 无差异。09 复验记录里的历史 SHA 在当前历史中不可直接解析，故从指定基线重新打包和采图。证据截止 09A，未执行正式 Review。

## 契约与边界

- [Tauri](../../../apps/tauri/src-tauri/src/commands.rs) 的目录搜索、详情、收藏、偏好与同步和 [GPUI](../../../apps/gpui/src/main.rs) 的启动与 AppStore 各自经 [CoreRuntime 门面](../../../crates/yezi-core/src/services/facades.rs) 进入同一目录、详情、社交、设置与网络服务。保留桌面 IPC 与预览通道。09A 只增加严格私有启动与受控安装预览所需的共享能力。桌面普通启动沿用目录迁移，宿主移动测试显式复用移动私有路径检查，避免回退桌面目录或内存数据库。
- [移动入口](../../../apps/mobile/src-tauri/src/lib.rs) 的注册表与 build.rs 共用的 30 个命令不分渠道。Tauri 目录解析在壳中，数据 files/yezi，日志 files/yezi/logs，缓存 cache/yezi。通用 Session 持有核心与事件流，WebView 只拥有当前文档监听。入口注入平台及只读支持，Android 仍由 BuildConfig.YEZI_INSTALL 和系统版本决定。Android 7.0–7.1 显示全局方式，API 26 起显示来源方式，均须在确认之后读取授权。
- [平台投影](../../../apps/mobile/src-tauri/src/session/platform.rs) 来自启动快照，读取安装支持出错时保留目录、设备、选包与下载。只将用户选择传给发现页。预览与首页按运行平台，通用详情走 browse_detail，Android 即使读设备失败也沿用 browse_android_detail。能力不是执行凭证。原生入口复用系统主题、ConnectivityManager、系统文档、PackageManager、PackageInstaller 和既有 Kotlin 私有桥，无新增手写桥方法。系统代理重试通过 network_settings 的可选 recheck 请求，复用原通道。
- [安装命令](../../../apps/mobile/src-tauri/src/session/installs.rs) 独立复查查询、安装、卸载支持。一次性预览取核心生成的临时 ID，壳内保留原绑定，确认、重复、撤权和失效分别处理。首查和设备读取后的复核均通过才交给核心重新校验业务约束。原生创建、暂存和提交仍检查授权。拒绝路径不创建会话，不写成功状态。浏览版仅注册同一组受限命令，直接调用会拒绝，读取安装快照仅返回 disabled，保留私有回执与既有记录。
- 测试 APK 与固定响应回放详情见[设备矩阵](device.md)。[截图对照](visual.md)和[设备截图](screens.md)仅列本地相对路径与 SHA-256，PNG 由现场忽略规则保留在仓库工作目录，未入库。

## 宿主与替身

2027-01-01，Windows x64 MSVC，Rust 1.101.0，Node 24.14.0，pnpm 10.33.0，Tauri CLI 2.11.4，Python 3.13，Chromium 141.0.7390.37。构建、测试目录、APPDATA、LOCALAPPDATA、TEMP、TMP、AVD 和调试签名均采用 C:/Yezi09A 下的本轮数据。宿主 Cargo 离线，测试并发 6。详见[测试节选](tests.txt)。

| 范围 | 执行与结果 |
| --- | --- |
| 移动宿主 | `cargo test --locked -p yezi-mobile --lib` 37 通过。定向安装 11、设置 6 包含在内。三场景各自独立目录。临时源写入 fixture/droid、fixture/fruit、fixture/both，Android 两版与模拟 iOS 分别校验启动投影、首页、显式筛选含空选、离线详情、收藏和重启。通用路径若轮询 Android 替身即失败，直接下载、安装与管理也受限 |
| 故障与竞态 | 同时打开仅一核心，阻塞路径超时、各目录被文件占用、退出后迟到读、事件滞后与重新订阅。安装替身分别返回未探测、拒绝、读取失败、查询为空、查询可用但卸载不可用。撤权和复核失败均只见 installEnabled、installPermission 两次授权读，重放旧票据零调用，重新确认后允许。另测旧关联、旧查询、旧授权及来源修订号晚到 |
| React | `pnpm --dir apps/mobile check` 类型检查与 195 项通过。三场景同名目录，覆盖无桥冷启动、设置、详情迟到、能力重读、旧路由、筛选重置与返回、页面解绑与重建、授权返回不提交。测试替身只证明契约 |
| 核心 | `cargo test --locked -p yezi-core --lib` 435 通过、5 忽略，含安装定向 20。架构守卫 `cargo test --locked -p yezi-core --test architecture_guards` 29 通过，含间接桌面依赖负例。第一次编译和依赖声明变更重叠导致 tempfile 未解析，修正后重跑通过。移动夹具闭包首次编译少 move，纠正后重跑通过 |
| ARM64 | `cargo run --locked -p yezi-core --example android_core_smoke -- C:/Yezi09A/smoke` 在 Windows 离线启动命中 LocalSend。另设 CARGO_TARGET_DIR=C:/Yezi09A/arm 执行 `python -B scripts/check-android-core.py`，正常与隔离配置、测试目标检查和 API 24 共享核心链接通过。ELF64 AArch64，动态库仅 libc、libdl、libm。未执行 ARM64 二进制 |
| 桌面 | `cargo test --locked -p yezi-tauri -p yezi-gpui -- --skip test_proxy_ping` 两次通过。Tauri stable 45、4 忽略，GPUI preview 716、11 忽略，实际过滤数均 0。Tauri mock WebView 的 desktop_ipc_keeps_startup_search_scan_cancellation_and_plugin_switches 和 GPUI 的 desktop_startup_restores_cancellable_download_and_searches_and_scans_offline 各自走真实门面，另验持久化、取消、终态与事件滞后。GPUI 测试日志出现图标资源警告，未导致断言失败。与 01-05 记录的默认计数相同，未重新执行历史提交全套测试 |
| 桌面扩展验证 | 从上述测试程序单独运行 `fixed_plugin_packages --ignored --nocapture --test-threads=1`，Tauri 与 GPUI 各通过 1 项。YEZI_TEST_BUN_EXE 使用 config/yezi.toml 校验一致的 1.5.0，YEZI_TEST_PACKAGES 内 a.zip 与 b.zip 从 tests/fixtures/plugins/valid.json 派生，id 为 fixture.a 和 fixture.b，命令仅回显，动态选项 route 固定返回 text、markdown。分别复用 PID 21936 和 44720，退出后停止。核心同配置 `services::plugins::tests::managed:: --ignored --nocapture --test-threads=1` 3 通过。独立计数 |
| 桌面前端 | `pnpm --dir apps/tauri exec vitest run SettingsView settingsStore src/styles/layout.test.ts countDisplay ipcArgsNaming noDirectInvoke` 184 通过。根 Cargo.toml、两壳、共享配置、锁文件、脚本及 CI 对基线无差异 |
| 质量 | `cargo fmt --all -- --check`、`cargo clippy --locked --offline -p yezi-mobile --tests -- -D warnings`、`python -B apps/mobile/tests/test_check_apk.py` 8 项通过。检查器拒绝隐藏的第二个注册表、重复命令以及前端白名单偏差 |

## 固定响应界面回放

给 DEMO_OUT_DIR 指定独立目录，执行 `pnpm --dir apps/tauri build:demo`，对两份提交分别执行 `pnpm --dir apps/mobile build` 并为 MOBILE_OUT_DIR 指定对应 dist。运行 `python -B apps/mobile/tests/render.py <demo> <截图目录> [场景]`。场景为无参数、--apk、--downloads、--installs、--updates、--settings。旧版使用基线 render.py，长名称用产品脚本 --installs，设置用产品脚本 --settings-09。六组各自只读本地文件与替身。每版 81 张，含各场景桌面浅深色。对照同一份种子前 20 个 Android 项目，以 LocalSend 为首，安装和管理使用自有样例。两轮同名图尺寸一致。

1. [浅色首页](after/base/mobile-light.png) 与[原图](before/base/mobile-light.png)在 390×844 下保留主推，缩减装饰并去掉逐行边框，多露出最近更新条目。深色发现按需展开搜索，返回恢复结果和条件。详情及多候选、设备未知、换仓看 apk 组。
2. downloads 组覆盖进度、取消、核验失败、未校验及成功。installs 组覆盖确认、来源说明、风险、取消、迟到与待核对，320×568 放大 1.4 倍的长名称分上下两图，字段可滚读。updates 组打开管理、解除关联和系统卸载的不同确认入口。截图只验证呈现。
3. settings 组 390×844 中文浅色从正常状态进入主题、代理与清单，切换系统深色，挂起来源保存后同步，模拟未配置、已启用和无法解析。进入镜像编辑，测速、保存，再切英文退出和重载，核对网络锚点与保存值。320×644 中英文舒适字号和 150% 缩放可分行，输入框长地址需要横向编辑，退出可读完整值。横屏 667×320 可滚动，宽屏 1280×800 居中。失败提示、重读与重选保留，无文档能力仍能编辑远程源。

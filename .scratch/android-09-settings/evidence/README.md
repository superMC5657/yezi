# Android 09 · 设置中心验收

2027-01-01，本地 `dev-android`。基线 `6f2ce716428078e9064660c02d4ecf15bd1747b7`，产品与测试 `538bc337010b27a52d0918e3e15af29b7a166e76`，网络组定位修正 `bd7b1f68d1c1585521a58390cc4e55459143b34c`。两提交间仅 SettingsPage、NetworkSettings 和 language.test.tsx 三个前端文件有差异。下文未单列的 UI 和设备结果取最后一份。分组只显示外观、网络。未接入账号、备份、客户端更新、插件或桌面专用功能。

## 路径与边界

- Tauri [外观](../../../apps/tauri/src/views/SettingsView/sections/AppearanceSection.tsx)、[网络](../../../apps/tauri/src/views/SettingsView/sections/NetworkDataSection.tsx) 经 [commands.rs](../../../apps/tauri/src-tauri/src/commands.rs)，GPUI [外观](../../../apps/gpui/src/views/settings/appearance.rs)、[网络和清单](../../../apps/gpui/src/views/settings/network_account.rs) 经 AppStore 和 [CoreRuntime 门面](../../../crates/yezi-core/src/services/facades.rs)。两端均由 settings 管理偏好，network 管理镜像和配额，catalog 管理清单。Android 的 [会话](../../../apps/mobile/src-tauri/src/session.rs) 复用启动快照和事件流，不注册任意读写配置、文件路径或网络请求。
- 核心按 ADR-0034 合并项目配置与编译锁。外观四键来自 SQLite 受管设置表，默认值、有效选项和受限写入同源。只投影外观选项，手机位置为独立的 `ui.mobile.settings_anchor`。详情时效使用核心配置，界面没有 TTL 或通用清缓存按钮。导入完成信号以固定事件验证，完整导入属于 20。
- 下载镜像仅改 `active_mirror`。系统代理、网络标识由 Kotlin 观察，变更淘汰旧池和迟到额度，PAC 或不可解析状态提示直连。官方清单沿用 ADR-0025 的独立回退。只有系统文档选择器授权的内容进入本地读取流程，16 MiB 上限，URI 留在 Android。核心按源校验、事务写入与合并本地覆盖。刷新回执绑定来源修订号，成功读取本地目录后才确认对应启动令牌。

## 工具链与复跑

Windows 10 19045 x64，Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、Python 3.13.0、Chromium 141.0.7390.37、OpenJDK 24.0.2、Kotlin 2.3.10、Gradle 8.14.3、NDK 29.0.14206865、Build Tools 36.0.0、adb 37。按[构建指南](../../../docs/guides/android-shell.md)设置路径。日志与 APK 留在本机 `C:\Yezi09\main`，下列命令默认在仓库根执行。宿主测试单独设 APPDATA、LOCALAPPDATA、TEMP、TMP 为日志目录中的同名隔离目录，Rust 离线，6 个构建任务和测试线程。Android 每次只构建一个工程。

| 对象与命令 | 结果 |
| --- | --- |
| 538bc337 · `cargo test --locked --offline --workspace -- --skip test_proxy_ping` | [节选](rust.txt)，2930 通过，0 失败，59 默认忽略，1 主动过滤。含核心单测 429、架构守卫 29、移动宿主 24、Tauri 45、GPUI 716。过滤项直接访问公网，代理另以本地响应实测 |
| 538bc337 · `cargo fmt --all -- --check`、`cargo clippy --locked --offline --workspace --all-targets -- -D warnings` | 均退出 0。两个桌面工程、脚本、配置、工作流及锁文件对基线无差异 |
| bd7b1f68 · `pnpm --dir apps/mobile check` 和 `pnpm --dir apps/mobile build` | [157/157](mobile.txt)，含外观 5、语言 5、网络 8、清单 6、启动 13。构建通过 |
| bd7b1f68 · `pnpm --dir apps/tauri exec vitest run SettingsView settingsStore src/styles/layout.test.ts countDisplay ipcArgsNaming noDirectInvoke` | 命中 6 个文件，184/184。含设置页 31、布局 110、计数 4、IPC 命名 18、调用边界 7、历史行 14 |
| bd7b1f68 · 在 apps/mobile/src-tauri/gen/android 下运行 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` | 安装配置 17/17，含网络状态 1、文档 2。保留 JDK 原生访问和生成代码弃用警告 |
| bd7b1f68 · `python -B apps/mobile/tests/test_check_apk.py` | 7/7。见[最终 APK 检查和验签](apk.txt) |

`pnpm --dir apps/mobile exec tauri android build --debug --apk --target aarch64 x86_64`，`python -B apps/mobile/tests/check_apk.py <apk> arm64-v8a x86_64`，`apksigner.bat verify --verbose <apk>`。两架构均已编译和链接，主窗口 30 条授权、43 个具名包、5 条权限和 1 个私有回调。调试包 `com.yezi.mobile.debug` 0.4.3 #4003，v2 验签通过。仅本地测试。

| 测试文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| 基线加开发中源码 · 09-debug.apk，单 x86_64，未固定中间提交 | 95234609 | `0cba3e4dac581bf6137dc91c3c24fca1d8d0e52280ff688896ba5e613d1ddfe5` |
| 538bc337 · 09-dual.apk | 186852582 | `f0f4c4a207ed0a4ad1a3de4a059f0a44c89f673c49a925753469c185f849e8fc` |
| bd7b1f68 · 09-clean.apk | 186852582 | `21101c62b9050912511926e9abb37e58edd78187ca16b225dfa83ff7872f2074` |

最终提交首次增量包 277429373 字节，检查通过但体积异常。在原生工程执行 `./gradlew.bat --offline :app:clean`，再用上述命令重建。两台最终安装均以 `pm path` 定位 base.apk，API 36 用 `sha256sum`，API 24 缺该命令，改用 `adb exec-out cat` 和 Get-FileHash。两轮双 ABI 摘要分别与表中对应文件一致。

## 浏览器实测

`DEMO_OUT_DIR=C:\Yezi09\main\demo`，`pnpm --dir apps/tauri build:demo`，`python -B apps/mobile/tests/render.py <demo> <输出> --settings`。Playwright 拦截所有出站资源，移动端使用固定 IPC。未加场景参数和 `--apk`、`--downloads`、`--installs`、`--updates` 也分别通过。六组共 72 张，留存设置组 12 张。首次 PowerShell 把单个参数按字符展开，重新按字符串数组执行并核对各组文件名。

对照 [Tauri 浅色](browser/tauri-light.png)和[深色](browser/tauri-dark.png)，手机[设置](browser/mobile-settings-light.png)、[选择](browser/mobile-theme.png)和[配额](browser/mobile-quotas-dark.png)延续分组外标题、无框卡片、内缩分隔线、单色图标和当前值。操作区为触控加高，选项用可滚动的共享弹窗。展开[风险确认](browser/mobile-sources-confirm.png)，挂起同步，测速、保存镜像、改主题与语言，返回我的再进入，才放行[英文结果](browser/mobile-network-en.png)。确认选项返回和页面返回各恢复原控件焦点。

英语、舒适字号、150% 下检查 [320×644](browser/mobile-narrow.png)、[667×320 弹窗](browser/mobile-wide-dialog.png)和[重载](browser/mobile-wide.png)。控件换行，竖向滚动可达，点击暗黑后全局应用到[我的](browser/mobile-mine-en.png)、[发现](browser/mobile-discover-en.png)。首次几何断言把视口矩形与未缩放的滚动高度混算，改用同一单位复测。旧安装确认页在窄屏大字时曾挤掉证书值，已调整换行和弹层内距。最初误用不存在的翻译键、核心覆盖夹具缺主页均已修复并回归。

## 模拟器实测

初始与结束 `adb devices -l` 均无设备。只复制 08 的 Yezi03 和 Yezi08minFinal 到独立 C 盘 AVD，分别启动 Yezi09、Yezi09Min，Emulator 36.4.9、WHPX，`-read-only -no-window -no-snapshot -no-audio -no-metrics -gpu swiftshader -cores 2 -dns-server 127.0.0.1`。首次缺系统镜像，改用上阶段的 .dev/avd/sdk 与 C:\Yezi08-API24\sdk。均核对 AVD 名称、飞行模式 1、无默认网络。触控用 `adb shell input`，截图用 `adb exec-out screencap -p`。应用只操作测试覆盖层。初次 `adb install`，后续 `adb install -r`。

- **API 24** · emulator-5582，Android 7.0，1080×1920 / 420 dpi，x86_64。原有 WebView 113.0.5672.136 的安装文件摘要与 [08 受控更新包](../../android-08-release/evidence/api24.md)一致。538bc337 从跟随系统选深色，[改英语](device/24-language.png)，系统返回我的。Home 后 `am kill --user 0`，pidof 为空，PID 2438 → 2649，[重开首页](device/24-restored.png)保持英语深色。最终包再次打开[设置及未知配额](device/24-final.png)。
- **API 36** · emulator-5590，Android 16，1080×2400 / 420 dpi，x86_64，WebView 133.0.6943.137。预置调试包摘要与 [03](../../android-03-catalog/evidence/README.md)一致，仅在副本移除。开发包从[设置](device/settings.png)跟随系统切深色，保存 [mirror.example](device/mirror.png)，镜像测速失败仍保留。通过下载目录选择隔离测试清单，确认[风险](device/confirm.png)后[离线同步](device/doc-result.png)。改为浅色、英语、125% 和舒适字号，系统字号 1.4 下检查[横屏](device/landscape.png)。换成非法 JSON 同步失败，回收重开 PID 2148 → 2710，仍可[离线搜索](device/search.png)。以上为开发过程证据。
- **538bc337** · [坏清单](device/36-bad.png)给出失败来源。重新推送有效文件，在[选择器](device/36-repick.png)选回同一标识，[同步完成](device/36-renewed.png)。发现冷开定位可能早于网络行加载，最终包等实内容就绪才定位，补测延迟加载。最终[网络组](device/36-anchor.png)读回语言、字号、缩放、镜像和系统代理。系统处于深色，应用浅色与系统栏同步。
- **bd7b1f68** · 主机两个仅监听 127.0.0.1 的固定 502 响应器，分别 `adb reverse tcp:65532 tcp:48532` 与 65531 → 48531，不向上游转发。依次 `adb shell settings put global http_proxy 127.0.0.1:65532`、换 65531、清除 `:0`。清空镜像并保存，数据库为 direct，[测速仍经代理](device/36-direct.png)，切换后同一进程到第二端口。[记录](proxy.txt)前四行是开发包，其后为最终包。只识别 github.com:443 CONNECT，其他连接记 other，不归因。两处失败符合固定响应。取消后显示[未配置](device/36-no-proxy.png)，移除两条 reverse。1194 行测试应用 UID logcat 检查，6 行含测试镜像域名，未命中 Authorization、Bearer、user:pass、token=、content URI 或致命异常模式。
- **bd7b1f68** · 隔离文件来自一条种子记录，项目改为 fixture/yezi09、Yezi09Fixture，移除包名映射，保留 Android 平台。移走该文件，点同步出现[文档不可用](device/36-missing.png)，只读查询 `SELECT count(*) FROM catalog_apps WHERE id='fixture/yezi09'` 仍为 1。恢复同名文件后提供者分配了不同标识，重新[确认](device/36-risk.png)，[离线同步](device/36-ok.png)显示 434 项。Home 后 `am kill --user 0`，pidof 为空，3179 → 3455，断网[搜索 Yezi09](device/36-search.png)命中 1 项。

## 未验证与交接

未连接获准 ARM64 真机。未复测无法运行的原厂 WebView 52、真实蜂窝与 Wi-Fi 漫游、真实账户更换、在线第三方清单、系统实际撤销持久授权、TalkBack 语音与真实内存压力回收。换网和换号的迟到结果、授权失效、写库异常及 304 有隔离自动化。文档移走、代理切换和主动回收有设备记录。未执行公网 ping、远程 CI、Linux/macOS、正式签名、分发或推送。沿用 [08 限制](../../android-08-release/evidence/review/README.md)。后续账号接入时在受控身份间切换，复测已展开的配额和未完成测速。完整导入接入时复测设置失效事件。只交付 09。

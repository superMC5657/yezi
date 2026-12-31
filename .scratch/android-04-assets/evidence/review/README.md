# Android 04 · 两轮审查与实测

2027-01-01，Windows 10.0.19045 x64 MSVC，dev-android。固定基线 `cd90ddbcd7df33ee5d6f5ce45763cec81da56a30`，开发交付 `13372fc9b84d3f8213e12bf3542422d14b0c1f53`，第一轮修复 `d0f7ccd79d1aebeaf18a552765070392aee068e8`，最终源码 `9c32389f5f850e2ff7f3c1c1fdf18871ea0214da`。第一轮 54 个文件、2 个提交，第二轮 62 个文件、3 个提交。两轮均无未跟踪文件，各用两名全新上下文代理分别检查规范和规格。第二次修复后只做验证。日志与调试包在本地忽略目录 `.dev/android04-review`。

## Standards

- 第一轮 2 项规范问题。空候选无法识别迟到回执，重名导致的无效索引与确认为空混淆。核心给完整清单生成修订标识，记录过滤前数量。3 项判断建议分别提取签名判定、语料读取及投影，统一排除码与兜底文案。
- 第二轮 2 项规范问题。Android 截取校验清单前按文件名及 URL 排序，防止同版乱序改变选择。小分包按原始索引说明，避免既称无 APK 又列出 APK。2 项判断建议分别统一候选可用条件、用枚举约束包名来源。

## Spec

- 第一轮 4 项。补广场、合集、深链固定回放，修复进程架构过滤 APK 校验文件、断网吞掉已发刷新回执、索引歧义显示为空。另从同版主分包识别同组配置 APK，回放包含被体积规则隐藏的主分包。
- 第二轮 3 项。旋转后原缓存过期且无法比较时，成功刷新只回读一次本地结果。文件名中的 `.app.` 不再挡住对应 APK 的 SHA-256。9 个变体的校验清单按相同顺序进入原有请求预算，正逆序回放对比全部候选键。没有加入下载、安装或插件入口。

两轮合计 Standards 9 项（4 项规范、5 项判断），风险最高的是恢复旧推荐。Spec 7 项，风险最高的是断网后延用失效选择和丢失已有摘要。计数按各轴保留交集。

## 回归和失败记录

Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，TypeScript 5.9.3，Vitest 3.2.7，Vite 6.4.3，Tauri 2.13.0、CLI 2.11.4。宿主进程使用仓库外独立 APPDATA、LOCALAPPDATA、TEMP、TMP，移除 Android/JDK 环境。固定清单、临时 SQLite 和回环 HTTP。Corepack 在初始化隔离工具链时获取 pnpm，未使用真实业务账号或提交远程数据。

| 验证 | 结果 |
| --- | --- |
| 第一轮修前测试 | `cargo test --locked -p yezi-core --lib catalog_detail::browse::tests::apk_` 2 失败，重名误报空、校验文件请求 0 次。资产层同组分包误选。移动前端 3 失败，断网两种结果和零候选迟到。修复中 ES2020 不支持 Object.hasOwn，改用兼容判断。修后核心 16、资产 49、移动 48 通过 |
| 第二轮修前测试 | 同一核心命令 2 失败，正逆序修订值不同、小分包 has_apk 为 false。资产 `apk_checksums_are_device` 1 失败。移动 `vitest run tests/catalog.test.tsx -t 'expired favorite'` 2 失败 |
| `cargo test --locked -p yezi-assets -p yezi-core --lib -- android:: apk_ catalog_detail::browse` | 最终 9 + 18 通过。跨入口用固定广场清单与 DeepLinkParser 的应用、广场、安装、合集解析结果，走相同缓存详情，验证错误描述和文件名不授权、官方映射变化和移除会更换凭据。未提前接入后续页面 |
| `cargo test --locked --workspace` | 第一轮 2,864 通过，最终 2,866 通过、0 失败、58 默认忽略。逐名对照开发日志 2,860 项无缺失。含 29 项架构守卫、14 项移动壳、49 项资产、六种桌面宿主和仅下载回放。另跑 `python -B scripts/test-release-corpus.py` 4 通过 |
| `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo build --locked -p yezi-tauri -p yezi-gpui` | 均通过。两端默认能力保留。Tauri 注册 152 项，commands.rs 的 get_app_details 和 GPUI modals/app_detail、install_confirm 都走 DetailFacade 与共享详情决议，移动详情另走 browse_android_detail。GPUI 只补测试数据的可选附件数量 |
| `pnpm --dir apps/mobile check` 和 `build` | 类型检查、50 项及生产构建通过。覆盖过期收藏旋转后仅一次联网、成功后缓存已换仓、同名换 ID、迟到成功或失败和断网 |
| `pnpm --dir apps/tauri check`、`build`、`build:demo` | 交付版隔离构建与 Demo 通过，2,591 通过、1 条件跳过。最终源码补齐夹具后 198 文件、2,592 全过。保留已有 React act 和 Demo 大分块警告 |

额外桌面验收使用工作区测试二进制。第一次只填 `YEZI_052_FIXTURE_DIR` 的草稿回执，两个详情文件缺失，另有 LaunchpadView 一次未找到对话框，共 3 失败。将 `tests/fixtures/split_release.json` 作为单项数组写入临时 catalog.json，运行 `split_draft_keeps_the_same_release_repo_in_both_issue_paths` 与 `split_managed_update_and_rustdesk_control_keep_source_ids_after_restart` 生成完整回执，再以 VITEST_MAX_WORKERS=4 全跑通过，没有放宽断言。GPUI `split_confirm_displayed_release --ignored` 单独 1 过。逐项比对两个壳的选择 JSON 相同，Cumora 取 yetone/cumora-releases 的 v0.21.1，RustDesk 取原仓 1.5.5。核对模拟剪贴板与本地回执一致。未连外部收录库或发送 Issue。

## 移动视口与 Tauri 对照

Python 3.13.0、Playwright 1.56.0、Chromium 141.0.7390.37。按[移动指南](../../../../docs/guides/android-shell.md)用仓库外 DEMO_OUT_DIR，MOBILE_OUT_DIR 指向独立移动 dist 副本。运行 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR <输出目录> --apk` 和不带 --apk 的 03 导航、返回、收藏流程。只允许本地静态文件与固定 IPC。首次 03 复跑碰上 Android 重建 dist，CSS 文件消失，重载超时。分离输出后两条命令均通过。

目视对照 1280×860 Tauri [浅色](browser/tauri-light.png)、[深色](browser/tauri-dark.png)，手机 390×844 [推荐](browser/mobile-recommended.png)、[未选渠道](browser/mobile-variants.png)、[选定与排除](browser/mobile-selected.png)、[不可选](browser/mobile-excluded.png)。灰阶、标题与辅助文字层级、圆角、图标和选中填充协调。触控行至少 44 CSS px，[844×390 横屏](browser/mobile-landscape.png)可滚动，选中保留。[320×568 大字号](browser/mobile-unknown.png)长文件名换行，无横向溢出。手选 universal 后挂起刷新，模拟断网，等待本地重读，再回同名新凭据及同级变体，[两项均未选，刷新禁用](browser/mobile-offline-replaced.png)。

## Android 包与设备

OpenJDK 24.0.2，Gradle 8.14.3，Kotlin 2.3.10，NDK 29.0.14206865，SDK 36、Build Tools 36.0.0，adb 37.0.0。在 apps/mobile 串行运行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 aarch64。x86_64 构建在最终源码提交落盘前开始，源码一致。中间的夹具脚本首次在 apps/mobile 找不到仓库根相对路径，回根目录后执行成功。两包的 `python tests/check_apk.py <apk> <ABI>`、`apksigner verify --verbose`、`zipalign -c -P 16 4` 通过。各含单一 ABI、6,389 个 DEX 类、9 个本地命令，权限仅网络、网络状态及包内签名接收器。Gradle 有弃用提示，JDK 有原生访问警告。`cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 未检出 yezi-desktop、yezi-plugins、yezi-scanner、gpui、rfd 或 openssl-sys。

| com.yezi.mobile.debug 0.4.3 | 字节 | SHA-256 |
| --- | ---: | --- |
| x86_64 | 84970417 | `9c808dd92e39913a770261cccc1d6dc5bd85d16e1bffd68fee24d8cffa67dfaa` |
| arm64-v8a | 86064836 | `9445d0115f479f963707b9928bb4a869f01b26f4f1919968d9c55079281fe9d5` |

复用 [03 的 Yezi03](../../../android-03-catalog/evidence/review/README.md)。Emulator 36.4.9.0、WHPX、Android 16 API 36、WebView 133.0.6943.137、1080×2400、420 dpi。参数 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578`。核对 emulator-5578、原调试包摘要 4e9f3cee…f699、仅一条 LocalSend 固定详情和空收藏。确认开机完成、飞行模式开启、关闭 Wi-Fi 后，仅在一次性覆盖层通过 `adb shell run-as com.yezi.mobile.debug sqlite3 files/yezi/yezi.db` 导入[固定发布](../emulator/fixture.py)输出，`adb install -r` 更新叶子测试包。使用 adb input 触控、系统返回、am start -W、exec-out screencap 和调试 WebView 记录界面与 IPC。

1. PID 2164，[设备页](emulator/device.png)、getprop ro.product.cpu.abilist 和 [IPC](emulator/probe.txt) 都是 x86_64。从发现搜索 LocalSend，[推荐 x86_64](emulator/recommended.png)，展开排除项，手选 [universal](emulator/universal.png)。收藏后确认 SQLite 写入 localsend/localsend。Home 后 am kill 回收，确认进程消失。冷启 PID 2440，从我的进入[缓存详情](emulator/reopen.png)，恢复设备推荐，取消收藏后库中 0 条。直接调用 browse_detail 的 refresh 模式，返回[离线降级](emulator/refresh.txt)，保留版本，revision 为空、无候选。
2. 系统返回后打开 RustDesk，[同级渠道无默认项](emulator/variants.png)，点选 [play](emulator/picked.png)，[可访问性树](emulator/picked.txt)有文件名、架构、状态。深色横屏保留选择。仅将临时库 release_json、releases_json 的 ID 102 同步改成 902，保持仓库、版本、文件名相同，旋转后[清除手选](emulator/rebound.png)，[修订值与两个键均变化](emulator/rebound.txt)。再选 play，在临时库同步修改 catalog_apps 和 split_release_sources，将仓库改为 fixture/moved，保留旧详情，旋转后[来源待确认且无候选](emulator/moved.png)。真实事务与旧仓响应迟到由核心测试覆盖。
3. 返回发现，切换 [Kazumi](emulator/none.png) 和 [Mihon](emulator/unknown.png)。前者列出拆分与非独立格式，后者原展示字段为 ARM64，实际标记待检查。停进程后还原临时库 RustDesk 来源，冷开 PID 3004，复测[深色横屏](emulator/landscape.png)两行完整可见，旋转后保持 play。恢复浅色竖屏。
4. 按[开发验收](../README.md)的 Gradle 临时源集方式单独打包两个 Kotlin 固定输入。与正常 x86_64 调试包的 libyezi_mobile.so SHA-256 完全相同，前 16 位 6f008214f8ad0a76。PID 3244 [空数组](emulator/empty.png) 返回 [device=null](emulator/empty.txt)，只有显式 universal 可推荐，包摘要 `11eb363facdde3ebfc0cc3bf48d35c9a4f88fc3afb990223727573f7d8f1d75a`。PID 3435 [三项设备输入](emulator/ordered.txt) 按 ARM64、ARM32、x86_64 排列，[首选 ARM64](emulator/ordered.png)，包摘要 `aeee2a040b611890f5fde4fce2371831f4a6da2739955e9a928377ee3f76853f`。首页精选在自动化定位期间变化，改由发现搜索进入 LocalSend，原断言通过。两包均运行 x86_64 代码。

## 受阻与未跑

启动前与关闭后 adb devices -l 均为空，运行时只有 emulator-5578，转发已清。缺少隔离 ARM64 真机，04-03 首项保持未勾选，需补验真实 ABI 顺序、候选解释、无候选、渠道、设备读取失败、项目切换与刷新。未跑 API 24、TalkBack 语音、macOS/Linux 原生宿主、真实外网源、远端 CI、正式签名和发布。无候选下载、包内容核验、系统安装或权限申请。本地核对写入及后续页面端到端接线仍属对应阶段。

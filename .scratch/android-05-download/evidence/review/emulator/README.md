# Android 05 · 修复后模拟器验收

2027-01-01，dev-android。基线 `52080d1a1e2ff0f60964f26fc5740155b803fe36`，被测 `56716e485aac94d7ff78664c4538c55a4295dbf2`。Windows 10.0.19045 x64、Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4 / Rust 2.13.0、OpenJDK 24.0.2、Gradle 8.14.3、Kotlin 2.3.10、SDK 36、Build Tools 36.0.0、NDK 29.0.14206865、adb 37.0.0、Python 3.13.0。

## 构建和隔离

用 `git archive` 在仓库外导出两份源码，设置独立 CARGO_TARGET_DIR 与 CARGO_NET_OFFLINE=true。两次 `pnpm install --offline --frozen-lockfile` 均复用 227 个包。逐字节核对 apps/mobile、crates、Cargo.toml 和 Cargo.lock 共 517 个文件，原样构建目录无差异。HTTPS 回放副本只调整 yezi-net 的 client_registry.rs，在进程内为 github.com、api.github.com 和 mirror.fixture.invalid 指向 127.0.0.1:18705 并信任临时 CA，保持证书校验。没有修改 hosts 和系统信任库。

- 在 apps/mobile 串行执行 `pnpm exec tauri android build --debug --apk --target x86_64`、回放副本同命令、原样副本 `pnpm exec tauri android build --debug --apk --target aarch64`，分别保存 universalDebug APK。按对应 ABI 执行 `python tests/check_apk.py <apk> x86_64` 或 `arm64-v8a`、`apksigner verify --verbose <apk>`、`zipalign -c -P 16 4 <apk>`。[构建检查与样本散列](build.txt)。
- adb 启动前无设备。复制前序专用模拟器，以 Emulator 36.4.9.0、WHPX 和 `-avd Yezi03 -read-only -no-window -no-audio -no-snapshot -no-metrics -gpu swiftshader -cores 2 -memory 3072 -port 5578` 冷开。仅操作 emulator-5578，Android 16 API 36、x86_64、1080×2400、420 dpi、WebView 133.0.6943.137。确认飞行模式、Wi-Fi 关闭、无路由。核对原 03 测试包 4e9f3cee…f699、仅一条 LocalSend 测试详情且无收藏，随后仅在临时覆盖层卸载此包，在空白应用数据上开始。
- 在原样副本运行 `python apps/mobile/tests/apk_samples.py <新目录> --package org.localsend.localsend_app --mib 4 --classes apps/mobile/src-tauri/gen/android/app/build/tmp/kotlin-classes/universalDebug`，仅安装独立测试程序 reader-test.apk。运行 `adb -s emulator-5578 shell am instrument -w org.yezi.readertest/.ReaderTest`，[12 项通过](reader.txt)。含无原生库、ARM64 库、目录与 ELF 不符、截短 ELF、错包名、独立 split、依赖 split、minSdk 37、未签名、破损、伪装和非法路径。归档均为临时密钥签名或特意构造的异常样本，包名来自离线种子。

三包均通过 APK 结构、v2 签名和 16 KiB 对齐检查，含单一 ABI、6,394 个 DEX 类、12 个本地命令，无安装权限。另检查 APK 内动态库，仅回放版含本轮 CA 和测试地址。

| 调试包 | SHA-256 |
| --- | --- |
| 原样 x86_64 | `055a30f02da4fd126e9673085b896dc33e46cb7e1a7a4f6648885e438d41b680` |
| 原样 arm64-v8a | `bff8875bafea31b9e542d53846812181bb5495e4efdb2415becfe826a9870a27` |
| 回放 x86_64 | `d6435d8571dd88e3b3f1fb1ca6afde590442a37036796cb737a8c2523087b5eb` |

## 受控 HTTPS、任务与归档

通过 `adb -s emulator-5578 reverse tcp:18705 tcp:18705` 连接仅监听回环地址的 Python TLS 服务。固定 Release v99，ID 733、RA_123，LocalSend-universal.apk 指向自有样本。调试 WebView 调用真实 browse_detail、apk_downloads 和下载 IPC，主路径使用 adb input 触控，adb exec-out screencap 截屏。每次开始传同项目上一尝试的 previousAttemptId，首次为 null。屏幕与快照分别取得，传输中的字节数会变化。[服务器请求](https.txt)带单调时钟秒数，域名为本机服务接收的 Host，并发请求偶有输出交错。[进程、尝试与私有目录](lifecycle.txt) · [IPC 原始快照](snapshots.txt)。

1. 在详情刷新固定响应后，拒绝外层路径、内层 URL 和以 URL 替代 appId，零任务。发现中搜索 LocalSend，进入[详情](start.png)，触控下载每 320 ms 返回 64 KiB 的样本。[下载中](progress.png)用当前有效尝试 ec4439…76bd 调用 cancel_apk_download 并带外层 path，返回 invalid_request，同尝试 999,424 → 1,179,648 字节，仍 downloading。触控[正常取消](cancelled.png)后目录为空。
2. 立即手动重试并返回“我的 → [下载任务](task.png)”，仅新尝试目录保留 transfer.part。Home 后 `adb shell am kill com.yezi.mobile.debug`，确认进程消失再冷开。PID 2398 → 2716，同一尝试 a60e1f…0b2e 显示[已中断](interrupted.png)，目录为空，无自动重试。手动重试时只修改响应文件首字节，[摘要不符](mismatch.png)且无残留。
3. 再试时使用 `cmd window user-rotation lock 1`，从[横屏](landscape.png)到 Home 后[热返回](background.png)，尝试 fab1d9…83b1 保持，快照从 655,360 增至 2,097,152 字节。
4. 竖屏展开[核验详情](verified.png)。4,202,898 字节的 plain.apk 匹配包名、版本 2.5.0 #25、最低 API 24、无原生库，签名证书指纹与 ReaderTest 一致。私有目录 sha256sum 与实测一致。再次回收后 PID 2991 [恢复同一已核验任务](restored.png)。
5. 分别刷新固定 Release 后通过真实 IPC 发起，省略摘要时[未校验](unverified.png)保留实测摘要，状态 completed_unverified。另设同名 .sha256 文件，返回 64 个 f 时[记录冲突](conflict.png)，返回 404 时[暂时无法核实](unavailable.png)，均未请求 APK，任务 blocked、接收零字节、目录为空。分别点击“查看详情”进入[冲突](conflict-detail.png)和[无法取得](unavailable-detail.png)的缓存详情，均不显示重试按钮，系统返回回到下载任务。
6. 原始 8,534 字节 wrong.apk 未进入候选，刷新结果 incomplete。另在仓库外复制样本生成器，将 4 MiB 填充扩展至全部归档再签名，截断样本保留前 2,500,000 字节，伪装页重复至 2,300,000 字节。以下均向 Release 提供各文件正确摘要。10 个样本均通过文件摘要核对但被包核验阻止，逐项确认私有目录为空。

| HTTPS 回放 | 实际阻断原因 |
| --- | --- |
| [wrong](wrong.png) | package_mismatch |
| arm、future | unsupported_abi、unsupported_sdk |
| feature、required | split_apk |
| misplaced、truncated、broken、unsigned、disguised | invalid_apk |

## 迟到结果与离线重开

旧选择收到 selection_changed。仅返回 64 KiB 就暂停时首个快照仍为 0，脚本未发出取消，等待该次传输正常完成。另一次在服务端发出 576 KiB 后暂停 5 秒，旧尝试 5e1cfc…6099 快照 557,056 字节。取消回执 revision 61 后不加等待立即重试，121.5 ms 后收到新尝试 c4be76…f7a7 的 revision 62 回执。新任务核验通过。以旧 previousAttemptId 再次启动返回 already_started，对旧标识再取消返回新任务快照。旧连接恢复发送时已关闭。等待后[新终态](retry.png)和摘要均未变，只有新目录的 complete.apk。见快照 late2、race、retry、superseded、after-late 及服务器 https2.log 段。

停进程并撤销反向转发后，`adb install -r` 换回原样 x86_64 调试包。PID 3563 [恢复已核验文件](production.png)，核对安装包和私有文件散列。在进程退出后仅将这次样本首字节改为零，保留 4,202,898 字节。PID 3716 重启后[阻止使用并清理](changed.png)，[离线重试](offline.png)为 network_failed，收到零字节、目录为空。切到[深色](dark.png)，打开[说明](info.png)，系统返回先[关闭弹层](back.png)，再回到[我的](mine.png)。

## 目视检查与边界

对照同次 Tauri [浅色](../browser/tauri-light.png)与[深色](../browser/tauri-dark.png)，手机保留中性明暗层次、蓝紫进度条、标题和辅助信息层次。竖屏证书指纹可换行，横屏进度和取消位于系统栏内侧，弹层与遮罩分明。[24 张截图的 WebView 测量](viewport.txt)中主区无横向溢出，按钮高度至少 44 CSS px。详情图滚到选择和下载区域，顶部只露出部分前文。

回放版首轮编译缺少生成的 TauriActivity.kt，从同一提交和工具链的原样构建目录补齐此生成文件后通过。构建有 Gradle 弃用、JDK 原生访问及 Tauri 生成代码警告。第一次冷启动后 3 秒调试桥还未就绪，确认 IPC 已可用且无任务后从首页重新开始，后续冷启动等待 4 秒。记录保留上述样本与时序调整。结束时确认候选包未安装、转发为空，关闭回环服务和模拟器，删除临时服务私钥，`adb devices -l` 为空。

无隔离 ARM64 真机，ARM64 仅构建和静态检查。未测 API 24 设备、真实满盘、TalkBack 语音、真实上游、候选安装、与已装包签名兼容性、正式签名或发布。

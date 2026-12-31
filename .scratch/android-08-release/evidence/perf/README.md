# 同设备 Release 采样

2027-01-01，Windows 10 x64、Emulator 36.4.9 WHPX、adb 37、Python 3.13。同一 Yezi03 只读覆盖层，Pixel 6 / Android 16 BE2A.250530.026.D1 / API 36 / x86_64 / WebView 133.0.6943.137，1080×2400，420 dpi，字号 1.0，浅色竖屏、飞行模式、无路由和端口转发。沿用[03 复测参数](../../../android-03-catalog/evidence/review/README.md)，SwiftShader、2 核、3072 MiB。关闭另一个模拟器、完成编译、停止回放应用，恢复普通 adbd 后顺序新装。

- old 为 03 原始 `692642f5` Release，`.dev/android03-review/perf.apk`，21,557,471 字节，SHA-256 `69939087f8900d9403fea516cfe295a5ec3129af6ed6b6bb80d1dde261b3e981`。x64 为 [#4005 x86_64 单包](../candidate.md)，universal 为两个系统升级时使用的同一份 #4005 双 ABI 候选，均取自 `b439997f`。
- `python -B .scratch/android-03-catalog/evidence/baseline.py <apk> <新目录>`。对两个 08 包在仓库外复制脚本，仅把 pkg 改为 `com.yezi.mobile.test`。每次先核对 AVD、参数和设备上 base.apk 摘要。Home、force-stop、am start -W，计时至收到首张含本地应用名和简介的 PNG。先出现带内容的启动快照也计入，不等推荐替换。下表保留相邻两帧。新装单列，之后 3 次计算中位数。
- 确认进入发现页，两秒后 `dumpsys gfxinfo <包名> reset`，550 ms 上下往返各 3 次，单次间隔 500 ms，结束等待 1 秒。`dumpsys gfxinfo <包名> framestats` 取 Janky frames 和 P95，`dumpsys meminfo <包名>` 取主进程 TOTAL PSS，未包含独立 WebView 渲染进程。
- 原始摘要分别为 old [启动](old/start.txt) [帧与内存](old/stats.txt) [列表](old/list.png)、x64 [启动](x64/start.txt) [帧与内存](x64/stats.txt) [列表](x64/list.png)、universal [启动](universal/start.txt) [帧与内存](universal/stats.txt) [列表](universal/list.png)。全量采样在 `C:\Yezi08\old`、`C:\Yezi08\x64` 和 `C:\Yezi08\universal`。

| 包 | 轮 | am ms | 前帧 → 首内容 ms | 卡顿帧 | P95 ms | PSS KB |
| --- | --- | ---: | --- | --- | ---: | ---: |
| old | 新装 | 961 | [2835](old/cold0-02835.png) → [3138](old/cold0-03138.png) | — | — | — |
| old | 1 | 846 | [2769](old/cold1-02769.png) → [3070](old/cold1-03070.png) | 39/296 (13.18%) | 48 | 110332 |
| old | 2 | 502 | [2808](old/cold2-02808.png) → [3097](old/cold2-03097.png) | 44/302 (14.57%) | 48 | 110150 |
| old | 3 | 853 | [2728](old/cold3-02728.png) → [3016](old/cold3-03016.png) | 39/312 (12.50%) | 42 | 109823 |
| x64 | 新装 | 907 | [2816](x64/cold0-02816.png) → [3072](x64/cold0-03072.png) | — | — | — |
| x64 | 1 | 880 | [2956](x64/cold1-02956.png) → [3209](x64/cold1-03209.png) | 35/315 (11.11%) | 40 | 112638 |
| x64 | 2 | 484 | [2582](x64/cold2-02582.png) → [2926](x64/cold2-02926.png) | 39/284 (13.73%) | 44 | 111791 |
| x64 | 3 | 447 | [2615](x64/cold3-02615.png) → [2995](x64/cold3-02995.png) | 46/286 (16.08%) | 48 | 111255 |
| universal | 新装 | 1004 | [2826](universal/cold0-02826.png) → [3158](universal/cold0-03158.png) | — | — | — |
| universal | 1 | 852 | [2801](universal/cold1-02801.png) → [3061](universal/cold1-03061.png) | 30/317 (9.46%) | 40 | 112721 |
| universal | 2 | 464 | [2506](universal/cold2-02506.png) → [2906](universal/cold2-02906.png) | 41/306 (13.40%) | 44 | 110790 |
| universal | 3 | 795 | [2694](universal/cold3-02694.png) → [2969](universal/cold3-02969.png) | 42/307 (13.68%) | 40 | 111323 |

## 判读

| 三次中位数 | 首条内容 ms | 卡顿率 | P95 ms | PSS KB | APK 字节 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [03 开发](../../../android-03-catalog/evidence/README.md) | 3052 | 15.81% | 48 | 110683 | 21553373 |
| [03 复验](../../../android-03-catalog/evidence/review/README.md) | 3044 | 10.41% | 42 | 110181 | 21557471 |
| 同次重跑 03 | 3070 | 13.18% | 48 | 110150 | 21557471 |
| 08 x86_64 | 2995 | 13.73% | 44 | 111791 | 22880475 |
| 08 双 ABI | 2969 | 13.40% | 40 | 111323 | 42443048 |

和同次 03 相比，单 ABI 首内容差 75 ms，双 ABI 差 101 ms，小于约 250–350 ms 的截屏采样间隔。卡顿率较 03 复验高，但同轮原版与两份新包的差距仅 0.55 和 0.22 个百分点，均在两组历史结果之间。P95 未超过同轮 03，PSS 增加 1641 / 1173 KB。未见足以定位为明显退化的差异，也不能以三次软件渲染采样认定提速。单 ABI 增加 1,323,004 字节（6.14%），双 ABI 额外包含 19,558,928 字节 ARM64 动态库及对齐开销。保留单包与双 ABI 文件分开比较。ARM64 耗时、帧和内存需在同一台专用真机重测。

## 重复下载

仅用独立 Release 回放包，不能当作原样候选的网络实测。`C:\Yezi08\disk.apk`，`com.yezi.mobile.replay`，x86_64，0.4.3 #4005，SHA-256 `e3189ee22520cb079d3254f3a25815da5bbfc980017bd4de00146a5d15915a60`，一次性证书 SHA-256 `2c7d94aa24d87c1366afab870d1eeb1d0ce611521a2dc9c860069c9016612325`。该副本采用 [API 36 回放边界](../managed/README.md)，加上最终 Android 7 兼容代码、显式 R8 规则和独立 CARGO_TARGET_DIR。`pnpm exec tauri android build --apk --target x86_64`，本地签名。仅在临时副本 main.tsx 中对每次手动冷启安排一次自有样本刷新和下载。通过真实 browse_detail、apk_downloads、start_apk_download，带上一次尝试 ID 和新随机 ID。固定 #26 APK，4,207,051 字节。未调用安装。

- 对 `emulator-5578` 执行 5 轮 `am force-stop` 和 `am start -W`，10 秒后读 `du -ak`、`du -sk`、`sha256sum`、数据库总行数、非空任务数、最大 seq 和状态。[原始记录](disk.txt)中 5 次均为 verified，摘要一致，每次只剩一个尝试目录和一份 complete.apk。APK 目录每次均 4132 KiB，无旧 APK 或 part 残留。整个 files/yezi 依次 5892、5936、5976、6016、6056 KiB。总计增加 164 KiB，数据库记录由 1 到 5，当前任务始终 1。量值含数据库及日志，未拆分 WAL 或长期稳态，不能据此称总存储恒定。03 无下载功能，无此项基线。
- 初次回放脚本使用了 ES2021 replaceAll，类型检查拒绝，改用正则替换。首次独立 Release 启动因缺 JNI 保留规则失败，详见[构建记录](../candidate.md)。修复后一次从错误工作目录调用采样脚本，改用实际目录。随后两次读取任务为空，发现复用 Cargo 输出时未嵌入固定源与 CA。使用单独目标目录、重新编译回放副本的网络和目录依赖，并先核对回放标识，才得到以上结果。候选文件与回放身份和摘要不同。

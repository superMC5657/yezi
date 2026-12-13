# GPUI-PERF-01 · 后台更新与局部重绘实测

[验收场景](spec.md) · [追踪实现](../../apps/gpui/src/frame_trace/mod.rs) · [统计规则](../../apps/gpui/src/frame_trace/stats.rs)

## 同机基线

工作起点为 `ae68e102a040bd3f4c4773d0e2c3ae731c455700`。开始时 `.scratch/README.md` 已修改，`.scratch/` 下的 `047-gpui-frontend-performance/`、`gpui-perf-01-runtime/`、`gpui-perf-02-rendering/` 和 `gpui-perf-03-tools/` 均未跟踪。下文按实际采样修订标记数据。

- Windows 10 19045，Ryzen 7 5800X3D，RTX 4090，屏幕 3840×2160、60 Hz，窗口 1280×860 逻辑像素。
- rustc 1.100.0，Cargo 默认 test profile。以下 PowerShell 命令在仓库根目录执行，场景单线程运行，各阶段独立清零。
- `4572ff1b` 上 `cargo test -p yezi-gpui frame_trace` 通过 6 项，覆盖开关、重置、批次与积压、空样本、长帧、分位数和容量上限。

### 采样口径

`YEZI_FRAME_TRACE=1` 开启主线程统计。关闭对照时将设置该变量的命令换成 `Remove-Item Env:YEZI_FRAME_TRACE -ErrorAction SilentlyContinue`。应用启动时读取一次开关，退出时汇总。S1–S4 直接创建窗口，启动耗时由独立进程另测。

`paint` 统计主窗口画布进入 GPUI 绘制的次数。相邻两次进入的单调时钟差构成一个样本，包含其间的输入、调度及等待。每阶段最多保留最近 4,096 个间隔，升序取第 ⌈0.50n⌉ 和第 ⌈0.95n⌉ 个值。超预算比例为严格大于 16.7 ms 的样本占比，仅供 60 Hz 参考。样本数为零时分位数与比例均不可用。没有 GPU 提交或屏幕实际呈现数据。

### 全新数据目录启动

修订 `60bc5feb`，以 `cargo build -p yezi-gpui --features yezi-core/test-isolated-config` 构建 debug 版 preview。仅在测试进程中设置 `YEZI_FRAME_TRACE=1`、指向全新临时目录的 `YEZI_DATA_DIR`，以及指向本机回环地址无监听端口的 `HTTP_PROXY`、`HTTPS_PROXY`、`ALL_PROXY`。隐藏测试窗口，启动 8 秒后正常关闭该窗口，从退出汇总读取一次样本。

| 里程碑 | 距追踪初始化 (ms) |
| --- | ---: |
| `tokio_ready` | 0.9765 |
| `core_ready` | 89.1307 |
| `platform_ready` | 336.4656 |
| `first_paint` | 723.9745 |
| `window_opened` | 748.3398 |
| `snapshot_ready` | 749.5762 |

GPUI 在 `open_window` 返回前已执行首次绘制回调，`window_opened` 记录的是调用返回的时点。此处仅清空应用数据，操作系统缓存状态未知，首屏实际显示时间不可用。

## S1–S3 · GPUI 测试窗口

修订 `57fb5b5d`，开启和关闭追踪均通过 3 项，分别耗时 13.85 和 14.58 秒，关闭时无追踪输出。[场景代码](../../apps/gpui/src/stores/tests/runtime_scenarios.rs) 使用合成数据和 GPUI 测试平台，S2 通过临时目录隔离核心数据。测试平台可自行调度绘制，夹具的 `draw` 在排空任务后还会显式绘制一次，未请求刷新。S1.draw 另行显式刷新 10 次。

```powershell
$env:YEZI_FRAME_TRACE='1'
cargo test -p yezi-gpui runtime_scenarios -- --ignored --nocapture --test-threads=1
```

### S1 · 目录与卡片

999 个目录应用加 1 个本地库应用，包含平台未确认项、20 个已安装项和 4 个候选更新，其中隐藏、锁定各 1 个。预热后再绑定全部卡片，绘制安装页 10 次，接着变更平台、替换一项并反转目录。同长度替换后，旧 ID 消失，大小写无关定位命中，Windows 和 Linux 分布为 18 和 1，更新角标从 2 变为 1，「全部更新」只选中 1 项。

| 阶段 | 计数器 | 次数 |
| --- | --- | --- |
| S1.bind | `build.card`、`build.installed`、`build.collected` | 各 1,000 |
| S1.draw | `build.catalog`、`build.platform`、`build.installed_row` | 50、40、190 |
| S1.replace | 同上 | 10、8、36 |

### S2 · 后台下载

依次进入精选、最新入库、分类和设置，在标题栏聚焦搜索。两个任务交错排入 256 条进度，关闭发送端并输入搜索文本。监听器按序收到 1 至 256，两个任务的最终字节数分别为 256 和 255，输入保留在设置页。随后返回最新入库。

| 阶段 | 计数器 | 次数或峰值 |
| --- | --- | --- |
| S2.progress | `event.download`、`callback.event`（两个监听器）、`event.closed` | 256、512、1 |
| S2.progress | `batch.count`、`batch.max`、`backlog.max`（取走本批后） | 256、1、255 |
| S2.progress | `derive.download_meta`、`notify.store` | 各 256 |
| S2.progress | `observe.shell`、`observe.sidebar`、`observe.modal`、`observe.titlebar` | 各 256 |
| S2.progress | `filter.featured`、`filter.latest`、`filter.categories` | 各 256 |
| S2.progress | `render.settings`、`render.content`、`render.shell`、`render.sidebar`、`render.titlebar` | 各 260 |
| S2.return | `filter.featured`、`filter.latest`、`filter.categories`、`request.latest` | 各 1 |

### S3 · 浮层与详情

在安装页分别推进测试时钟和手动关闭 Toast。通过搜索框进入应用详情，加载含 256 节的 README，将本地插图放入缓存，再打开第二层弹窗。两次 Esc 后焦点依次恢复到详情、标题栏搜索框。

| 阶段 | 计数器 | 次数 |
| --- | --- | --- |
| S3.auto、S3.dismiss | `build.installed_row`、`derive.sidebar`、`observe.shell.toasts` | 每阶段 38、2、1 |
| S3.auto、S3.dismiss | `wake.toast` | 自动 1，手动 0 |
| S3.readme、S3.image、S3.stack | `scan.readme` | 3、4、4 |

### 各阶段绘制间隔

| 阶段 | paint | 样本数 | P50 (ms) | P95 (ms) | 超过 16.7 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| S1.bind | 0 | 0 | — | — | — |
| S1.draw | 10 | 9 | 84.0346 | 102.4996 | 100% |
| S1.replace | 2 | 1 | 73.9714 | 73.9714 | 100% |
| S2.progress | 260 | 259 | 33.2813 | 38.1508 | 100% |
| S2.return | 2 | 1 | 22.2254 | 22.2254 | 100% |
| S3.auto | 2 | 1 | 62.8676 | 62.8676 | 100% |
| S3.dismiss | 2 | 1 | 61.8844 | 61.8844 | 100% |
| S3.detail | 5 | 4 | 81.9376 | 101.0767 | 100% |
| S3.readme | 3 | 2 | 87.6517 | 101.9981 | 100% |
| S3.image | 4 | 3 | 87.6968 | 108.7707 | 100% |
| S3.stack | 6 | 5 | 87.9123 | 99.3968 | 100% |

单样本阶段的两个分位值均为同一个间隔。测试窗口的主要比较依据为事件、回调、筛选和构建次数，不能由这些间隔推断实际屏幕掉帧率。

## S4 · Windows 原生窗口

修订 `60bc5feb`，[原生夹具](../../apps/gpui/src/shell/scroll_benchmark.rs) 独占事件循环，分别装载 400 和 1,000 行。每组预热 1 秒，每轮先验证首、中、尾、首的位置和窗口尺寸，再按 60 Hz 时间线从首行滚至末行 30 秒，错过的输入点跳过，随后无输入空闲 30 秒。每组 3 轮，共 12 个独立阶段。

```powershell
$env:RUST_MIN_STACK='16777216'
$env:YEZI_FRAME_TRACE='1'
cargo test -p yezi-gpui --bin yezi-gpui -- --exact shell::scroll_benchmark::s4_scroll_and_idle --ignored --nocapture --test-threads=1
```

开启和关闭追踪各通过 1 项，分别耗时 369.08 和 369.06 秒。表中输入列依次为开启、关闭时夹具实际发出的次数。关闭时无追踪汇总，其余各列均取自开启追踪的运行。各轮按固定时长执行，输入次数有差异，不能用总耗时差估算追踪开销。

| 行数 | 轮 | 阶段 | 输入（开 / 关） | build.row | wake.* | paint | 样本数 | P50 (ms) | P95 (ms) | 超过 16.7 ms |
| ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 400 | 1 | 滚动 | 1,034 / 1,171 | 16,366 | 0 | 1,029 | 1,028 | 27.4903 | 40.6413 | 100% |
| 400 | 1 | 空闲 | 0 / 0 | 0 | 0 | 0 | 0 | — | — | — |
| 400 | 2 | 滚动 | 949 / 1,068 | 15,066 | 0 | 947 | 946 | 31.1026 | 42.2241 | 100% |
| 400 | 2 | 空闲 | 0 / 0 | 0 | 0 | 0 | 0 | — | — | — |
| 400 | 3 | 滚动 | 1,141 / 1,064 | 18,050 | 0 | 1,135 | 1,134 | 24.1078 | 37.6453 | 100% |
| 400 | 3 | 空闲 | 0 / 0 | 0 | 0 | 0 | 0 | — | — | — |
| 1,000 | 1 | 滚动 | 920 / 867 | 14,600 | 0 | 918 | 917 | 31.1412 | 42.4078 | 100% |
| 1,000 | 1 | 空闲 | 0 / 0 | 0 | 0 | 0 | 0 | — | — | — |
| 1,000 | 2 | 滚动 | 918 / 886 | 14,601 | 0 | 918 | 917 | 30.8156 | 42.8468 | 100% |
| 1,000 | 2 | 空闲 | 0 / 0 | 180 | 0 | 12 | 11 | 34.3840 | 148.4484 | 100% |
| 1,000 | 3 | 滚动 | 961 / 743 | 15,275 | 0 | 960 | 959 | 29.4181 | 42.3137 | 100% |
| 1,000 | 3 | 空闲 | 0 / 0 | 0 | 0 | 0 | 0 | — | — | — |

6 段空闲中有 5 段未绘制。1,000 行第 2 轮空闲约 19.47 秒后首次绘制，共绘制 12 次，同时记录到 2 次 `observe.shell.sidebar`。初始等待不计入相邻绘制间隔。`wake.*` 仅覆盖已埋点的应用主动唤醒，不含夹具输入与系统事件。追踪器本身未注册定时器或请求刷新。无法单独归因这 12 次绘制，系统重绘次数不可用。

## 分阶段对照

| 修订 | 机制 | 同一场景下的计数 |
| --- | --- | --- |
| `769f9440` | 复用目录、平台和卡片状态 | S1 预热后绑定 1,000 张卡片并绘制 10 次，目录索引、平台投影、已安装和收录集合均重建 0 次。等长替换后目录索引和平台投影各重建 1 次。S2 三个离屏页仍各筛选 256 次，S3 两种 Toast 关闭方式仍各构建 38 行。 |
| `f4df0b7e` | 离屏页推迟处理输入 | S2 三个离屏页的观察回调仍各触发 256 次，筛选、预热和请求均为 0 次。返回最新入库时 `request.latest` 触发 1 次，目录索引重建 0 次。 |
| `b07f2b4c` | 逐条回调、按批通知 | S2 的 256 条事件分成 4 批，每批 64 条。原始监听器按序收到 256 条，两个监听器合计回调 512 次。任务元数据派生 2 次，Store 通知和弹窗栈同步各 4 次，侧栏计算 8 次。 |

事件泵在回调返回后检查 2 ms 时间预算。若已用完预算，就结束当前批次并让出执行机会。单次回调可以超过 2 ms，因此实际批次长度也可能小于 64。

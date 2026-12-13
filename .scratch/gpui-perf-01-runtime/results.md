# GPUI-PERF-01 · 后台更新与局部重绘实测

[验收场景](spec.md) · [追踪实现](../../apps/gpui/src/frame_trace/mod.rs) · [统计规则](../../apps/gpui/src/frame_trace/stats.rs)

## 同机基线

工作起点为 `ae68e102a040bd3f4c4773d0e2c3ae731c455700`。开始时 `.scratch/README.md` 已修改，`.scratch/` 下的 `047-gpui-frontend-performance/`、`gpui-perf-01-runtime/`、`gpui-perf-02-rendering/` 和 `gpui-perf-03-tools/` 均未跟踪。下文按实际采样修订标记数据。

- Windows 10 19045，Ryzen 7 5800X3D，RTX 4090，屏幕 3840×2160、60 Hz，窗口 1280×860 逻辑像素。
- rustc 1.100.0，Cargo 默认 test profile。以下 PowerShell 命令在仓库根目录执行，场景单线程运行，各阶段独立清零。
- `4572ff1b` 上 `cargo test -p yezi-gpui frame_trace` 通过 6 项，覆盖开关、重置、批次与积压、空样本、长帧、分位数和容量上限。

### 采样口径

`YEZI_FRAME_TRACE=1` 开启主线程统计。移除该环境变量后重新运行同一命令可检查关闭状态。应用启动时读取一次开关，退出时汇总。普通启动记录从初始化追踪到 Tokio 就绪、核心就绪、平台就绪、开窗、首次绘制和快照就绪的相对时间。以下测试直接创建窗口，未采集完整冷启动耗时。

`paint` 统计主窗口画布进入 GPUI 绘制的次数。相邻两次进入的单调时钟差构成一个样本，包含其间的输入、调度及等待。每阶段最多保留最近 4,096 个间隔，升序取第 ⌈0.50n⌉ 和第 ⌈0.95n⌉ 个值。超预算比例为严格大于 16.7 ms 的样本占比，仅供 60 Hz 参考。样本数为零时分位数与比例均不可用。没有 GPU 提交或屏幕实际呈现数据。

## S1–S3 · GPUI 测试窗口

修订 `57fb5b5d`，开启追踪，3 项全部通过，耗时 13.85 秒。[场景代码](../../apps/gpui/src/stores/tests/runtime_scenarios.rs) 使用合成数据和 GPUI 测试平台，S2 通过临时目录隔离核心数据。测试平台可自行调度绘制，夹具的 `draw` 在排空任务后还会显式绘制一次，未请求刷新。S1.draw 另行显式刷新 10 次。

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

按轮分别记录实际输入次数、`build.row`、应用主动唤醒 `wake.*`、`paint` 及间隔分布。空闲绘制次数单列，无法从绘制计数单独判断系统重绘来源。实测数据待汇总。

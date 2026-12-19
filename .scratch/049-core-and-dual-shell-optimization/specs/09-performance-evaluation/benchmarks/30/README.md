# 30 · 目录和 EventHub 的隔离复现

在锁定依赖已缓存的 Linux x86_64 检出运行，无网络、无 GUI。默认构建目录私有；只在已经独占的缓存上设置绝对路径 `YEZI_S09_PRIVATE_TARGET`，脚本会清理指定 YeZi 包的旧工件。原始代码先按 19 签收时的 Git tree 解出（重放提交 SHA 不同也可复现），随后叠加仅测试可见的入口与已有 ArcSwap 1.9.5 的 dev edge；不改变交付树的生产代码、依赖、Cargo.lock 或两个壳。

```sh
bash .scratch/049-core-and-dual-shell-optimization/specs/09-performance-evaluation/benchmarks/30/reproduce.sh ./target/30-repro
```

- `core.log` 单独验证未做实验改动的真实 Core 处理流；其余程序的 EventHub 原型共享真实 Tokio 有界广播和 DTO。最终报告不把 Core 基准称作原型已接入两壳。
- `make-fixtures.py` 固定实际目录文本、边界请求和从生产节流构成的事件包。忙档的源扩展及发布说明大小可重复，不是线上流量遥测。
- `catalog-overlay.py` 从冻结源码取生产搜索/相似核并注入单变量对照；分别变更小写索引、Top-K、短读锁/ArcSwap。每档两个查询类各 144 次；每隔固定数量读做一次真实 SQLite 修订与投影。发布时间包括准备和交换但排除夹具同步 barrier；等待只计算读取到 pin 的时间。
- `event_bench.rs` 对照真实 EventHub，与仍有门保护的非信号路径、仅大更新共享 payload、仍与发送同步的原子账本逐个比较。内部传输与包含一份 owned 型消费/序列化成本的探针分开；后者不是实际 Tauri WebView，也不是 GPUI 的绘制测量。单次普通/忙实际尺寸分别 43/112，不仅依赖巨型批次。按实际送达数归一，记录 128 次小突发。另做标称实时节奏投递、有意溢出的切换、独立分配计数和锁等待。计时阶段关闭诊断计数，保留极轻的禁用检查。
- 成功输出含 `correctness.jsonl`、`timed.jsonl`、`summary.json`、`paired.tsv`；事件另有 `paced.jsonl`。七轮轮换顺序及一次不入统计的预热固定；表内为同轮 nearest-rank p50/p95，汇总含中位、最小、最大和成对方向。格式和单位见表头；事件压缩突发的 wall/send/receive 指标单位 µs/实际送达项，CPU 指标是每完整普通/忙突发的 ms。RSS 为包含夹具的进程峰值，不是浏览器/原生窗口工作集。

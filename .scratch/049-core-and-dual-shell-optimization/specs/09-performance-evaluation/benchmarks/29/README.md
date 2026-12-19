# 29 · SQLite 争用复现

在 Linux Rust/Cargo 已具备仓库锁定依赖的检出运行。需要 Python 3 与可写本地文件系统；测量不联网、不需要 GUI。脚本从 Git 历史解出指定生产基线，唯一覆盖是测试示例；正式 Cargo 清单、锁文件和生产代码不改。

```sh
bash .scratch/049-core-and-dual-shell-optimization/specs/09-performance-evaluation/benchmarks/29/run.sh ./target/29-repro
```

若要使用已授权的**独占** Cargo 缓存，传入绝对路径 `YEZI_DB_BENCH_TARGET`。脚本只清理九个参与构建的 YeZi 包、保留第三方缓存；不要指向别人正在使用的 target。测量使用开发档 CPU 编译，未验证发布优化构建或原生客户端。

- `environment.log`、`build.log`、`binary.sha256` 固定基线、依赖、ELF 和构建环境。独立进程使用新文件数据库，建库及一次启动设置/目录 DAO 读取不计入稳态。
- `correctness.jsonl` 是三变体 × WAL/内存；预期 panic 同时有 stderr 记录。嵌入的 panic 应捕获成错误，由原事务 API 回滚；逸出事务的 panic 会留下活动事务，原型失败关闭、不读脏投影，不等同生产已具备安全恢复。单锁对照显式排空，反例中直接关闭 Tokio 会丢弃尚未启动的工作；排队读取消仅在串行/池原型能免执行，锁不虚报取消。
- `runs.jsonl` 每行包含档位、轮次、是否热身与 512 条顺序提交记录。单条为 `[类, 等待µs, DAO服务µs, 相对发起µs]`；队列满为 `null` 等待/服务，保留此到达但不混入成功延迟。吞吐为已完成请求/稳态墙钟秒，不是饱和 TPS。全部已接受写在新连接复核；本地目录搜索本身在内存，数据库对比只代理同一时段真实的缓存水合、ETag 与库存查询。
- `summary.json` 的数组按「中位、最小、最大」，以每轮 nearest-rank p50/p95，再跨七轮取中位和范围；`paired` 给出相同轮次锁基准减候选的读等待 p95。峰值 RSS 取进程 `VmHWM`（包括夹具）；`drain_and_exit_ms` 从关停请求计量，`exit_ms` 从已排完计量。较少的长事务另列描述值，不代替主要读/写类的 ≥100 次门槛。此负载是离线并发回放，不将高密度安装/盘点/同步当作用户真实频率。

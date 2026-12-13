# GPUI-PERF-01 · 后台更新与局部重绘

> P0 · 主线第一轮，含 P1 基线采集 · [总览](../047-gpui-frontend-performance/map.md)

下载持续更新时，用户能继续搜索、切页和关闭弹窗。只更新受影响的任务、卡片和浮层，保留每条事件的业务效果。无需前置规格。

**一次执行本目录全部 7 张工单。** 开始时记录 `git rev-parse HEAD` 和已有工作区改动。按下列顺序推进，`Blocked by` 只指本轮编号。通过阶段测试后继续，无需逐单确认或 review。

## 执行顺序

1. **先留基线。** [01 帧追踪](issues/01-frame-trace.md) 默认关闭。优化前先装好计数器，记录当前修订和下方 S1–S4。工单 01 的前置要求到采集基线为止，优化后在本轮末尾统一对照。缺失的硬件指标如实标注，不阻塞确定性测试。
2. **先验证数据，再改通知。** [02 目录与平台索引](issues/02-catalog-index.md)、[03 卡片状态](issues/03-library-card-state.md)、[04 常驻页面](issues/04-inactive-routes.md) 共享一批数据。用原选择器对照 S1、S2，排除索引过期和离屏重复筛选。
3. **让事件只更新相关区域。** [05 事件批处理](issues/05-event-batches.md) → [06 定向通知](issues/06-targeted-notifications.md) → [07 窗口与浮层](issues/07-cached-regions.md)。先比较单条和批量消费的结果，再核对订阅和绘制范围。最后复跑 S1–S4，交付同机对照和可复现命令。

## 联合验收

| 场景 | 固定输入 | 判定 |
| --- | --- | --- |
| S1 目录与卡片 | 1,000 个应用，含隐藏、锁定、本地库、已安装与未确认平台。预热后绘制 10 次，再做同长度乱序替换 | 稳定期重建索引和集合 0 次。替换后定位、角标、平台分布与「全部更新」目标正确 |
| S2 后台下载 | 依次访问精选、最新入库、分类和设置。两个任务交错发送 256 条进度。在标题栏输入，再单测取消、旧图标、滞后和通道关闭 | 原始回调保序，终态与逐条处理一致。离屏页全量筛选 0 次。回到页面只消费最新状态一次 |
| S3 浮层与详情 | 真实窗口中让 Toast 自动消失及手动关闭，打开两层弹窗后按 Esc，另测长 README 插图就绪 | Toast 消失时新增背景行构建 0 次。焦点逐层恢复，标题栏命中正确。记录正文扫描次数供第二轮比较 |
| S4 滚动与空闲 | 1280×860 逻辑像素，400 和 1,000 行，首、中、尾。预热后 3 轮，每轮滚动 30 秒再空闲 30 秒 | 固定机器、构建参数、刷新率与输入，分别报告行构建、主动唤醒和帧样本数、P50、P95。60 Hz 下 16.7 ms 仅作参考 |

对照时分开统计事件、观察回调、区域渲染和实际帧。用 `YEZI_FRAME_TRACE=1` 采集本地有界汇总，禁用时无额外唤醒。报告排除用户文本、令牌、私有仓库、URL 和完整路径。

## 范围与约束

- [我的应用](../../apps/gpui/src/views/installed/mod.rs) 和[查询](../../apps/gpui/src/stores/app_store/queries.rs) 复用目录投影。平台回填、确认 Other 和空选择语义各自保留。清单替换、导入、安装和卸载要更新受影响的索引。
- [事件泵](../../apps/gpui/src/app_runtime.rs) 与[主窗口](../../apps/gpui/src/shell/main_shell.rs) 保留快照恢复、非事件写入和订阅释放。账号切换后即使离屏也要清理私有内容。主题、语言、缩放和窗口变化时区域缓存及时失效。
- 保持现有路由常驻、原生标题栏和弹窗退出规则。图片文件探测、Markdown 预处理和列表虚拟化留给第二轮。
- 相关契约见[应用标识](../../docs/adr/0010-canonical-app-identifier.md)、[我的应用](../../docs/adr/0022-my-apps-merges-installed-and-updates.md)、[图标世代](../../docs/adr/0015-unified-icon-fetch-and-search-alignment.md)和[私有缓存](../../docs/adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md)。

工单中的源码路径相对 [apps/gpui/src](../../apps/gpui/src/)。遵守 [ADR-0036](../../docs/adr/0036-gpui-native-frontend-architecture.md) 和 [ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md)。只改 GPUI、对应测试与本轮文档。业务数据经 `yezi-core` 现有门面获取，保持后端、Tauri、IPC、GPUI 依赖源码和发布配置不变。

## 验证与交付

按工单 `Verification` 做针对性测试，重复的命令可合并。用隔离数据，在本轮结束时从仓库根目录统一运行一次完整检查。

```sh
cargo fmt --all -- --check
cargo test -p yezi-gpui
cargo clippy -p yezi-gpui --all-targets -- -D warnings
```

只勾选已验证项，在工单 `## Comments` 中记录结果或链接到同一份汇总。提交仅含本轮改动。遵守 [AGENTS.md](../../AGENTS.md)，测试通过并提交后停止，不启动审查或下一份规格。

最终答复汇总测试、实测结果和缺口，附一行供用户在新会话复制的指令。用实际提交范围替换占位符，若夹有无关提交则仅列本轮提交哈希。

```text
/code-review 对照 .scratch/gpui-perf-01-runtime/spec.md 一次审查 <起点>..<终点> 的全部改动，重点检查事件保序与恢复、索引失效、局部重绘和焦点。
```

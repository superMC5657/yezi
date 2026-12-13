# GPUI-PERF-02 · 长列表、图片与缩放

> P1 · 主线第二轮 · [总览](../047-gpui-frontend-performance/map.md)

用户在长列表中滚动、查看带图详情、放大字号再返回，仍能看到原来的内容，点击和编辑对应正确的应用。复用[第一轮](../gpui-perf-01-runtime/spec.md)的目录投影、定向通知和测量入口。

**一次执行本目录全部 7 张工单。** 开始时记录 `git rev-parse HEAD` 和已有工作区改动。按下列顺序推进，`Blocked by` 只指本轮编号。通过阶段测试后继续，无需逐单确认或 review。

## 执行顺序

1. **先控制每行的工作量。** [01 图片读取](issues/01-image-render-io.md) → [02 Markdown 预处理](issues/02-markdown-preparation.md)。先留一份本轮起点的 S3、S4 数据，再用 S3 验证图片加载和正文更新互不干扰。
2. **确定尺寸和滚动范围。** [03 控件与字号](issues/03-scale-metrics.md) → [04 真实视口](issues/04-viewport-contract.md)。统一行高和控件尺寸的计算，先在最新入库、分类详情、趋势的真实布局上验证。已有页面满足上限时只补测试。
3. **让三类页面共用同一套验证。** [05 搜索分节](issues/05-search-windowing.md)、[06 我的应用与下载](issues/06-my-apps-windowing.md)、[07 收藏与 Star 网格](issues/07-favorites-windowing.md)。每接入一类就跑对应滚动测试。最后对全部页面复测 S4、S5，检查第一轮的局部更新和离屏断言仍成立。

## 联合验收

| 场景 | 固定输入 | 判定 |
| --- | --- | --- |
| S3 图片与正文 | 预热带多图、动态徽章和居中 HTML 的长 README，绘制 10 次，逐一送达相关和无关图片。另测文件删除、解码失败、过期及切换账号 | 稳定期前端渲染同步探测文件 0 次，新增全文预处理 0 次。相关图片正常替换，占位可恢复，旧内容不回流 |
| S4 真实列表 | 1280×860 逻辑像素，分别载入 400 和 1,000 条，检查首、中、尾与离页返回 | 每帧构建行数有上限，等于可见行数加固定预取与必要测量开销。网格再按列数折算。最后一项可达，每次进入触底区至多发一次请求 |
| S5 缩放与交互 | 中英文、深浅色、窄窗口和侧栏折叠，覆盖 100% 标准、125% 标准、150% 大字号。检查 0、999、999+、标题栏输入和弹窗按钮 | 标准档保持外观，大字号文字可读、点击命中准确。切换缩放后重测行高和锚点，记录 150% 大字号下的元素边界或截图 |

S4 用真实构建回调做断言，另按第一轮相同输入复测滚动与空闲耗时。搜索覆盖仅本地、仅在线和两段并存，验证手动翻页与触底去重。管理页滚动中展开日志、编辑版本和取消下载。收藏页跨过 439/440、799/800 逻辑宽度断点，验证关注提醒及 Star 续拉。尺寸测试覆盖全部四档缩放和三档字号。无需等待截图工具。

## 范围与约束

- [图片状态](../../apps/gpui/src/stores/icon_store.rs)与 [MarkdownView](../../apps/gpui/src/components/markdown_view.rs) 保留本地路径限制、远端资产经核心落盘、世代、TTL、失败退避和私有内容清理。参见[资产缓存](../../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)与[动态徽章](../gpui-sync-03-readme-cache-and-dynamic-badge-proxy/spec.md)。
- [ViewShell](../../apps/gpui/src/views/view_shell.rs) 中每页只保留一个纵向滚动源。保持排序、筛选、请求时机、分页协议、更新范围和[私有缓存隔离](../../docs/adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md)。保留精选短货架。
- 按[数量显示规范](../../docs/count-display.md)复用 [CountBadge 与 CountLabel](../../apps/gpui/src/components/count_badge.rs)。区分系统 DPI、UI 缩放和字体偏好。保持原生窗口策略和用户设置值。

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
/code-review 对照 .scratch/gpui-perf-02-rendering/spec.md 一次审查 <起点>..<终点> 的全部改动，重点检查渲染路径的同步 I/O、滚动锚点和分页、缩放后的点击目标及账号隔离。
```

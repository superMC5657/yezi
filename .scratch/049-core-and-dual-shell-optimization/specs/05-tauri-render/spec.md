# 049 / S05 · Tauri 订阅、图标与首屏

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

进度更新只触发相关控件渲染，README 补图不丢选区，首屏加载量可测。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [15 · 解耦 `App.tsx` 高频流式状态、拆分 `AppContext` 与搜索防抖](issues/15-tauri-external-stores-and-context-split.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01） | 050-06 |
| [16 · `iconStore` O(1) 按键订阅、可见区门控与并发上限](issues/16-tauri-icon-store-o1-and-viewport-gate.md) | [15](issues/15-tauri-external-stores-and-context-split.md) | 050-07 |
| [17 · README 图片原地 DOM 回填、消列表 O(M×N) 与缓存 LRU 限幅](issues/17-tauri-markdown-inplace-and-list-hotpaths.md) | [15](issues/15-tauri-external-stores-and-context-split.md) | 050-08 |
| [18 · 非首屏视图/CSS/语言包懒加载与 WebView 合成优化](issues/18-tauri-code-splitting-and-css-perf.md) | [15](issues/15-tauri-external-stores-and-context-split.md) | 050-09 |

## 生产入口

`apps/tauri/src/App.tsx`、`app/hooks/`、`services/iconStore.ts`、`assetCache.ts`、README 组件及 `vite.config.ts`。

## 实施顺序与边界

1. 15 先稳定订阅和搜索输入。16 用按键订阅与可见区门控限制图标请求，17 原地更新已清洗的图片节点。
2. 18 再拆分非首屏路由、样式和语言包。按实际加载的所有分块统计，保留 Demo 和主题切换。

## 验收与交接

- **验证方式**　运行 `pnpm --dir apps/tauri check` 及桌面、Demo 构建，对照渲染计数、预加载上限、滚动位置和首屏字节。
- **完成条件与交接**　记录基线与实测，40% 仅为观测目标。26 保留语言包加载方式，39 复用图标订阅与图片回填。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S06 · GPUI 目录索引、图像与离屏视图](../06-gpui-render/spec.md)。

# 049 / S06 · GPUI 目录索引、图像与离屏视图

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

滚动列表时不重建全目录，图标受解码预算约束，离屏视图停止无效刷新。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [19 · 消除 5 大主视图 `render()` 全目录克隆与 `find_local_hit_status` O(N×M)](issues/19-gpui-catalog-zero-clone-and-indexes.md) | [12](../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[14](../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04） | 050-10 |
| [20 · GPUI 图片解码限幅、后台采样与 LRU](issues/20-gpui-image-decode-bounds-lru-and-tone.md) | [12](../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04） | 050-11 |
| [21 · 离屏视图路由守卫、Resize/主题防抖与零拷贝 `i18n::t_static`](issues/21-gpui-offscreen-guards-resize-and-i18n.md) | [19](issues/19-gpui-catalog-zero-clone-and-indexes.md) | 050-12 |

## 生产入口

`apps/gpui/src/stores/{catalog_store.rs,selectors.rs,local_image.rs}`、`components/app_icon.rs`、`views/` 及主题与语言资源。

## 实施顺序与边界

1. 19 使用 14 的修订号缓存只读索引，筛选和局部平台变化独立失效。20 仅限制图标纹理，正文图片保持用途所需尺寸。
2. 21 检查路由切换、模态框、窗口尺寸和语言变更，返回视图后必须补齐失效内容。

## 验收与交接

- **验证方式**　运行 `cargo test --locked -p yezi-gpui`，用 `YEZI_FRAME_TRACE=1` 记录同场景滚动帧耗时、图像工作集和离屏通知。本规格结束后运行[全量检查](../../executor.md#test-commands)。
- **完成条件与交接**　验证排序、缩略图、失效与恢复，记录重新进入视图的耗时。24 复用行索引，40 接管图标色调。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S07 · 启动聚合、视图取消与稳定版自更新](../07-shared-capabilities/spec.md)。

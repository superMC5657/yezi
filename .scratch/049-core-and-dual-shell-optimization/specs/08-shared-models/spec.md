# 049 / S08 · 共享资源、领域规则与长列表

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

两壳显示一致的文案和资产顺序，长列表保留键盘操作与分页行为。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [26 · 合并单源 `assets/locales/`、清理 45 死键与真校验 `tokens.css`](issues/26-unified-locales-and-design-tokens.md) | [05](../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[18](../05-tauri-render/issues/18-tauri-code-splitting-and-css-perf.md)（S05）、[21](../06-gpui-render/issues/21-gpui-offscreen-guards-resize-and-i18n.md)（S06）、[23](../07-shared-capabilities/issues/23-tauri-backup-drafts-and-preferences.md)（S07） | 050-16 |
| [27 · 纯领域工具下沉 `yezi-model`（URL、广场排序、分享与预排序资产）](issues/27-shared-domain-models-in-yezi-model.md) | [05](../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[23](../07-shared-capabilities/issues/23-tauri-backup-drafts-and-preferences.md)（S07）、[24](../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07） | 050-17 |
| [28 · 双端剩余长列表虚拟化、弹窗缓存与分页 Hook 抽离](issues/28-dual-shell-virtualization-and-modal-caching.md) | [17](../05-tauri-render/issues/17-tauri-markdown-inplace-and-list-hotpaths.md)（S05）、[19](../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[27](issues/27-shared-domain-models-in-yezi-model.md) | 050-18 |

## 生产入口

`assets/locales/`、Tauri 的 `tokens.css`、GPUI 主题测试、`yezi-model`、两壳详情与长列表。

## 实施顺序与边界

1. 26 验证双语键、插值和真实 CSS 值，保留 18 的懒加载。25 尚未通过时，按现有界面先合并资源。
2. 27 统一纯领域计算，用同一组输入验证两壳。28 按 27 的详情排序缓存弹窗数据并验证长列表。

## 验收与交接

- **验证方式**　运行模型、GPUI、Web 与 Demo 检查，覆盖切换语言、主题、空列表、跨页键盘导航和下载中的详情页。本规格结束后运行[全量检查](../../executor.md#test-commands)。
- **完成条件与交接**　记录资源差异、领域样例和列表渲染次数。将相同场景交给 30 作为测量基线。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S09 · 数据库、目录与事件性能评估](../09-performance-evaluation/spec.md)。

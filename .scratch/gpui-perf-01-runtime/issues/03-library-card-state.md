# Issue 03 · 复用已安装应用与本地库索引，降低卡片绑定开销

Status: ready-for-agent
Priority: P0
Blocked by: 01
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

`AppCard::bind_app_store` 经 `app_card_state` 为每张卡片创建已安装和收录 ID 集合。`can_launch_app` 还要查已安装应用。让卡片读取只访问已维护的集合和行，避免行数与已安装数量相乘的工作量。

## Scope

主要涉及 `stores/library_store.rs`、`stores/app_store/{queries,library,install,startup}.rs`、`stores/selectors.rs`、`components/app_card.rs` 和 `views/featured/shelf_card.rs`。保留既有安装和移入收录行为。

## Implementation Details

1. 分别维护已安装应用定位、草稿与本地库别名集合、乐观移入状态。保留原始 ID 与规范键、`row_alias_keys` 及同一托管源内的匹配语义。复用现有收藏和关注集合。
2. 收拢所有写入口，包括批量加载、增删、失败恢复、导入、收录刷新和乐观移入。完整快照替换后清理过期别名与乐观状态。不能只按集合长度判断变化。
3. 按需查询单张卡片。安装状态仍区分尚未读完和确实未安装，保留 Node 全局包启动资格、下载进度和卸载中状态。

## Acceptance Criteria

- [x] S1 绑定 1,000 张卡片后再次绑定，两个集合的重建计数均不随卡片数增加。无逐卡全表扫描。
- [x] 替换同长度已安装列表、卸载再安装、移入收录成功与失败时，仅目标卡片状态按原规则变化。
- [x] 大小写差异、别名、跨托管源同名、空快照以及安装列表未加载均与旧查询结果一致。

## Verification

新增表驱动测试比较原始计算和索引读取，覆盖一次写入后多次查询。运行 `cargo test -p yezi-gpui stores::` 和 `cargo test -p yezi-gpui components::app_card`。

## Comments

- [卡片绑定与状态测试](../../../apps/gpui/src/stores/tests/library_cards.rs) 中，预热后再绑定 1,000 张卡片，`derive.card` 为 1,000，`build.installed` 和 `build.collected` 从各 1,000 次降至 0 次。完整场景见[同机对照](../results.md)。
- 在 GPUI 状态层验证卸载和重装，覆盖取消纳管与卸载后重读失败共用的删除路径，再写入安装快照。未执行系统卸载器。表驱动用例对照顺序查找，覆盖同长度替换、同键首项、Node 全局包、大小写、URL、跨托管源、下载与卸载中、未加载和空快照。临时数据库验证移入成功、校验失败及别名清理。
- `cargo test -p yezi-gpui stores::` 通过 40 项，3 个手动场景默认忽略。`cargo test -p yezi-gpui components::app_card` 通过 6 项。

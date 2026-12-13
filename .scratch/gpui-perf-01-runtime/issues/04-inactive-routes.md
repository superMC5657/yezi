# Issue 04 · 跳过非活动页面筛选，共享活动页候选 ID

Status: ready-for-agent
Priority: P0
Blocked by: 02
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

路由保留访问过的 Entity。精选、最新入库与分类在非活动时仍构造并排序平台候选集合。先判定路由与输入是否变化，再计算候选 ID。

## Scope

涉及 `views/mod.rs`、`views/featured/mod.rs`、`views/latest.rs`、`views/categories/mod.rs` 及 `stores/app_store/queries.rs`。复用本组 Issue 02 的目录成员索引。检查其他常驻视图的重计算分支，保留必要的后台业务处理。

## Implementation Details

1. 区分首次进入、保持活动、刚离开、保持离屏四种情况。首页以搜索词区分精选和搜索结果。离页时仍撤销防抖、清理平台分布上报、推进必要世代并重置分类导航。
2. 将 `allowed_ids_for_store` 与 `read_route_and_allowed` 的共同部分放到一个只读查询中。按目录成员、平台元数据、选择集和确认 Other 的变化复用已排序去重的结果，不为比较而每次克隆应用概要、拼接签名。
3. 离屏时按需记录待刷新状态。回到前台时读取最新输入，处理深链定位、访问种子轮换、最近浏览、清单同步与画像更新。避免激活和观察回调触发两次同一请求。

## Acceptance Criteria

- [x] S2 中三个离屏页的目录过滤、排序、图标预热和新增分页请求均为 0。重复访问不增加订阅数。
- [x] 离屏期间更换平台、导入数据、切换账号或更新清单，再返回只消费最新输入一次。切回精选时访问种子符合原规则。
- [x] 空集合仍传空 ID 列表。分类深链、最新入库时间窗、平台分布清理和「最近浏览」刷新通过回归。

## Verification

使用注入的请求计数器与 GPUI 测试时钟覆盖连续切页、在途旧回包和重复通知。运行 `cargo test -p yezi-gpui views::featured`、`cargo test -p yezi-gpui views::latest`、`cargo test -p yezi-gpui views::categories`。

## Comments

- S2 的 256 条进度期间，精选、最新入库、分类的筛选排序、图标预热和请求各 0 次，返回最新入库请求 1 次。见[同机对照](../results.md)。
- GPUI 测试时钟和帧计数器覆盖连续进入两轮后每页只收到一次观察通知、离屏切换平台及导入与清单信号、分类深链、搜索切回精选与画像更新同时到达、访问种子轮换、防抖撤销。隔离数据库验证三个在途响应离页后不预热或覆盖侧栏计数。
- 合并运行 `cargo test -p yezi-gpui -- views:: modals::app_detail stores:: --test-threads=1`，通过 137 项，默认忽略 3 个手动场景。覆盖空 ID、确认 Other、详情平台回填、同长度替换、时间窗、最近浏览、过期触底事件与恢复快照切换账号后的私有行及搜索世代清理。

# Issue 47 · 目录读路径按测量结果优化

Status: needs-triage
Blocked by: 30, 41
Gate: Catalog: adopt

[S14 · 按实测启用的核心重构](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands) · [启用条件](../../../executor.md#gates)

条件实施工单。直接前置为 [30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。没有直接后续。

仅在评估记录明确为 `Catalog: adopt` 且基线仍适用时启动。复测失效则保留现有实现，记录证据并退回 `needs-triage`。

## 目标与复现输入

1. `CatalogService` 当前用 `RwLock<CatalogStore>` 保护目录数据：`search_local_catalog`、`find_similar_apps`、`build_affinity_profile`（含懒计算全目录 IDF）长时间持有读锁，一旦目录同步/详情回填尝试取写锁即相互阻塞；
2. `catalog_service/search.rs:17-51,141-187` 每次按键搜索都为全目录每项分配 6–10 个 `.to_lowercase()` `String`；
3. `catalog_service/search.rs:215-256` 的 `find_similar_apps` 先为全目录每项克隆完整 `AppSummary`，再过滤丢弃 ~98% 不达标项。

## 生产入口

- `Cargo.toml`、`crates/yezi-catalog/Cargo.toml`
- `crates/yezi-catalog/src/github/catalog_service/{mod.rs,search.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

按子项选择实施范围。只有 ArcSwap 通过独立对照时才替换锁。若只启用预计算索引，直接挂在 14 的现有目录视图上，复用 11 的分词结果。

1. 在根 `Cargo.toml` `[workspace.dependencies]` 声明已在 `Cargo.lock` 的 `arc-swap = "1.9"`，并在 `yezi-catalog` 引入。
2. 将 `CatalogStore` 重构为不可变 `CatalogSnapshot`（由 `ArcSwap<CatalogSnapshot>` 持有）+ 写序列化锁 `rebuild_lock: tokio::sync::Mutex<()>`：
   - 构造快照时预计算每条记录的 `SearchIndexEntry { name_lower, desc_lower, desc_en_lower, owner_lower, repo_lower, id_lower, resolved_alternatives_lower }`；
   - 保留 `idf: OnceLock<CatalogIdf>` 挂载于不可变快照上；
   - 所有读路径通过 `self.snapshot.load()` 零锁获取快照引用。
3. 若预小写索引达标，重写 `search_local_catalog` 复用预计算小写字段（搜索循环内零临时小写 `String` 分配）。
4. 若 Top-K 达标，重写 `find_similar_apps`：先按索引与 IDF 计算得分并维护 Top-K 候选索引，仅对最终胜出的 Top-K 构造 `AppSummary`，并在解释推荐理由时复用已分词结果。

仅实施 30 中分别通过对照实验的子项。记录其余子项保留原实现的证据。

## 实施验收清单

- [ ] 若启用 ArcSwap，`CatalogService` 不再包含 `std::sync::RwLock<CatalogStore>`，全部读方法通过 `ArcSwap::load()` 无锁执行。
- [ ] 新增多线程并发压力测试：8 线程持续并发执行 `search_local_catalog` + `find_similar_apps` 期间，后台反复替换新快照，读写全程无死锁、无停顿且快照视图始终自洽。
- [ ] `search_local_catalog` 与 `find_similar_apps` 在全部既有搜索/平替/相似测试中结果与排序 100% 一致。
- [ ] `cargo test --locked -p yezi-catalog --lib -- catalog_service` 全绿。
- [ ] 与 30 同条件复测。实际收益不足或发生回退则恢复原实现，并记录结论。

## 边界与交付

不改变搜索打分、相似阈值与 `AppSummary` 输出字段。修订号沿用 14。

## Comments

- 30（`f6af5594`）的最终判断是 **Catalog: keep**；大档搜索单项通过，但混合读和同步未达预设门槛。本票保持条件未触发，没有替换生产目录。

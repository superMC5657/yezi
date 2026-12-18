# Issue 11 · 推荐分词、IDF 相似度与精选货架热路径零冗余分配

Status: ready-for-agent
Blocked by: none

[S03 · 旧库迁移、查询与推荐](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）。

## 目标与复现输入

1. `yezi-recommend/src/text.rs:242-297` 对每个词元线性扫描 176 项 `ASCII_STOPWORDS`、`CJK_STOP_BIGRAMS` 等切片，`cjk_blocked` 为每个 CJK 双字临时分配 `String`；
2. `text.rs:529-547` 的 `CatalogIdf::cosine_similarity` 对每个候选都重新建两个 `HashSet<&str>` 并重算 seed 范数 `norm(&a)`；
3. `similarity.rs:252-253` 对全文扫描/分词两次；`featured.rs:290,456` 与 `profile.rs:898-910` 忽略已缓存的 `seed_tokens`/`cand_tokens` 反复重新分词，且 `featured.rs:484` 存在生产 `.expect("rich implies profile")`；
4. `featured.rs` 在循环中十余处重复分配 `.to_lowercase()` 字符串。

## 生产入口

- `crates/yezi-recommend/src/{text.rs,similarity.rs,profile.rs,featured.rs}`
- `crates/yezi-catalog/src/recommend/eval_tests.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 将 `ASCII_STOPWORDS`、`CJK_STOP_BIGRAMS`、`CJK_FUNCTION_CHARS`、`SHORT_TECH_TOKENS` 按字典序静态排序并用 `binary_search` 查表（附加单测断言数组严格升序）；`cjk_blocked` 改用栈上 UTF-8 切片（8 字节栈缓冲）零堆分配查表。
2. 为 `CatalogIdf` 新增 `PreparedTokens`（预去重词集 + 预计算范数），在 `find_similar` 与货架循环外预构建 seed 的 `PreparedTokens`，候选对比零重复 `HashSet` 与零重复 `norm` 计算。
3. 合并 `similarity_tokens` 单次扫描同时产出词元与 CJK 链；改造 `affinity_explain` / `seed_shelf_reason` 复用调用方已缓存的 tokens 与预计算小写 ID/分类。
4. 用模式匹配替换 `featured.rs:484` 的 `.expect("rich implies profile")`。

## 实施验收清单

- [ ] 新增单测断言全部停用词常量数组严格有序，且新旧实现在 `eval_tests.rs` 与 `featured_tests.rs` 上产出 100% 一致的排序与推荐理由。
- [ ] `featured.rs` 无生产路径 `.expect()` / `.unwrap()`。
- [ ] `cargo test --locked -p yezi-recommend --lib`、`cargo test --locked -p yezi-catalog --lib -- recommend` 全绿。

## 边界与交付

纯算法与内存分配优化，不改变任何推荐打分公式、阈值与对外模型。

## Comments

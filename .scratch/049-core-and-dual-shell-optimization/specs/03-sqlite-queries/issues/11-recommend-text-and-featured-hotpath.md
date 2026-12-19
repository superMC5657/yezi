# Issue 11 · 推荐分词、IDF 相似度与精选货架热路径零冗余分配

Status: resolved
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

- [x] 新增单测断言全部停用词常量数组严格有序，且新旧实现在 `eval_tests.rs` 与 `featured_tests.rs` 上产出 100% 一致的排序与推荐理由。
- [x] `featured.rs` 无生产路径 `.expect()` / `.unwrap()`。
- [x] `cargo test --locked -p yezi-recommend --lib`、`cargo test --locked -p yezi-catalog --lib -- recommend` 全绿。

## 边界与交付

纯算法与内存分配优化，不改变任何推荐打分公式、阈值与对外模型。

## Comments

- Dot 云端 Linux / rustc 1.100.1，基线 `78bd06c8`。改动前用 `rustc -O --edition=2021` 对真实 text.rs 以嵌入目录 366 条名称/仓库/别名/中英文简介预采 9 轮：每轮 30 次遍历，208650 个词元，纯分词中位 141.8 ms（140.1–161.1）。不含数据库、UI、网络。
- 同机重新交替执行两版，计数全局 alloc/realloc 调用；每版 9 轮、每轮同样 30 遍。仅分词：1096740 → 602220 次，耗时中位数 171.6 → 150.2 ms（范围 144.1–189.3 / 105.3–256.3）。分词+有序中文链：1642830 → 827970 次，237.6 → 140.8 ms（193.2–300.9 / 112.9–164.4）。每条词元和中文链输出逐字相等，366/366。以上只代表该分词基准，非整页耗时。
- 预计算种子与候选的 IDF 平方权重/范数，文本和中文链单次扫描；候选亲和分解在货架评分与解释间复用（不把别名混入亲和词袋）。目录相似列表只保留最多 8 项的词元供解释，不把所有命中长期留存。源码 rustfmt、本票 `git diff --check` 和独立编译 text.rs 的 14 个单测通过。Cargo 两条定向命令及完整排序/理由快照对照尚待集成，未计 resolved。
- 追加核验：分别编译基线和候选推荐库（相同 Rust 与模型/数据库依赖）。使用 featured_tests 的 48 款夹具、off/cold/warm/rich 各 30 次；eval_tests 的 366 款内置目录、off/rich 各 30 次原始 visits()；366 个目录种子各选前 8 项。逐项比较货架/应用顺序、种子、分类、理由种类和理由正文，546/546 条 JSONL 逐字一致（SHA-256 `4417dd100f91cc2c45a69719f8fdfe545712d1a6caaacd3bffa3b2d816bcaf81`）。另用当前 CatalogService::find_similar_apps 生产入口逐一查 366 个种子，同一基线输出 366/366 一致。
- 全量 `cargo test --locked -p yezi-catalog --lib` 449/449，其中名称含 recommend 的 44 项通过，未过滤。首次 `cargo test --locked -p yezi-recommend --lib` 在编译并行变动的 yezi-db 时遇到重复方法定义（E0592），未进入推荐单测；等待数据库变更整合后重跑。
- 数据库整合后重新执行 `cargo test --locked -p yezi-recommend --lib`：32/32，零失败/忽略/过滤；加上 Catalog 449/449（含 recommend 44 项），本票门禁已关闭。
- 实施提交：`5c5af0f3`。
- 实现与关联验证提交：`5c5af0f3`、`5b7f3c33`。

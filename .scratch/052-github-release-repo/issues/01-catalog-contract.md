# 01 · 登记发布仓字段并防止编译继承旧仓版本

Status: resolved
Repository: superMC5657/yezi-catalog
Blocked by: none

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

在独立生态清单仓库支持可选 `release_repo`。保持 `apps/<owner>/<repo>.json` 路径和 `id` 取自源码仓。

- 在 `scripts/lib/catalog-shared.mjs` 注册字段顺序及可选性，提供严格坐标校验和有效发布仓解析，供编译、收录与保鲜共用。在 `scripts/validate-catalog.mjs` 给出含应用 ID 与字段名的诊断。
- 在 `scripts/build-catalog.mjs` 合并旧聚合数据前比较新旧有效发布仓。仓未变时保留原有动态字段规则。新增、改指、撤销导致换仓时使用新条目声明的版本，丢弃旧仓发布日期，留给保鲜写入。保留源码仓统计。
- 更新该仓字段说明、投稿示例和校验测试。真源条目不手填 `released_at`。使用测试数据，不依赖 Cumora 已正式收录。

## 验收

- [x] A02、A03。旧清单原样通过，合法分仓字段紧随 `repo`，未知字段告警不能替代对该字段的校验。
- [x] A04。同 tag 换仓不沿用旧日期，旧聚合版本较高也不能覆盖新仓版本。重复编译结果稳定。
- [x] 覆盖单条文件、聚合清单和 PR 校验使用的编译路径。

## Comments

字段顺序、严格校验和增量编译见 Catalog 的 `scripts/release-repo.test.mjs`。正式条目和聚合清单保持原样。 [验收记录](../acceptance.md#执行记录)

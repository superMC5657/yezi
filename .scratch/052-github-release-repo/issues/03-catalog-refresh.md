# 03 · 分别刷新项目统计和发布版本

Status: resolved
Repository: superMC5657/yezi-catalog
Blocked by: 01

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

调整 `scripts/refresh-catalog.mjs` 的 GraphQL 查询、结果归属、`pickRelease` 与 `applyRepoData`。

- 将源码仓的 Stars、Forks 与有效发布仓的 Release 分开取值，仍写回原条目。同仓沿用合并查询。批次及错误归属按实际查询坐标处理，不能把别名位置当应用身份。
- 按源码应用 ID 选择 `RELEASE_TAG_PATTERNS`，对发布仓候选执行该规则。普通条目沿用现有 latest 规则。版本和 UTC 日期同取一条记录。
- 部分失败仅保留失败侧的同来源旧值。发布字段报错或响应不完整不能当作确认无正式版。确认无正式版时沿用现有保留默认版本、撤下日期的规则。
- 保留静态字段、原排序和字段顺序，避免分仓查询造成逐条请求。

## 验收

- [x] A01、A02、A07、A08。混合同仓、分仓、多产品和共用发布仓的多个应用，断言每项版本与统计来自正确仓库。
- [x] 模拟同批别名失败、限流、无正式版、实际发布日期不同及日期缺失。成功侧独立更新，失败侧不被清空。
- [x] 使用模拟 GraphQL 跑脚本单测，结果能再次被编译和校验。

## Comments

按仓库合并 GraphQL 查询，独立合入统计和发布结果。多产品筛选以应用 ID 为键。 [验收记录](../acceptance.md#执行记录)

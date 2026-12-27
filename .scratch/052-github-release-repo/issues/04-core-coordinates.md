# 04 · 解析和持久化双仓坐标，隔离换仓前后的缓存

Status: resolved
Repository: superMC5657/yezi
Blocked by: none

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

在共享层建立唯一的有效发布仓解析入口。保留 `get_repo_coordinates` 的源码语义，禁止全局替换应用坐标。

- 在 `crates/yezi-model/src/catalog_models.rs` 为 `CatalogItem` 增加可缺省、空值不序列化的字段，提供与 Catalog 一致的 GitHub 坐标校验。未收录 GitHub 项目沿用原坐标。其他托管源不启用此覆盖。
- 在 `crates/yezi-db/src/{schema,catalog,custom_apps}.rs` 和 `crates/yezi-catalog/src/github/catalog_service/` 贯通旧库迁移、读写、清单快照、离线种子、本地收录和转正。保留现有来源优先级与信任限制，低信任条目不能替换同 ID 的已审核下载来源。
- 复核 `release_evidence.rs`、`local_releases.rs` 及按应用 ID 反推 Release 端点的逻辑。发布请求缓存按实际发布端点取值，应用级证据、详情和更新结果核对映射。共用发布仓的不同应用不能串用选包或更新规则。
- 映射变更同步失效相关投影，复用现有目录版本检查拒收过期请求。应用身份、安装记录、用户规则和源码元数据继续有效。

## 验收

- [x] A02、A03。旧数据缺字段正常读取，非法坐标在请求前拒绝，显式同仓不产生额外请求。
- [x] A04、A13。数据库升级、重启、304、断网、切源、转正、换仓和撤销均覆盖。相同 tag 不足以重新接纳旧仓数据。
- [x] 旧客户端存过缺字段快照时，升级后能通过清单重新同步获得映射。

## Comments

目录投影和本地收录共享映射。版本迁移、重启、换仓与撤销的验证见 A03、A13。 [验收记录](../acceptance.md#执行记录)

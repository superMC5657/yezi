# 08 · 贯通收录草稿、许可证校验和 Issue 预填

Status: resolved
Repository: superMC5657/yezi
Blocked by: 04, 05

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

覆盖 `crates/yezi-core/src/services/catalog_draft.rs`、`catalog_custom.rs` 和 `crates/yezi-db/src/custom_apps.rs`。双端共用服务生成投稿内容。

- 保持以源码仓创建草稿。支持填写、修改、清空、保存和重新载入发布仓。非法输入返回可定位的字段错误。源码仓没有安装包时仍允许用户填写独立发布仓。
- 从发布仓补全版本和资产推导信息，变更后丢弃旧仓自动补全值。草稿未进入目录时也要使用用户填写的坐标，不能误用全局同 ID 的旧映射。保留用户显式编辑的项目资料和既有平台优先级。
- 本地收录、许可证校验、查重、提交、转正继续以源码仓为准。在 `normalize_pr_item` 和按字段组装 JSON 的 `pr_item_json_with_indent` 中保留合法值，沿用日期及本地启发式字段剔除规则。
- 预填 Issue 和超长链接时复制的 `payload_json` 使用同一份载荷，便于核对两个仓。清空后新生成的载荷省略该字段。

## 验收

- [x] A03、A05、A06。覆盖添加、改指、清空、草稿重开、收录和提交校验。对比两种投稿路径的 JSON。
- [x] A01、A02、A09、A13。模拟晚于修改操作返回的旧补全结果，确保不会覆盖新输入或串用源码版本。

## Comments

编辑补全使用当前输入并校验写入版本。预填和复制共用载荷，见 A03、A05、A06。 [验收记录](../acceptance.md#执行记录)

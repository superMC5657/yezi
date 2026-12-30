# 01　Core：归类、启用与色号

Status: resolved

[061 规格](../spec.md) · 前置：无

## 交付

- 在 `yezi-plugins` 的 `Snapshot` 增加 `shelves { builtin, discover, installed }` 和 `updates`，均为插件 ID 列表。归类规则见规格。`builtin` 按随附索引排序，不受市场快照影响。
- `discover` 搜索只缩小结果，不改变条目归属，空查询返回完整列表。
- `Enable { enabled: true }` 遇到未登记的随附 ID 时，走与安装相同的校验、落盘、设置迁移和登记提交，直接写入启用状态。返回值沿用现有 `Setup`。其他未登记 ID 仍返回 `Disabled`。
- `Offer` 与 `Installed` 返回 0 至 7 的色号。随附插件由图标决定，其余按 ID 稳定计算。
- `OfferIcon` 增加插头和鸟形图标，`plugins/listings.json` 分别用于 OpenAI 兼容服务与 Magpie。用 `plugins/release.ts` 重新生成索引和编译锁，不手工改摘要。
- 新类型由 `yezi-core::services::plugins` 导出。Tauri 的 `plugins.ts` 类型与 Demo 数据同步。
- 修订 ADR-0042 的随附发行一节与 `CONTEXT.md` 的「随附插件」词条。

## 验收

- 首次启用只产生一次登记提交。并发启用、启用时退出、磁盘写入失败和摘要不符时，不留下半登记状态。
- 启用后没有 Bun 进程、网络请求或授权记录。
- 停用再启用后设置和密钥仍在。清除数据后回到关闭状态，重新启用时不恢复旧密钥。
- 归类覆盖：官方插件改为市场来源、官方同版下架、随附资源损坏、开发实例与内置同名、第三方已安装、受限通知。每个 ID 在 `builtin` 与其他两组之间不重复。
- `updates` 只含当前可以执行的更新，与 `OfferAction::Update` 一致。
- 现有的 bundles、market、permissions 与 `plugin_distribution` 测试通过，四个随附 ZIP 的摘要不变。

## 主要位置

`crates/yezi-plugins/src/contract.rs`、`service.rs`（`change`）、`bundle.rs`（`discovery`）、`market/discovery.rs`，`crates/yezi-core/src/services/plugins.rs`。

## Comments

- 归类、启用与色号由 `yezi-plugins` 提供，两端读取 `Snapshot.shelves`、`updates` 与 `tone`。
- `cargo test -p yezi-plugins` 与 Clippy 通过；需要固定版本 Bun 的用例按仓库约定标为 ignored，未在本次运行。
- 开发目录不能使用随附插件的 ID，内核按身份冲突拒绝，因此「开发实例与随附插件同名」没有对应的归类规则。

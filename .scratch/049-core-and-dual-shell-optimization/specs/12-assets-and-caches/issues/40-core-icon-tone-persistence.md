# Issue 40 · `IconTone` 下沉 `yezi-assets` 落盘计算并持久化透出双端

Status: ready-for-agent
Blocked by: 08, 13, 20, 37, 39

[S12 · 本地资产协议、色调与分页缓存](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [08](../../03-sqlite-queries/issues/08-schema-v13-migration-and-pragmas.md)（S03）、[13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[20](../../06-gpui-render/issues/20-gpui-image-decode-bounds-lru-and-tone.md)（S06）、[37](../../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）、[39](39-tauri-web-asset-url-and-icon-ready-direct.md)。直接后续为 [46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）。

## 目标与复现输入

Tauri `apps/tauri/src/services/iconTone.ts:15-100`（Canvas2D）与 GPUI `apps/gpui/src/stores/local_image/icon_tone.rs:5-156`（GPUI `RenderImage`）完全重复实现了同一套 7 常量 32×32 alpha 加权亮度/色度分类器（`dark` / `light` / `neutral`），每次应用重启或缓存换出都要在客户端重新解码图片算一遍。

## 生产入口

- `crates/yezi-model/src/models.rs`（定义 `IconTone` 枚举，向后兼容缺省反序列化）
- `crates/yezi-assets/src/`（图标校验与解码工具）
- `crates/yezi-db/src/`（`app_icon_cycles` / 图标元数据表）
- `crates/yezi-catalog/src/icons/`、`crates/yezi-core/src/services/`
- `apps/tauri/src/services/iconTone.ts`、`apps/tauri/src/components/AppIcon.tsx`
- `apps/gpui/src/stores/local_image.rs`、`apps/gpui/src/stores/local_image/icon_tone.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **核心算法单源化**：在 `yezi-model` 定义 `#[derive(Serialize, Deserialize)] #[serde(rename_all = "snake_case")] pub enum IconTone { Dark, Light, Neutral }`；在 `yezi-assets` 实现 `classify_icon_tone(bytes: &[u8]) -> Option<IconTone>`（覆盖 PNG/JPEG/WebP/ICO/SVG，与现行 7 常量 32×32 分类算法结果一致）。
2. **写盘单次计算与持久化**：图标首次验证写入磁盘缓存时计算一次 `IconTone` 并持久化到 SQLite（幂等加列或存图标元数据表；历史旧行无值时惰性计算一次并回写）。
3. **透出双壳并退场前端像素采样**：
   - 在 `ConfirmedIcon`、`IconReadyPayload`、`TauriIconCycleResult` 及 `AppSummary`（可选字段 `#[serde(default, skip_serializing_if = "Option::is_none")]`）透出 `icon_tone`；
   - Tauri `AppIcon` 直接消费后端 `icon_tone`，彻底退场 Canvas2D 运行时采样（仅在 Demo 模式下保留最小静态/缺省回退）；
   - GPUI `AppIcon` / `DecodedImage` 优先消费后端 `icon_tone`，删除重复的 `local_image/icon_tone.rs` 分类器实现。

复用 20 的解码限制与 37 清理策略。使用 08 之后的下一个独立 Schema 版本，覆盖全新库、v11、v12、v13 及多次打开。按内容版本失效，锁外解码，结果落盘前核对版本。

## 实施验收清单

- [ ] `yezi-assets` 黄金样本单测覆盖纯黑透明线稿（`Dark`）、纯白图标（`Light`）、彩色实底/多色图标（`Neutral`）、SVG 与 ICO，与原双端分类结果 100% 一致。
- [ ] `yezi-db` 迁移单测覆盖旧库升级后首次访问旧图标惰性回填 `tone`，二次访问零像素计算直接命中 DB。
- [ ] `wire_dto_json_contracts_stay_backward_compatible` 与双壳单测通过；Tauri `AppIcon` 不再在真实运行时创建 Canvas 测量图标明暗。
- [ ] `cargo test --locked -p yezi-assets --lib`、`cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-core --lib`、`cargo test --locked -p yezi-gpui`、`cargo test --locked -p yezi-tauri`、`pnpm --dir apps/tauri check` 全绿。
- [ ] 同路径替换、并发首次回填、损坏图、缓存清理后重建均通过。缺失字段时两壳可安全显示。

## 边界与交付

`IconTone` 作为增量可选字段，不得破坏任何现有外部 JSON 消费端或旧数据库升级兼容性。

## Comments

- 未签收，未改生产路径。39 仍缺实际 WebKitGTK、WKWebView、WebView2 的原生验收；不要把旧版 Base64 回退、headless Chromium 或单独的色调测试当成 39 已通过。待直接前置均签收后再实施本票。

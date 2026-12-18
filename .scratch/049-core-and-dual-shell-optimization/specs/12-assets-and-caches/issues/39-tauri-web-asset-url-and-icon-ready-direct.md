# Issue 39 · 切通前端协议 URL、`IconReady` 直出与移除大块 Base64 堆缓存

Status: ready-for-agent
Blocked by: 02, 16, 17, 38

[S12 · 本地资产协议、色调与分页缓存](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[16](../../05-tauri-render/issues/16-tauri-icon-store-o1-and-viewport-gate.md)（S05）、[17](../../05-tauri-render/issues/17-tauri-markdown-inplace-and-list-hotpaths.md)（S05）、[38](38-tauri-yezi-asset-protocol-and-csp.md)。直接后续为 [40](40-core-icon-tone-persistence.md)、[41](41-core-typed-search-starred-enrich-caches.md)。

## 目标与复现输入

1. `commands.rs` 中 14 个 `with_icons(...)` 命令与 `fetch_or_cache_asset_url` 仍通过 `icon_codec` 返回 Base64 `data:` URI；`event_bridge.rs:60-74` 在转发 `CoreEvent::IconReady` 时丢弃 `payload.path`，迫使前端再发一次 `get_or_fetch_icon` IPC 读盘回传。
2. Tauri 前端 `assetCache.ts:14-15` 与 `iconStore.ts` 假设已缓存本地图片恒以 `data:` 开头，并在 JS 堆允许缓存最高 48M chars（约 96 MB UTF-16）的 Base64 字符串。

## 生产入口

- `apps/tauri/src-tauri/src/{icon_codec.rs,commands.rs,event_bridge.rs:60-74}`
- `apps/tauri/src/services/{iconStore.ts,assetCache.ts:1-264}`
- `apps/tauri/src/components/AppIcon.tsx`
- `apps/tauri/src/utils/{sanitize.ts,sanitize.test.ts}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **全量切换至 `yezi-asset` 协议 URL**：
   - `icon_codec.rs` 全部 `adapt_*`、`TauriIconCycleResult::from_core`、`get_or_fetch_icon`、`fetch_or_cache_asset_url` 改为调用 `path_to_asset_url` 返回轻量协议 URL（不再读盘编码 Base64）；
   - `event_bridge.rs` 在转发 `CoreEvent::IconReady` 时，直接把 `payload.path` 转换为可选 `local_url: Option<String>` 随 `yezi://icon-ready` 下发，前端命中后零额外 IPC 直接展示。
2. **前端统一协议判定与瘦身堆缓存**：
   - 新增统一辅助函数 `isResolvedLocalAssetUrl(url: string): boolean`（识别 `yezi-asset://`、`http://yezi-asset.localhost/` 与 `data:`），替换 `iconStore.ts`、`assetCache.ts`、`AppIcon.tsx`、`repoEnrichCache.ts` 中散落的 `startsWith('data:')` 判断（确保 Live Demo 与单测的 `data:` 仍完全兼容）；
   - `assetCache.ts` 仅需缓存轻量 `remoteUrl -> localAssetUrl` 映射（大幅收紧字符预算，量化实际 JS 堆变化），并确认 `sanitize.ts` 仍严格禁止 `<a href>` 出现 `yezi-asset:` / `http://yezi-asset.localhost/`。
   - 若已无任何生产调用依赖 `base64` 编解码，可从 `apps/tauri/src-tauri/Cargo.toml` 清理多余直接依赖。

兼容旧 `data:` 输入与 Demo。协议切换前验证各平台 WebView 的 CSP、更新失效和离线显示。路径解析和元数据读取不得阻塞事件泵。

## 实施验收清单

- [ ] 单测验证 `CoreEvent::IconReady` 携带 `path` 时，`yezi://icon-ready` 载荷直接含合法协议 `local_url`，前端 `iconStore` 采纳后不再追加发起 `get_or_fetch_icon` IPC。
- [ ] 单测验证 `sanitize.test.ts` 确认 `<a href="yezi-asset://...">` 被拒绝，而 `usePatchMarkdownImages` / `AppIcon` 正常渲染 `yezi-asset://`、`http://yezi-asset.localhost/` 与 Demo `data:`。
- [ ] `cargo test --locked -p yezi-tauri`、`pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo` 全绿；并在 `## Comments` 记录 `search_apps('')` 响应体字节数对比。

## 边界与交付

不得破坏 `repo_card_cache` 的持久化边界（持久化层仍只存远端 URL，不将本地协议 URL 写回 SQLite 远端字段）。

## Comments

# Issue 20 · GPUI 图片解码限幅、后台采样与 LRU

Status: ready-for-agent
Blocked by: 12

[S06 · GPUI 目录索引、图像与离屏视图](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）。直接后续为 [24](../../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[40](../../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）。

## 目标与复现输入

1. `local_image.rs:52-80` 中 `svg.rs` 限边长 192px、`ico.rs` 限 1024px / 16 MiB，但 PNG/JPEG/BMP 默认分支**未设 `image::Limits` 也未降采样**，一张 4096×4096 PNG 仓库图标直接解出 64 MB 原始位图常驻内存并上传巨型 GPU Atlas 纹理。
2. `local_image.rs:101-138` 的 `Images.order` 为 FIFO `VecDeque`（非 LRU），滚过 >720 张图后首页/已安装高频图标反而最先被逐出；且 L175–183 给已解码有效图片设了 **300 秒强制失效 TTL**，每 5 分钟踢出全部可见图标重新读盘解码（尽管变更时已有显式 `invalidate()`）。
3. `local_image.rs:38-41` + `app_icon.rs:389-390` 在暗色模式 `AppIcon::render()` 时于 UI 主线程同步运行 `icon_tone::measure`（每图至多 16,384 像素采样）。

## 生产入口

- `apps/gpui/src/stores/local_image.rs:25-190`
- `apps/gpui/src/stores/local_image/icon_tone.rs:1-160`
- `apps/gpui/src/stores/icon_store.rs:320-345`
- `apps/gpui/src/components/app_icon.rs:380-405`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **解码限幅与降采样**：在 `decode_icon` 的通用光栅分支配置 `image::Limits`（如 `max_image_width/height = 4096`、`max_alloc = 32 MiB`）；解码并应用 EXIF 方向后，若 `max(width, height) > 256` 则在后台线程以 `thumbnail(256, 256)` 降采样再转为 `RenderImage`（保留透明度与清晰度，适配 96px @2x/2.5x HiDPI 图标）。
2. **复用现有分类器**：仅将现有采样移到解码任务，结果随 `DecodedImage` 返回。40 负责唯一算法和持久化，本单只处理无元数据时的回退，消除暗色模式切屏/滚动时的 UI 线程像素采样卡顿。
3. **真 LRU 与移除静态图 300s 强制重解**：
   - 将 `Images`（及 `IconStore` 中的有界缓存）从 FIFO 升级为真正 LRU（命中即刷新活跃顺序）；
   - `local_image_at::<true>` 对已成功解码的静态本地图标不再每 300s 自动 `remove_asset`，仅对 `image.is_none()` 失败占位保留短退避重试，继续依赖 `IconStore` / `AssetImageCache` 变更时的显式 `invalidate(&path, cx)`。

## 实施验收清单

- [ ] 单测喂入合成 2048×1024 PNG 图标文件，`decode_icon` 输出纹理尺寸满足 `max(w, h) <= 256` 且宽高比保持正确；超限畸形头被 `Limits` 安全拒绝不 panic。
- [ ] 单测验证 `DecodedImage` 可直接读取色调结果，不在 `render()` 阶段再执行像素遍历。
- [ ] 单测验证 `Images` 在超过容量上限时淘汰最久未访问（LRU）路径而非最早插入（FIFO）的热点路径；成功解码图标在 300s 后再次访问不再触发 `remove_asset` 重读盘，而显式 `invalidate()` 仍立即生效。
- [ ] `cargo test --locked -p yezi-gpui` 全部通过。

## 边界与交付

`LocalImage<false>`（正文 README 插图/大图）不强行缩至 256px，但可加安全防炸弹 `Limits`（避免畸形图片 OOM）。

## Comments

# Issue 20 · GPUI 图片解码限幅、后台采样与 LRU

Status: resolved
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

- [x] 单测喂入合成 2048×1024 PNG 图标文件，`decode_icon` 输出纹理尺寸满足 `max(w, h) <= 256` 且宽高比保持正确；超限畸形头被 `Limits` 安全拒绝不 panic。
- [x] 单测验证 `DecodedImage` 可直接读取色调结果，不在 `render()` 阶段再执行像素遍历。
- [x] 单测验证 `Images` 在超过容量上限时淘汰最久未访问（LRU）路径而非最早插入（FIFO）的热点路径；成功解码图标在 300s 后再次访问不再触发 `remove_asset` 重读盘，而显式 `invalidate()` 仍立即生效。
- [x] `cargo test --locked -p yezi-gpui` 全部通过。

## 边界与交付

`LocalImage<false>`（正文 README 插图/大图）不强行缩至 256px，但可加安全防炸弹 `Limits`（避免畸形图片 OOM）。

## Comments

### 固定输入与 CPU 对照

固定父提交为 `0e62299c`（12 已签收）。复用生产光栅/ICO 解码、现有色调函数与缓存次序/到期判定，独立 CPU 探针只承载 BGRA 字节，不包含 GPUI 渲染器或纹理提交。前后使用同一 `image 0.25.10` 锁定依赖与同一真实 PNG/ICO 文件，各解码三次。

- 2048×1024 透明 PNG 保留的 BGRA 为 8 MiB → 128 KiB（256×128、仍为 2:1、透明边和明暗结果不变）。后台 CPU 对这张 PNG 的耗时区间为 12.4–17.4 → 22.3–25.5ms；这是降采样工作换取驻留体积，不是加速单次解码。4096² 原来会保留 64 MiB、4097×1 原来可解，候选按 32 MiB 解码预算/4096 边长拒绝；畸形大头仅候选负对照，拒绝不 panic。双色透明 ICO 仍从透明 256 帧回退到 64×64 实图。
- 色调从解码任务携带，绘制只读结果。样本暗色与浅色 PNG 的明暗判定相同；原首次分类发生于返回后，候选返回时已缓存。整数微秒读数不足以表示零访问开销。
- 600 项原图标缓存顺序中，触碰最早项后新插入仍挤掉它；候选保住它并淘汰次旧项。静态图标 305 秒与模拟 24 小时不再按时钟重解，失败在 29 秒保留退避、30 秒恢复重试，前后相同。路径/ID/URL LRU 命中更新顺序；在画元素仍持有其解码引用。README 原始媒体解码和刷新策略不改；显式文件路径失效仍立即清资产。已有 ICO、SVG 和动画专用解码链保留，只共享图标色调采样。

限制：CPU 对照未测物理 GPU、纹理上传、VRAM、原生窗口帧耗时；GPUI test-platform 与全包验收另列。

真实 GPUI 前件：在 `0e62299c` 的独立测试源上和 19 共编译同一个未复用 ELF（SHA-256 `64ba121c3513c16bfce29a9e8f39685b857002ed289c32500af79894986ad36c`）；20 的三项 test-platform 观测 3/3。真实解码首帧与独立 CPU 字节/ICO 选择一致。720 个真实路径触碰最早项之后，原顺序仍淘汰热点并保留次旧项。换同路径浅色文件后，305s/24h 虚拟时钟实际读数 `1 → 2 → 3 → 4`（末项为显式失效），从 305 秒起已读新文件。单元测试平台逻辑窗口不是实际 GPU/显存测量。

冻结候选使用同一探针实际重新编译（Cargo `fresh=false`，ELF SHA-256 `e148393a5e88701f0d63ddcf8851af850bd9211db075e5049358b8a7ec23e72a`）。GPUI test-platform 前/后探针各 3/3；2048×1024 PNG 的 GPUI 解码结果实测为 256×128、131,072 BGRA 字节、透明边与暗色判定保持；预算超限和尺寸超限在 GPUI 路径被拒绝，普通包测试还覆盖损坏头。原版首观察前 tone 未缓存，候选在解码返回时已缓存；720 路径热点存活，次旧路径被淘汰。相同路径换色后，实际解码读取次数从 `1/2/3/4` 变为 `1/1/1/2`（初始 / 模拟 305 秒 / 模拟 24 小时 / 显式失效），只有显式失效后的第 2 次读取换成新像素。

`cargo test --locked --offline -p yezi-gpui`：462 passed、0 failed。云沙箱仅按约定跳过 3 个 Unix 单实例 socket 测试；6 ignored 中 3 为原有手动任务、3 为已单独实跑的临时取证探针。未声称物理 GPU、硬件上传、GPU 纹理驻留或原生平台性能。
- 实现与关联验证提交：`e5a47acf`。

# Feature Spec: 推荐引擎模块抽离与精选/设置画像体验对齐

> 状态：Ready for Implementation
> 对标 `main` 提交：`254bc1c0`、`dae3e38e`、`7616add3`、`75eb5895`（`recommend` 模块 clippy/fmt 清理）
> 关联契约：`CONTEXT.md`（本地亲和度画像、推荐货架、兴趣种子、本地隐私数据看板、相似开源项目）、ADR-0023、ADR-0024、ADR-0030、ADR-0031

---

## 1. 现状与缺口

对比 `main` 的三笔推荐领域提交，`gpui` 分支存在三处架构与交互缺口：

1. **推荐引擎仍混杂在 `github/` 与 `services/catalog_*` 中（`254bc1c0`）**：
   - `crates/yezi-core/src/github/` 仍承载 `affinity/`、`affinity_text.rs`、`affinity_eval_tests.rs`、`catalog_feed_score.rs`、`featured.rs`、`featured_tests.rs`；
   - `services/catalog_featured.rs` 与 `services/catalog_feed.rs` 混放目录查询与推荐/画像读写逻辑，未独立拆分为 `crates/yezi-core/src/recommend/` 与 `crates/yezi-core/src/services/recommend.rs`；
   - 长期会导致后续从 `main` 同步推荐算法/打分改动时出现大面积路径漂移与合并冲突。
2. **精选页 `HeroBanner` 仍保留已裁撤的「同类」小图标条（`dae3e38e`）**：
   - `crates/yezi-gpui/src/views/featured/{hero_banner.rs,view.rs,mod.rs}` 仍包含 `pick_hero_peers`、`HERO_PEER_MAX` 与右侧同类小图标条，使主卡右侧拥挤且与 `main` 视觉口径不一致。
3. **设置页「用户画像」无法重新选择或清空「感兴趣的方向」（`7616add3`）**：
   - `crates/yezi-gpui/src/views/settings/affinity_privacy.rs` 目前仅在只读文本行里展示 `interest_seeds`；用户一旦在冷启动选完或跳过兴趣方向，无法在设置页重新选择、增删或一键清空兴趣方向；
   - 精选页 `featured.interest.desc` 文案仍写「随时可在设置中清除」，未升级为「修改或清除」。

---

## 2. 工单拆解与依赖

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [`yezi-core` 抽离独立 `recommend/` 模块与 `services/recommend.rs`](./issues/01-core-extract-recommend-module-and-service.md) | — | `ready-for-agent` |
| `02` | [`yezi-gpui` 移除精选页 `HeroBanner` 同类应用小图标条](./issues/02-gpui-remove-hero-banner-peers-strip.md) | — | `ready-for-agent` |
| `03` | [`yezi-gpui` 共享 `InterestChips` 与设置页重选/清空兴趣方向](./issues/03-gpui-settings-interest-directions-and-shared-chips.md) | — | `ready-for-agent` |

> 注：本 Spec 下 3 个工单互不阻塞，可并行推进（仅注意 Issue 01 若调整了 `AffinityProfileSummary` 导出路径，Issue 03 同步导入路径即可）。

---

## 3. 整体验收标准

- `crates/yezi-core/src/recommend/` 独立承接画像、相似度、词元、打分、货架与信号同步，`github/` 不再持有推荐引擎文件，相关 ADR 与 `CONTEXT.md` 路径完全同步；
- 精选页 `HeroBanner` 精简为左侧文案/操作 + 右侧大图标，彻底移除 `pick_hero_peers`；
- 设置页「用户画像」支持展开多选胶囊重新选择、保存、取消或一键清空兴趣方向，保存/清空后实时广播 `AppEvent::AffinityUpdated` 刷新精选页并复用共享 `InterestChips` 原语；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全部通过。

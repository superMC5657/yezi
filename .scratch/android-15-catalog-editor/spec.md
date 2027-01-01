# Android 15 · 收录草稿、本地库与官方申请

[总规格](../android-client/spec.md) · 前置 [14](../android-14-recommend/spec.md) · [下一步 16](../android-16-launchpad/spec.md)

**交付目标**　用户可从仓库创建草稿，收录到本地，再提交官方目录申请并跟踪状态。

## 用户路径与行为约定

「我的 → 收录」按草稿、待提交（本地收录）、已提交、已归档四组管理项目，入口角标只计未归档三组，支持搜索与平台过滤。新建和从详情、搜索、Star 等未收录入口移入共用同一编辑器。保留源码项目身份、可选发布仓和各平台标识，不因在手机上编辑而丢掉桌面字段。

只有本地收录和已提交项目进入可检索本地库。官方同步转正后，本地记录归档，详情、徽标、搜索索引、图标、收藏及关注统一更新。分组遵循 [Tauri 的四组定义](../../apps/tauri/src/views/pending/draftModel.ts) 和 [领域词汇](../../CONTEXT.md)。[ADR-0017](../../docs/adr/0017-custom-apps-overlay.md) 中的三标签描述与现行界面有差异，沿用其中的状态转换与归档保护。向官方目录申请和 16 的广场投稿使用不同仓库、表单与状态。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，草稿描述项目支持的平台，编辑设备不限制可填写字段。申请载荷与系统浏览器分离。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，编辑按仓库、元数据与提交步骤分组。常用字段优先，错误定位到具体字段，离开后能继续编辑。

## 实施工单

- [01 · 草稿入口与仓库预填](issues/01-draft.md)
- [02 · 完整字段、发布仓与许可校验](issues/02-validation.md)
- [03 · 收录、本地回退与转正](issues/03-overlay.md)
- [04 · 预填官方 Issue 与登记提交](issues/04-issue.md)

## 跨端验收

固定一份跨仓项目，完成新建、编辑、本地收录、提交链接登记、撤回标记、官方转正、归档复制和下架后同 ID 重建。中途断网和编辑冲突不能产生重复条目。

[views/PendingView.tsx](../../apps/tauri/src/views/PendingView.tsx) · [views/pending](../../apps/gpui/src/views/pending) · [services/catalog_draft.rs](../../crates/yezi-core/src/services/catalog_draft.rs) · [052-github-release-repo/spec.md](../../.scratch/052-github-release-repo/spec.md)

# Android 19-02 · 合集生成、解析与勾选安装

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [19-01](./01-routes.md)

## 交付

沿用模型上限和编码器生成链接，支持复制链接与 Markdown。链接超长或生成失败时提示修改，仍可复制不含失效深链的 Markdown。解析合集中缺失、已装、不可用与可安装项目，明确勾选后走 17 批量流程。

桌面行为参照 `build_collection_deeplink`、`resolve_collection_apps`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 混合合集逐项显示缺失、已装及可选状态，选中数使用 CountBadge。大字号下末项不被确认区遮挡。
- [ ] 模拟 iOS 可阅读合集与进入详情，不把安装状态未知的项目标为未安装，不能勾选安装。
- [ ] 按共享模型的 `MAX_COLLECTION_APPS`、`MAX_DEEPLINK_LEN` 及标题、备注上限测试临界值和超限值，覆盖重复坐标和非 ASCII 文本。
- [ ] 「全部加入收藏」独立于安装选择和设备兼容性。对已解析项目只新增未收藏项，重复点击不反转已有记录，部分失败显示汇总。
- [ ] 空选择、全部不适配、部分解析失败都不自动提交。再次确认时重新核对来源。

## Comments

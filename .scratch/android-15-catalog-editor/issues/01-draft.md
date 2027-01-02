# Android 15-01 · 草稿入口与仓库预填

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [14-03](../../android-14-recommend/issues/03-feedback.md)

## 交付

支持仓库地址、规范坐标、新建及一键移入。展示仓库信息、发布版本和已有条目冲突，支持继续编辑、取消、保存、删除。

移动端的移入入口接在[发现、在线搜索和趋势](../../android-11-discovery/evidence/README.md#与规格的差别和衔接)的未收录行，以及详情的「收录状态」一行。两处只有仓库 ID，而 `move_in_to_draft` 接收完整的 `AppSummary`，命令需在核心内按 ID 取回摘要，或改用 `draft_from_repo`。

发布仓转移后，收录坐标与文件地址不符，移动端不能下载或安装，见[12 的说明](../../android-12-detail/evidence/README.md#与规格的差别)。实例是 `chen08209/flclash`，文件属于 `concord-net/FlClash`。草稿应能修改发布仓并取用详情的 `moved_to`。公共清单的更新在 `yezi-catalog` 仓库提交，不属于本票。

本地收录可能含私有仓，不能当作公开内容。移动端以 `source` 为 `local` 的条目在退出或换号后只留仓库坐标并重新读取（`apps/mobile/src/catalog.ts` 的 `bare`）。本票接入本地收录后沿用这条规则。

桌面行为参照 `list_custom_apps`、`move_in_to_draft`、`draft_from_repo`、`save_custom_app`、`delete_custom_app`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 键盘弹出时仓库输入与下一步均可触达，预填冲突可对照原值，返回后草稿仍可继续编辑。
- [ ] 在模拟 iOS 场景预填仅支持 Android 的项目，保存重开保留原平台。
- [ ] 已收录项目不重复建草稿。重复入口指向同一记录。
- [ ] 用户修改后，迟到的仓库预填不得覆盖输入。删除失败保留可编辑记录。
- [ ] 从 11 的在线结果、趋势和详情移入未收录项目后，原处的「未收录」标记随之更新，同一项目不重复列出。

## Comments

# Android 15-01 · 草稿入口与仓库预填

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [14-03](../../android-14-recommend/issues/03-feedback.md)

## 交付

支持仓库地址、规范坐标、新建及一键移入。展示仓库信息、发布版本和已有条目冲突，支持继续编辑、取消、保存、删除。

桌面行为参照 `list_custom_apps`、`move_in_to_draft`、`draft_from_repo`、`save_custom_app`、`delete_custom_app`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 键盘弹出时仓库输入与下一步均可触达，预填冲突可对照原值，返回后草稿仍可继续编辑。
- [ ] 在模拟 iOS 场景预填仅支持 Android 的项目，保存重开保留原平台。
- [ ] 已收录项目不重复建草稿。重复入口指向同一记录。
- [ ] 用户修改后，迟到的仓库预填不得覆盖输入。删除失败保留可编辑记录。

## Comments

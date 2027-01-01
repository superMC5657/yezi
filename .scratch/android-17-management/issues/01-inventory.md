# Android 17-01 · 可见应用匹配、版本与失效关联

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [16-04](../../android-16-launchpad/issues/04-submit.md)

## 交付

对可见包按目录标识匹配，用户核对后多选纳管。提供版本重查、可编辑记录的版本修正、复制实际包名、打开应用或系统详情、取消管理及失效关联清理。

桌面行为参照 `get_installed_apps`、`unmanage_app`、`scan_and_match_local_apps`、`list_unavailable_links`、`forget_unavailable_link`、`import_matched_apps`、`launch_app`、`probe_app_version`、`set_app_version`、`open_installed_apps_settings`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 同名项目可展开核对完整包名和版本。不可见与已移除提示不同，解除管理不会被误读为卸载。
- [ ] 模拟已装应用查询不受支持、查询失败及成功为空，前两者不解除关联或呈现零安装结论。
- [ ] 同包多条目、包名变体、不可见和外部移除分别提示。取消管理和忘记关联不会卸载。
- [ ] 手动值不能让低版本通过升级复核，应用列表不上传。

## Comments

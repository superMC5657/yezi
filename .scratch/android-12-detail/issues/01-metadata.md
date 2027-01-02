# Android 12-01 · 详情元数据、图标和相似推荐

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-03](../../android-11-discovery/issues/03-trends.md)

## 交付

补齐基础详情、确认图标批量回填、图标来源轮换和恢复、相似项目理由与最近浏览。保留已验证与本地收录标记优先级。

桌面行为参照 `get_app_details`、`get_similar_apps`、`get_cached_app_details_batch`、`get_confirmed_icons_batch`、`record_app_view`、`get_recently_viewed_apps`、`get_or_fetch_icon`、`cycle_app_icon`、`restore_or_fetch_icon_cycle`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [x] 图标缺失或回填时名称与主操作保持对齐。长仓库名、来源和已验证或本地标记在大字号下不互相覆盖。
- [x] 缺少设备 ABI 或 APK 扩展时仍显示元数据、相似推荐与最近浏览。
- [x] 断网命中缓存时可展示图标和相似项目，图标失效有回退。无相关证据时不补无关项目。
- [x] 同一详情重建不重复记录浏览。快速跨项目跳转不把旧图标或推荐附到新项目。

## Comments

### 2027-01-02 · Android 12 本地开发验证

按原票分诊并实现，基线 `23bbd4fb`，产品 `6fa815a7`。

1. **通过。** 图标固定占位，缺失时显示首字母，回填不改变名称和主操作的位置。已验证优先于本地收录。320 像素宽、大字号下的长仓库名换行，标记在名称下方，没有覆盖。
2. **通过，iOS 为宿主模拟。** 项目信息、相似项目和最近浏览在三组场景都不读取设备信息。
3. **通过。** 结束进程后断网，图标和相似项目仍可读，没有缓存的图标显示首字母。没有推荐依据时不显示该区块。
4. **通过。** 同一详情重建只记录一次。快速跳转和慢网往返后，图标、推荐和正文都属于当前项目。

图标来源只对未收录项目开放，与桌面相同。没有其他来源时写明「没有其他可用图标」。开发者主页和关注属于 [13-04](../../android-13-library/issues/04-profile.md)。

[提交与规格差别](../evidence/README.md) · [测试](../evidence/tests.md) · [设备](../evidence/device.md) · [截图](../evidence/visual.md)。

### 2027-01-02 · Android 12 两轮评审与最终复验

基线 `23bbd4fb`，最终产品 `f471c2a7`。四条验收维持**通过**，iOS 为宿主模拟。

- 图标来源在「我的」和离线时也可查看，读取失败可重试。手动选择的图标只在当前目录和账号内有效。
- 相似项目、最近浏览读取失败时有提示和重试。未收录项目的详情入库后重新读取相似项目。
- 列表显示「有适用 APK」或「仅下载」，与详情由同一规则得出，其他托管源相同。
- 项目信息增加「问题反馈」，与桌面使用同一地址。
- 退出或换号后，未收录和本地收录的项目只留仓库坐标，再重新读取。

[两轮评审与处理](../evidence/review/README.md) · [测试](../evidence/review/tests.txt) · [设备](../evidence/review/device.md) · [截图](../evidence/review/visual.md)。

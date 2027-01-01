# Android 17-02 · 更新规则与管理视图

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [17-01](./01-inventory.md)

## 交付

实现标签、计数、搜索、排序、版本日志、跳过当前版本、锁定、隐藏及规则管理。保留用户原有其他规则，最后一项移除后删除空规则。

桌面行为参照 `get_update_rules`、`set_app_skip_version`、`set_app_frozen`、`set_app_hidden`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 筛选计数使用 CountBadge，规则状态有文字说明。长版本日志可单独展开，返回保留筛选。
- [ ] 能力暂不可用时不清空规则，也不将规则套到其他平台的同名标识符。
- [ ] 重启及切换标签后规则有效。新版本解除旧跳过的影响，隐藏项可从规则页恢复。
- [ ] 写入失败恢复按钮与计数，检查期间修改规则后不得显示已失效的候选。

## Comments

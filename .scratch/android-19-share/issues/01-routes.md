# Android 19-01 · 统一处理深链与导航恢复

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [18-03](../../android-18-background/issues/03-schedule.md)

## 交付

覆盖七类动作和已有视图别名。广场绑定缺失时回退详情，updates 定位更新筛选。插件或桌面专属地址提示不可用，不跳到错误页面。

桌面行为参照 `handle_deep_link`、`get_cli_deep_link`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 冷启动、热启动和不可用链接均有明确标题与返回路径，退出浮层后不重复跳转。
- [ ] 无管理能力时冷启动或热启动收到更新路由均提示不可用，不触发已装应用查询或安装。
- [ ] 测试超长、畸形编码、重复 Intent、未知视图和慢启动。一次系统投递只导航一次。
- [ ] 外部输入不能指定任意文件、下载地址或绕开来源确认。返回恢复原页面。

## Comments

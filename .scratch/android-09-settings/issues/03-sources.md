# Android 09-03 · 清单源编辑、同步与详情缓存

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-02](./02-network.md)

## 交付

保留官方源和内置种子。提供附加源增删、校验、风险确认、损坏恢复、手动同步和启动同步结果确认。支持远程清单和用户经系统文档选择器授权的本地清单。由壳传入受控读取结果，核心统一校验，不把 Android 文档 URI 当成本地文件路径。详情 TTL 取自核心配置。

桌面行为参照 `get_startup_catalog_sync_token`、`acknowledge_startup_catalog_sync`、`sync_catalog`、`consume_startup_catalog_synced`。

## 验收

- [ ] 覆盖文档授权失效、重复源、无效地址、单源失败、304、坏清单及写库失败。保留最后一次有效目录及本地覆盖。
- [ ] 同步期间切页和并发刷新不重复提交。旧令牌不能清除新通知，TTL 不改变资产页手动刷新策略。

## Comments

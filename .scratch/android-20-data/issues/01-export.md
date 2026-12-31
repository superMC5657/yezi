# Android 20-01 · 版本化备份导出

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [19-03](../../android-19-share/issues/03-badge.md)

## 交付

经共享核心导出收藏、关注、允许的设置与未归档自维护条目，明确说明本机安装记录的范围和隐私影响。使用临时文件和系统写入结果确认完成。

桌面行为参照 `export_backup_to`。

## 验收

- [ ] 用桌面解析器读回 Android 文件，不含 OAuth、设备码、代理凭据、界面偏好或未授权应用清单。
- [ ] 取消选址、目标只读和短写不报成功，清理本应用的中间文件。

## Comments

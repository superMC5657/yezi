# Android 07-01 · 建立我的应用与有限查询

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [06-03](../../android-06-install/issues/03-reconcile.md)

## 交付

只保存由叶子安装或用户明确关联的包。查询可见包，记录版本、签名与来源，区分已确认、不可见和已移除。

## 验收

- [ ] 新目录条目、包名冲突、多渠道和手动关联均不可误接管。
- [ ] 查询受限不清空记录。检查最终权限和网络请求，无全量包清单读取或上传。

## Comments

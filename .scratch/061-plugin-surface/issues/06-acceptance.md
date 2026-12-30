# 06　双端验收

Status: resolved

[061 规格](../spec.md) · 前置 [02](02-tauri-page.md)、[03](03-gpui-page.md)、[04](04-tauri-inline.md)、[05](05-gpui-inline.md)

## 交付

在 Windows x64 上用 Tauri stable 与 GPUI preview 走完同一组场景，结果写入 `acceptance.md`。

1. 全新数据目录：四个内置插件均关闭，没有 Bun 进程和网络请求。
2. 启用基础翻译，按提示接入 AI 服务，在 README 中翻译并切回原文。
3. 更新、回退、停用、清除数据，再重新启用。
4. 从 ZIP 安装第三方插件，在「已安装」中管理并卸载。
5. 用本机签名测试源重跑 [057](../../057-plugin-market/acceptance.md) 的安装、下架与撤销，确认条目出现在正确标签。
6. 从旧版数据目录升级：已安装的随附插件归入内置，启用状态、设置、密钥和授权不变。

## 验收

- 两端的归类、数量、可用操作与错误说明一致。外观与动效允许不同。
- 056、057、060 的原包验收不退化。
- 真实推理未执行时如实记录，不能用模拟服务代替结论。
- `docs/README.md`、ADR、`CONTEXT.md` 与本目录状态同步。

## Comments

- 结果、修正的问题和未执行项见 [acceptance.md](../acceptance.md)。真实推理与正式程序的人工走查未执行。

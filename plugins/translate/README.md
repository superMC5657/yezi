# 基础翻译 · Translate

按目标语言翻译许可的 README 或更新日志，保留 Markdown 骨架、代码与链接目标。目标语言默认 auto，跟随叶子界面，也可以选择 zh-CN 或 en-US。

在设置中主动读取本机 Magpie 模型列表，选择并保存完整模型或路由组 ID。未选择时不执行。每次只处理本次授权的正文。模型可能出错，请与作者原文核对。

插件以当前用户权限运行。它只向本机 IPv4 回环的 Magpie 提交请求，Magpie 可按用户的设置转发到外部服务并产生费用。在 Magpie 管理上游凭据。无需在插件中填写密钥。

使用公开 YeZi SDK v2 和受管 Bun。独立安装，无需其他插件。

This plugin sends the approved text to local Magpie. It may be forwarded to a paid upstream. Choose a model or route explicitly. Check generated content against the original.

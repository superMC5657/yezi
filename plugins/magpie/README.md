# Magpie · AI 对话服务

在本机启动 Magpie，在本插件设置中读取模型列表，选择并保存模型或路由组。翻译、提炼等功能插件可以共用这一设置。上游凭据由 Magpie 管理。

模型列表与其他调用使用 `magpie-yezi`。基础翻译和要点提炼的预检与推理分别使用 `magpie-yezi-translate` 和 `magpie-yezi-digest`。在 Magpie 按应用标识配置路由时，请保留这两条规则，并允许 `magpie-yezi` 读取模型列表。

插件以当前用户权限运行。授权后，提示词与处理所需的文本会提交给本机 Magpie。它可能按你的配置转发给外部服务并产生费用。

Model discovery and other callers use `magpie-yezi`. Keep the `magpie-yezi-translate` and `magpie-yezi-digest` rules for translation and summaries. Allow `magpie-yezi` to list models.

Start Magpie locally and select a model or route in this provider’s settings. Approved prompts and text may be forwarded to a paid upstream by Magpie.

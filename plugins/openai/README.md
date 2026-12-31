# OpenAI 兼容服务 · OpenAI Compatible

直接连接支持 Chat Completions 的服务。填写 API 基础地址（含服务需要的路径，如 https://api.openai.com/v1）或完整的 /chat/completions 地址、模型 ID 和服务商提供的 API 密钥。本机免认证服务可留空密钥，例如 http://127.0.0.1:1234/v1。

打开插件开关，填写地址和密钥后点击「连接」。地址和密钥一起保存，然后通过 GET /models 读取模型列表，不发送正文，也不调用对话。从下拉菜单选择模型，或手动填写模型 ID，改完自动保存。服务不提供列表时也可以手动填写。

远程服务要求 HTTPS。不要把密钥放在地址或模型名中。密钥由叶子保存并随请求以 Bearer 方式发送。变更地址时需重新输入或清除已保存的密钥。升级、回退或卸载此插件后需重新填写。插件以当前用户权限运行，仅安装可信代码。

翻译或提炼之前请核对目标地址、模型和服务费用。服务商将收到提示词与所需文本，可能转发给其他服务。请核对生成结果。

Enter the API base URL including any version prefix, or the full Chat Completions URL, and an optional Bearer key. Turn the plugin on and choose “Connect” to save both and load the model list without running a chat. Pick a model or enter its ID manually. The choice is saved automatically. Only loopback services may use HTTP. Review the destination, forwarding policy and fees before sharing text.

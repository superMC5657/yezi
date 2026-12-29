# OpenAI 兼容服务 · OpenAI Compatible

直接连接支持 Chat Completions 的服务。填写 API 基础地址（含服务需要的路径，如 https://api.openai.com/v1）或完整的 /chat/completions 地址、模型 ID 和服务商提供的 API 密钥。本机免认证服务可留空密钥，例如 http://127.0.0.1:1234/v1。

填写地址和密钥后点击「测试连接并获取模型」，通过 GET /models 读取当前服务的模型列表。可从下拉菜单选择或手动填写模型 ID，再保存。测试只验证模型列表接口，不发送正文或调用对话。若服务不提供列表，仍可手动保存。

远程服务要求 HTTPS。不要把密钥放在地址或模型名中。密钥由叶子保存并随请求以 Bearer 方式发送。变更地址时需重新输入或清除已保存的密钥。升级、回退或卸载此插件后需重新填写。插件以当前用户权限运行，仅安装可信代码。

翻译或提炼之前请核对目标地址、模型和服务费用。服务商将收到提示词与所需文本，可能转发给其他服务。请核对生成结果。

Use “Test connection and load models” to check the models endpoint without saving or running a chat. Pick an ID or enter it manually. Enter the API base URL including any version prefix, or the full Chat Completions URL, model ID and optional Bearer key. Only loopback services may use HTTP. Review the destination, forwarding policy and fees before sharing text.

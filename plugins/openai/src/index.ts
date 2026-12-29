import { definePlugin, PluginError } from "@yezi/plugin-sdk/v2"

function object(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
}

function answer(body: unknown) {
  if (!object(body) || body.error || !Array.isArray(body.choices) || body.choices.length !== 1) {
    throw new PluginError("invalid_output")
  }
  const choice: unknown = body.choices[0]
  if (!object(choice) || !object(choice.message)) throw new PluginError("invalid_output")
  if (choice.finish_reason === "length") throw new PluginError("limit")
  const { role, content, refusal, tool_calls, function_call } = choice.message
  if ((choice.finish_reason != null && choice.finish_reason !== "stop") ||
      (role !== undefined && role !== "assistant") || refusal || function_call ||
      (tool_calls != null && (!Array.isArray(tool_calls) || tool_calls.length)) ||
      typeof content !== "string" || !content.trim()) throw new PluginError("invalid_output")
  return content
}

export default definePlugin({
  commands: {},
  provides: {
    async "ai.chat"({ settings, request, http, signal }) {
      if (signal.aborted) throw new PluginError("cancelled")
      const { model } = settings
      if (!http || typeof model !== "string" || !model.trim()) throw new PluginError("configuration_required")
      const body = await http.postJson({
        model, stream: false,
        messages: [
          { role: "system", content: request.system },
          { role: "user", content: request.input },
        ],
      })
      if (signal.aborted) throw new PluginError("cancelled")
      return answer(body)
    },
  },
})

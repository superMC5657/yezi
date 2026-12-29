import { definePlugin } from "@yezi/plugin-sdk"

export default definePlugin({
  options: {
    style({ signal }) {
      signal.throwIfAborted()
      return [{ value: "local/lines", label: "Lines" }]
    },
  },
  preflight({ settings, signal }) {
    signal.throwIfAborted()
    return settings.style === "local/lines" ? "ready" : "configuration_required"
  },
  commands: {
    echo({ input, settings, signal }) {
      signal.throwIfAborted()
      return { type: "text", content: settings.trim ? input.text.trim() : input.text }
    },
  },
})

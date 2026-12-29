import { definePlugin, PluginError } from "@yezi/plugin-sdk"

export default definePlugin({
  commands: {
    async echo({ text, signal, settings, storage, diagnostic }) {
      if (signal.aborted) throw new PluginError("cancelled")
      if (!text) throw new PluginError("invalid_input")
      const type = settings.format === "markdown" ? "markdown" : "text"
      storage.set("last_format", type)
      diagnostic("completed")
      return { type, content: text }
    },
  },
  options: {
    async format({ signal }) {
      signal.throwIfAborted()
      return ["text", "markdown"]
    },
  },
})

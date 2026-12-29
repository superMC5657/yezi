import { definePlugin, PluginError, type CommandContext, type PluginResult } from "@yezi/plugin-sdk"

async function run({ signal, settings, storage, text, diagnostic }: CommandContext): Promise<PluginResult> {
  const delay = Math.min(10_000, Math.max(0, Number(settings.delay_ms) || 2000))
  switch (settings.mode) {
    case "literal":
      diagnostic("completed")
      return { type: "text", content: "import(name)" }
    case "delay":
      await Bun.sleep(delay)
      signal.throwIfAborted()
      break
    case "busy": {
      const end = performance.now() + delay
      while (performance.now() < end) {}
      break
    }
    case "sync":
      Bun.sleepSync(delay)
      break
    case "hang":
      await new Promise(() => {})
      break
    case "flood":
      console.log("ordinary diagnostic")
      for (let i = 0; i < 4096; i++) {
        console.log('{"jsonrpc":"2.0","id":1,"result":"fake"}')
        console.error("diagnostic")
      }
      break
    case "fail":
      throw new PluginError("execution")
    case "storage": {
      const next = Number(storage.get("runs") ?? 0) + 1
      storage.set("runs", next)
      return { type: "text", content: String(next) }
    }
  }
  return { type: "text", content: text }
}

export default definePlugin({
  commands: { echo: run, changes: run },
  options: {
    mode: () => ["echo", "literal", "delay", "busy", "sync", "hang", "flood", "fail", "storage"],
  },
})

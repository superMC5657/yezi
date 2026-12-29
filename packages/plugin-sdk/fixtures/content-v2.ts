import { definePlugin, type CommandContext, type OptionsContext, PluginError } from "@yezi/plugin-sdk/v2"

// The isolated acceptance runner substitutes the ephemeral loopback port.
const base = "http://127.0.0.1:FIXTURE_PORT"
const dir = Bun.env.XDG_CONFIG_HOME
const endpoint = async () => "http://127.0.0.1:" + await Bun.file(dir + "/endpoint").text()
function clean(ctx: OptionsContext) {
  if ("input" in ctx || "text" in ctx || "source" in ctx || "permit" in ctx || "account" in ctx) throw Error()
}
async function execute({ input, signal, settings }: CommandContext) {
  if (settings.compact !== true || settings.route !== "team/A") throw Error()
  await Bun.write(dir + "/delivery", "command")
  const reply = await fetch(base + "/run", {
    method: "POST", signal, redirect: "error", body: JSON.stringify(input),
  })
  if (!reply.ok) throw new PluginError("unavailable")
  return { type: input.kind === "content.readme" ? "text" as const : "markdown" as const, content: await reply.text() }
}
export default definePlugin({
  options: {
    async route(ctx) {
      clean(ctx)
      const reply = await fetch(base + "/options", { signal: ctx.signal, redirect: "error" })
      return await reply.json() as { value: string, label: string }[]
    },
  },
  async preflight(ctx) {
    clean(ctx)
    if (ctx.settings.route !== "team/A") return "configuration_required"
    if (await endpoint() !== base) return "service_unavailable"
    const reply = await fetch(base + "/check", { signal: ctx.signal, redirect: "error" })
    return reply.ok && await endpoint() === base ? "ready" : "service_unavailable"
  },
  commands: { echo: execute, changes: execute },
})

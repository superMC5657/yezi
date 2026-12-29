import { PluginError } from "@yezi/plugin-sdk/v2"

const fallback = 3425
const maxSettings = 1024 * 1024

/** Resolve on every user action, including the last check before sending content. */
export async function gatewayPort(env: Record<string, string | undefined> = Bun.env): Promise<number> {
  const home = env.USERPROFILE || env.HOME
  const root = env.XDG_CONFIG_HOME || (home && home + "/.config")
  if (!root) return fallback
  if (!/^(?:\/(?!\/)|[A-Za-z]:[\\/])/.test(root)) throw new PluginError("unavailable")
  try {
    const bytes = await Bun.file(root + "/magpie/settings.json").slice(0, maxSettings + 1).arrayBuffer()
    if (bytes.byteLength > maxSettings) throw new PluginError("unavailable")
    const data = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes))
    if (!data || typeof data !== "object" || Array.isArray(data)) throw new PluginError("unavailable")
    if (!Object.hasOwn(data, "port")) return fallback
    if (!Number.isInteger(data.port) || data.port < 1 || data.port > 65535) throw new PluginError("unavailable")
    return data.port
  } catch (error) {
    if ((error as { code?: string }).code === "ENOENT") return fallback
    throw new PluginError("unavailable")
  }
}

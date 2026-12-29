import { PluginError, type CommandContext } from "@yezi/plugin-sdk/v2"
import { maxSourceBytes } from "./client"

export function checkInput(ctx: CommandContext, expected: CommandContext["input"]["kind"]) {
  if (ctx.signal.aborted) throw new PluginError("cancelled")
  if (typeof ctx.settings.model !== "string" || !ctx.settings.model.trim()) throw new PluginError("configuration_required")
  if (ctx.input.kind !== expected || !ctx.input.text.trim()) throw new PluginError("invalid_input")
  if (Buffer.byteLength(ctx.input.text) > maxSourceBytes) throw new PluginError("limit")
}

export function localeTarget(locale: string) {
  return /^en(-|$)/i.test(locale) ? "en-US" : "zh-CN"
}

export function structured(text: string, signal: AbortSignal): unknown {
  if (signal.aborted) throw new PluginError("cancelled")
  try {
    return JSON.parse(text)
  } catch {
    throw new PluginError("invalid_output")
  }
}

export function output(content: string) {
  if (!content.trim()) throw new PluginError("invalid_output")
  if (Buffer.byteLength(JSON.stringify({ type: "markdown", content })) > 512 * 1024) throw new PluginError("limit")
  return content
}

import { PluginError, type CommandContext, type Option, type OptionsContext, type Preflight, type PreflightContext } from "@yezi/plugin-sdk/v2"

import { Connection } from "./connection"
import type { Reply } from "./response"
import { gatewayPort } from "./port"

export interface Gateway {
  model(ctx: OptionsContext): Promise<Option[]>
  preflight(ctx: PreflightContext): Promise<Preflight>
  complete(ctx: CommandContext, system: string, source: string): Promise<string>
}

type Limits = { port?: () => Promise<number>, probeMs?: number, chatMs?: number }
type Ticket = { connection: Connection, model: string, expire: ReturnType<typeof setTimeout> }

export const maxSourceBytes = 48 * 1024
const maxRequest = 128 * 1024
const maxResponse = 512 * 1024
const maxModels = 1024 * 1024
const maxHello = 8 * 1024

function json({ status, bytes }: Reply) {
  let body
  try {
    body = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes))
  } catch {
    throw new PluginError(status === 200 ? "invalid_output" : "unavailable")
  }
  if (status !== 200 || body?.error) {
    const problem = body?.error
    if (problem?.code === "model_not_found") throw new PluginError("configuration_required")
    if (problem?.code === "context_length_exceeded" || /context (?:window|length)|too many (?:input )?tokens/i.test(problem?.message ?? "")) {
      throw new PluginError("limit")
    }
    throw new PluginError("unavailable")
  }
  return body
}

function clean(value: unknown): value is string {
  return typeof value === "string" && !!value.trim() && !/\p{Cc}/u.test(value) && Buffer.byteLength(value) <= 1024
}

function choices(body: unknown): Option[] {
  if (!body || typeof body !== "object" || !("data" in body) || !Array.isArray(body.data)) throw new PluginError("unavailable")
  const seen = new Set<string>()
  const result: Option[] = []
  for (const row of body.data) {
    if (!row || typeof row !== "object") throw new PluginError("unavailable")
    if (row.kind !== undefined && row.kind !== "chat") continue
    const value = row.id
    if (!clean(value) || seen.has(value)) throw new PluginError("unavailable")
    const label = [row.display_name, row.name].find(clean) ?? value
    result.push({ value, label })
    seen.add(value)
  }
  if (Buffer.byteLength(JSON.stringify(result)) > maxResponse) throw new PluginError("limit")
  return result
}

function answer(body: ReturnType<typeof json>): string {
  const item = Array.isArray(body?.choices) && body.choices.length === 1 ? body.choices[0] : undefined
  const msg = item?.message
  if (item?.finish_reason === "length") throw new PluginError("limit")
  if (item?.finish_reason !== "stop" || msg?.role !== "assistant" || msg.tool_calls?.length
      || msg.function_call || msg.refusal || typeof msg.content !== "string" || !msg.content.trim()) {
    throw new PluginError("invalid_output")
  }
  return msg.content
}

export function magpie(app: string, config: Limits = {}): Gateway {
  const port = config.port ?? gatewayPort
  const probeMs = config.probeMs ?? 3000
  const tickets = new WeakMap<AbortSignal, Ticket>()

  async function endpoint({ storage, settings }: OptionsContext) {
    const selected = await port()
    const previous = storage.get("endpoint_port")
    if (settings.model && previous !== undefined && previous !== selected) throw new PluginError("configuration_required")
    return selected
  }

  async function check(connection: Connection) {
    const identity = json(await connection.exchange("/api/hello", maxHello, probeMs))
    if (identity?.name !== "magpie") throw new PluginError("unavailable")
    const list = choices(json(await connection.exchange("/v1/models", maxModels, probeMs)))
    if (connection.port !== await port()) throw new PluginError("configuration_required")
    return list
  }

  function take(signal: AbortSignal) {
    const ticket = tickets.get(signal)
    if (ticket) {
      tickets.delete(signal)
      clearTimeout(ticket.expire)
    }
    return ticket
  }

  return {
    async model(ctx) {
      const { signal, storage } = ctx
      const selected = await endpoint(ctx)
      const connection = new Connection(selected, app, signal)
      try {
        const list = await check(connection)
        if (signal.aborted) throw new PluginError("cancelled")
        storage.set("endpoint_port", selected)
        return list
      } catch (error) {
        if (error instanceof PluginError && error.code === "invalid_output") throw new PluginError("unavailable")
        throw error
      } finally {
        connection.close()
      }
    },

    async preflight(ctx) {
      const { settings, signal, storage } = ctx
      take(signal)?.connection.close()
      if (!clean(settings.model)) return "configuration_required"
      let connection: Connection | undefined
      try {
        const selected = await endpoint(ctx)
        connection = new Connection(selected, app, signal)
        const list = await check(connection)
        if (!list.some(row => row.value === settings.model)) return "configuration_required"
        if (signal.aborted) throw new PluginError("cancelled")
        storage.set("endpoint_port", selected)
        // The SDK hands the same signal to the approved command. Discard abandoned checks.
        const expire = setTimeout(() => take(signal)?.connection.close(), 10_000)
        expire.unref()
        tickets.set(signal, { model: settings.model, connection, expire })
        return "ready"
      } catch (error) {
        if (error instanceof PluginError && error.code === "configuration_required") return "configuration_required"
        if (error instanceof PluginError && ["unavailable", "invalid_output"].includes(error.code)) return "service_unavailable"
        throw error
      } finally {
        if (!tickets.has(signal)) connection?.close()
      }
    },

    async complete({ settings, signal, input }, system, source) {
      const t = take(signal)
      if (!t) throw new PluginError("configuration_required")
      try {
        if (signal.aborted) throw new PluginError("cancelled")
        if (t.model !== settings.model) throw new PluginError("configuration_required")
        if (!input.text.trim() || !source.trim()) throw new PluginError("invalid_input")
        if (Buffer.byteLength(input.text) > maxSourceBytes) throw new PluginError("limit")
        const request = JSON.stringify({
          model: t.model, stream: false,
          messages: [{ role: "system", content: system }, { role: "user", content: source }],
        })
        if (Buffer.byteLength(request) > maxRequest) throw new PluginError("limit")
        if (await port() !== t.connection.port) throw new PluginError("configuration_required")
        const reply = await t.connection.exchange("/v1/chat/completions", maxResponse, config.chatMs ?? 40_000, request)
        if (signal.aborted) throw new PluginError("cancelled")
        return answer(json(reply))
      } finally {
        t.connection.close()
      }
    },
  }
}

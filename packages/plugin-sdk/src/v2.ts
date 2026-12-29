import type { Diagnostic, PluginStorage } from "./index"
export { type Diagnostic, type Json, type PluginStorage } from "./index"
export type Failure = import("./index").Failure | "limit" | "configuration_required" | "invalid_output"
  | "rate_limited" | "gateway_auth" | "gateway_timeout"

export class PluginError extends Error {
  constructor(readonly code: Failure) {
    super(code)
    this.name = "PluginError"
  }
}
export const api = 2 as const

export type SelectedApp = Readonly<{
  ref: string
  name: string
  license?: string | null
  latestVersion?: string | null
  platforms?: readonly string[] | null
}>
export type Selection = Readonly<{ kind: "catalog.selection", items: readonly SelectedApp[] }>
export type ContentInput = Readonly<{
  kind: "content.readme" | "content.changelog"
  source: Readonly<{ repo: string, language: string }>
  text: string
}>
export type Input = ContentInput | Selection
export type Option = { value: string, label: string }
export type Preflight = "ready" | "configuration_required" | "service_unavailable"
export interface OptionsContext {
  readonly locale: string
  readonly settings: Readonly<Record<string, string | boolean | undefined>>
  readonly signal: AbortSignal
  readonly storage: PluginStorage
  diagnostic(code: Diagnostic): void
}
export interface PreflightContext extends OptionsContext {
  readonly command: string
  /** Host-bound caller ID for loopback chat providers only. */
  readonly consumer?: string
}
export type ChatRequest = Readonly<{ system: string, input: string }>
export interface ChatClient { chat(request: ChatRequest): Promise<string> }
export interface ChatContext extends OptionsContext {
  /** Same loopback caller as the approved preflight. */
  readonly consumer?: string
  readonly request: ChatRequest
  /** Single POST to the user-configured address. The host attaches the credential. */
  readonly http?: { postJson(body: Record<string, unknown>): Promise<unknown> }
}
export interface CommandContext<I extends Input = ContentInput> extends OptionsContext {
  readonly input: I
  /** Available to content commands declaring ai.chat. One request per invocation. */
  readonly ai?: ChatClient
}
export type TableResult = {
  type: "table"
  columns: { key: string, title: string }[]
  rows: { ref: string, cells: Record<string, string | null> }[]
}
export type PluginResult<I extends Input = Input> =
  | { type: "text", content: string }
  | (I extends Selection ? TableResult : { type: "markdown", content: string })

type Awaitable<T> = T | Promise<T>
export interface Plugin<I extends Input = ContentInput> {
  provides?: { "ai.chat": (context: ChatContext) => Awaitable<string> }
  commands: Record<string, (context: CommandContext<I>) => Awaitable<PluginResult<I>>>
  options?: Record<string, (context: OptionsContext) => Awaitable<Option[]>>
  preflight?: (context: PreflightContext) => Awaitable<Preflight>
}

export function definePlugin<I extends Input = ContentInput>(plugin: Plugin<I>): Plugin<I> {
  return plugin
}

/** Public YeZi plugin API. A plugin exports one definition as its default ESM export. */
export const api = 1 as const

export type Json = null | boolean | string | number | Json[] | { [key: string]: Json }
export type Diagnostic = "started" | "completed" | "cancelled" | "invalid_input" | "unavailable"
export type Failure = "invalid_input" | "unavailable" | "cancelled" | "storage" | "execution"

export class PluginError extends Error {
  constructor(readonly code: Failure) {
    super(code)
    this.name = "PluginError"
  }
}

/** Store small preferences only. Never persist text, results or credentials. */
export interface PluginStorage {
  get(key: string): Json | undefined
  set(key: string, value: Json): void
  delete(key: string): void
}

export interface OptionsContext {
  readonly locale: string
  readonly settings: Readonly<Record<string, string>>
  readonly signal: AbortSignal
  readonly storage: PluginStorage
  diagnostic(code: Diagnostic): void
}

export interface CommandContext extends OptionsContext {
  readonly text: string
  readonly source: {
    readonly repo: string
    readonly kind: "readme" | "changelog"
    readonly language: string
  }
}

export type PluginResult = { type: "text" | "markdown", content: string }
type Awaitable<T> = T | Promise<T>
export interface Plugin {
  commands: Record<string, (context: CommandContext) => Awaitable<PluginResult>>
  options?: Record<string, (context: OptionsContext) => Awaitable<string[]>>
}

export function definePlugin<T extends Plugin>(plugin: T): T {
  return plugin
}

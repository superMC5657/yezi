import type { CommandContext, Diagnostic, Json, OptionsContext } from "./index"

/** Fresh in-memory storage and closed diagnostic vocabulary for author tests. */
export function mockOptions(overrides: Partial<OptionsContext> = {}): OptionsContext {
  const data = new Map<string, Json>()
  return {
    settings: {},
    locale: "zh-CN",
    signal: new AbortController().signal,
    storage: {
      get: key => structuredClone(data.get(key)),
      set: (key, value) => { data.set(key, structuredClone(value)) },
      delete: key => { data.delete(key) },
    },
    diagnostic(_code: Diagnostic) {},
    ...overrides,
  }
}

export function mockCommand(overrides: Partial<CommandContext> = {}): CommandContext {
  return {
    ...mockOptions(),
    text: "Example README",
    source: { repo: "example/project", kind: "readme", language: "en" },
    ...overrides,
  }
}

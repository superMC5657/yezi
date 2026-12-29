import { mockOptions as base } from "./testing"
import type { CommandContext, OptionsContext, PreflightContext, Selection } from "./v2"

export function mockOptions(overrides: Partial<OptionsContext> = {}): OptionsContext {
  return { ...base(), ...overrides }
}
export function mockPreflight(command: string, overrides: Partial<OptionsContext> = {}): PreflightContext {
  return { ...mockOptions(overrides), command }
}
export function mockCommand(overrides: Partial<CommandContext> = {}): CommandContext {
  return {
    ...mockOptions(),
    input: { kind: "content.readme", text: "Example README", source: { repo: "example/project", language: "en" } },
    ...overrides,
  }
}
export function mockSelection(items: Selection["items"], overrides: Partial<OptionsContext> = {}): CommandContext<Selection> {
  return { ...mockOptions(overrides), input: { kind: "catalog.selection", items } }
}

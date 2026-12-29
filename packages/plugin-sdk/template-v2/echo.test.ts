import { expect, test } from "bun:test"
import { mockCommand, mockOptions, mockPreflight } from "@yezi/plugin-sdk/testing"
import plugin from "./src/index"

test("options and preflight have no input", async () => {
  expect(mockOptions()).not.toHaveProperty("input")
  expect(mockPreflight("echo")).not.toHaveProperty("input")
  expect(await plugin.options!.style(mockOptions())).toEqual([{ value: "local/lines", label: "Lines" }])
  expect(await plugin.preflight!(mockPreflight("echo"))).toBe("configuration_required")
})

test("echo returns approved text and respects cancellation", async () => {
  const context = mockCommand({ settings: { trim: true }, input: {
    kind: "content.readme", source: { repo: "example/demo", language: "en" }, text: " Hi "
  } })
  expect(await plugin.commands.echo(context)).toEqual({ type: "text", content: "Hi" })
  expect(() => plugin.commands.echo(mockCommand({ signal: AbortSignal.abort() }))).toThrow()
})

import { test, expect } from "bun:test"
import { mockCommand } from "@yezi/plugin-sdk/v2/testing"
import plugin from "../src"

test("uses the injected chat capability without model settings", async () => {
  let calls = 0
  const result = await plugin.commands["digest-readme"](mockCommand({
    ai: { async chat({ system, input }) {
      expect(system).toBeTruthy()
      calls++
      return JSON.stringify({purpose: input, capabilities: [], requirements: []})
    } },
  }))
  expect(result.content).toBe("Example README")
  expect(calls).toBe(1)
  expect(plugin.options).toBeUndefined()
  expect(plugin.preflight).toBeUndefined()
})

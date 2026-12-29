import { test, expect } from "bun:test"
import { mockOptions, mockPreflight } from "@yezi/plugin-sdk/v2/testing"
import { create } from "../src/plugin"
import { fakeGateway } from "../../tests/support"

test("digest has an independent model choice and checks it without content", async () => {
  const gateway = fakeGateway("digest/group")
  const plugin = create(gateway)
  const ctx = mockOptions()
  const options = await plugin.options!.model(ctx)
  expect(ctx.settings.model).toBeUndefined()
  expect(options).toEqual([{ label: "Shared", value: "digest/group" }])
  const check = (model?: string) => plugin.preflight!(mockPreflight("digest-readme", { settings: { model } }))
  expect(await check()).toBe("configuration_required")
  expect(await check("other/group")).toBe("configuration_required")
  expect(await check(options[0].value)).toBe("ready")
})

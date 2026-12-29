import { expect, test } from "bun:test"
import { mockOptions } from "@yezi/plugin-sdk/v2/testing"
import plugin from "../src"

const run = plugin.provides!["ai.chat"]
const request = { system: "Translate", input: "Example" }
const base = { ...mockOptions({ settings: { model: "custom/chat" } }), request }

test("sends one non-streaming completion and keeps structured content intact", async () => {
  const calls: object[] = []
  const content = '[{"id":0,"text":"例子"}]'
  expect(await run({ ...base, http: { async postJson(body) {
    calls.push(body)
    return { choices: [{ message: { role: "assistant", content }, finish_reason: "stop" }] }
  } } })).toBe(content)
  expect(calls).toEqual([{ model: "custom/chat", stream: false, messages: [
    { role: "system", content: "Translate" }, { role: "user", content: "Example" },
  ] }])
})

test("rejects partial, empty, unsafe or malformed replies", async () => {
  for (const choice of [null, {}, { message: { content: "" } }, { message: { content: "text", tool_calls: [{}] } },
    { message: { content: "text", role: "user" } }, { message: { content: "text" }, finish_reason: "content_filter" }]) {
    await expect(run({ ...base, http: { postJson: async () => ({ choices: [choice] }) } }))
      .rejects.toMatchObject({ code: "invalid_output" })
  }
  await expect(run({ ...base, http: { postJson: async () => ({ choices: [{ message: { content: "part" }, finish_reason: "length" }] }) } }))
    .rejects.toMatchObject({ code: "limit" })
})

test("missing model and cancellation cannot produce a result", async () => {
  const controller = new AbortController()
  let posts = 0
  const http = { async postJson() {
    posts++
    controller.abort()
    return { choices: [{ message: { content: "late" } }] }
  } }
  await expect(run({ ...base, settings: {}, http })).rejects.toMatchObject({ code: "configuration_required" })
  expect(posts).toBe(0)
  await expect(run({ ...base, signal: controller.signal, http })).rejects.toMatchObject({ code: "cancelled" })
  expect(posts).toBe(1)
})

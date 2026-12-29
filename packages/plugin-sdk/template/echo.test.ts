import { expect, test } from "bun:test"
import { PluginError } from "@yezi/plugin-sdk"
import { mockCommand, mockOptions } from "@yezi/plugin-sdk/testing"
import plugin from "./src/index"

test("echo returns text and only stores the format", async () => {
  const context = mockCommand({ text: "Hello" })
  expect(await plugin.commands.echo(context)).toEqual({ type: "text", content: "Hello" })
  expect(context.storage.get("last_format")).toBe("text")
})

test("options receive no document", async () => {
  const context = mockOptions()
  expect(context).not.toHaveProperty("text")
  expect(await plugin.options.format(context)).toEqual(["text", "markdown"])
})

test("failure and cancellation use stable categories", async () => {
  const run = plugin.commands.echo
  await expect(run(mockCommand({ text: "" }))).rejects.toBeInstanceOf(PluginError)
  await expect(run(mockCommand({ signal: AbortSignal.abort() }))).rejects.toMatchObject({ code: "cancelled" })
})

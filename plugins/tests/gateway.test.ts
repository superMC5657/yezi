import { expect, test } from "bun:test"
import { mockCommand, mockOptions, mockPreflight } from "@yezi/plugin-sdk/v2/testing"
import { magpie } from "../magpie/src/client"
import plugin from "../magpie/src"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { loopback } from "./loopback"

const app = "magpie-yezi-translate"

test("the provider keeps each official application's Magpie route across preflight and chat", async () => {
  using server = loopback()
  const root = mkdtempSync(join(tmpdir(), "yezi-magpie-"))
  const saved = Bun.env.XDG_CONFIG_HOME
  try {
    await Bun.write(join(root, "magpie", "settings.json"), JSON.stringify({ port: server.port }), { createPath: true })
    Bun.env.XDG_CONFIG_HOME = root
    await plugin.options!.model(mockOptions())
    expect(server.requests.map(r => r.authorization)).toEqual(["Bearer magpie-yezi", "Bearer magpie-yezi"])
    for (const [consumer, expected] of [
      ["dev.yezi.translate", "magpie-yezi-translate"], ["dev.yezi.digest", "magpie-yezi-digest"],
      ["example.other", "magpie-yezi"],
    ]) {
      const ctx = { ...mockOptions({ settings: { model: "team.group" } }), consumer }
      expect(await plugin.preflight!({ ...ctx, command: "ai.chat" })).toBe("ready")
      expect(await plugin.provides!["ai.chat"]({ ...ctx, request: { system: "test", input: "sample" } })).toBe("done")
      const calls = server.requests.slice(-3)
      expect(calls.map(r => r.path)).toEqual(["/api/hello", "/v1/models", "/v1/chat/completions"])
      expect(calls.every(r => r.authorization === "Bearer " + expected)).toBe(true)
    }
  } finally {
    if (saved === undefined) delete Bun.env.XDG_CONFIG_HOME
    else Bun.env.XDG_CONFIG_HOME = saved
    rmSync(root, { recursive: true, force: true })
  }
})

const configured = (model = "team.group", controller = new AbortController()) => {
  const preflight = mockPreflight("translate-readme", { signal: controller.signal, settings: { model } })
  return { preflight, command: mockCommand({ signal: controller.signal, settings: { model } }) }
}

test("read options only on demand, preserve distinct IDs and never use the system proxy", async () => {
  using server = loopback()
  using proxy = loopback()
  const vars = ["HTTP_PROXY", "http_proxy", "NO_PROXY", "no_proxy"]
  const saved = vars.map(k => Bun.env[k])
  try {
    for (const key of vars) Bun.env[key] = key.toLowerCase() === "no_proxy" ? "" : "http://127.0.0.1:" + proxy.port
    const api = magpie(app, { port: async () => server.port })
    expect(server.requests).toHaveLength(0)
    const ctx = mockOptions()
    expect(await api.model(ctx)).toEqual([
      { value: "org/one/A", label: "Shared" }, { value: "team.group", label: "Shared" },
    ])
    expect(ctx.settings).not.toHaveProperty("model")
    expect(server.requests.map(r => r.path)).toEqual(["/api/hello", "/v1/models"])
    expect(server.requests.every(r => r.method === "GET" && !r.body)).toBe(true)
    expect(server.requests[1].client).toEqual(server.requests[0].client)
    expect(proxy.requests).toHaveLength(0)
  } finally {
    vars.forEach((k, i) => { if (saved[i] === undefined) delete Bun.env[k]; else Bun.env[k] = saved[i] })
  }
})

test("one verified connection belongs to one check and at most one inference", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port })
  const { preflight, command } = configured()
  await expect(api.complete(command, "instruction", "source")).rejects.toMatchObject({ code: "configuration_required" })
  expect(await api.preflight(preflight)).toBe("ready")
  expect(server.requests).toHaveLength(2)
  expect(await api.complete(command, "instruction", "source")).toBe("done")
  await expect(api.complete(command, "instruction", "source")).rejects.toMatchObject({ code: "configuration_required" })
  expect(new Set(server.requests.map(r => r.client)).size).toBe(1)
  expect(server.requests.map(r => r.path)).toEqual(["/api/hello", "/v1/models", "/v1/chat/completions"])
  expect(server.requests.every(r => r.authorization === "Bearer " + app)).toBe(true)
  expect(server.requests.slice(0, 2).every(r => r.body === "")).toBe(true)
  expect(JSON.parse(server.requests[2].body)).toEqual({
    model: "team.group", stream: false,
    messages: [{ role: "system", content: "instruction" }, { role: "user", content: "source" }],
  })
})

test("checks refuse stale endpoints, closed connections and invalid service responses", async () => {
  using server = loopback()
  using changed = loopback()
  let port = server.port
  const api = magpie(app, { port: async () => port })
  for (const hello of [
    () => new Response("not JSON"),
    () => Response.json({ name: "unrelated" }),
    () => Response.redirect("http://127.0.0.1:" + changed.port + "/api/hello", 302),
    () => Response.json({ name: "magpie" }, { headers: { Connection: "close" } }),
  ]) {
    server.routes.hello = hello
    expect(await api.preflight(configured().preflight)).toBe("service_unavailable")
  }
  server.routes.hello = () => Response.json({ name: "magpie" })
  const { preflight, command } = configured()
  expect(await api.preflight(preflight)).toBe("ready")
  port = changed.port
  await expect(api.complete(command, "instruction", "sensitive")).rejects.toMatchObject({ code: "configuration_required" })
  expect(changed.requests).toHaveLength(0)
  expect(server.requests.filter(r => r.method === "POST")).toHaveLength(0)
  port = server.port
  await server.stop()
  expect(await api.preflight(configured().preflight)).toBe("service_unavailable")
})

test("handle empty, changed and duplicate IDs without silently switching", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port })
  expect(await api.preflight(mockPreflight("translate-readme"))).toBe("configuration_required")
  expect(server.requests).toHaveLength(0)
  const ctx = configured("org/one/A")
  server.routes.models = () => Response.json({ data: [] })
  expect(await api.model(mockOptions())).toEqual([])
  expect(await api.preflight(ctx.preflight)).toBe("configuration_required")
  server.routes.models = () => Response.json({ data: [{ id: "org/one/B" }] })
  expect(await api.preflight(ctx.preflight)).toBe("configuration_required")
  expect(ctx.preflight.settings.model).toBe("org/one/A")
  await expect(api.complete(ctx.command, "i", "u")).rejects.toMatchObject({ code: "configuration_required" })
  server.routes.models = () => Response.json({ data: [{ id: "org/one/A" }, { id: "org/one/A" }] })
  await expect(api.model(mockOptions())).rejects.toMatchObject({ code: "unavailable" })
  expect(server.requests.filter(r => r.method === "POST")).toHaveLength(0)
})

test("a checked group is sent unchanged even when its upstream membership changes", async () => {
  using server = loopback()
  const api = magpie("magpie-yezi-digest", { port: async () => server.port })
  let member = "private/alpha"
  server.routes.models = () => Response.json({ data: [{ id: "team.group", members: [member] }] })
  expect(await api.model(mockOptions())).toEqual([{ value: "team.group", label: "team.group" }])
  member = "private/beta"
  const ctx = configured()
  expect(await api.preflight(ctx.preflight)).toBe("ready")
  await api.complete(ctx.command, "i", "u")
  const chat = server.requests.at(-1)!
  expect(chat.authorization).toBe("Bearer magpie-yezi-digest")
  expect(JSON.parse(chat.body).model).toBe("team.group")
  expect(chat.body).not.toContain("private/")
})

test("cancellation during the last option check and a port change never deliver stale choices", async () => {
  using server = loopback()
  const ctrl = new AbortController()
  let reads = 0
  const api = magpie(app, { port: async () => {
    if (++reads === 2) ctrl.abort()
    return server.port
  } })
  await expect(api.model(mockOptions({ signal: ctrl.signal }))).rejects.toMatchObject({ code: "cancelled" })
  const moved = magpie(app, { port: async () => ++reads % 2 ? server.port : 3425 })
  await expect(moved.model(mockOptions())).rejects.toMatchObject({ code: "configuration_required" })
})

test("credentials, quota, timeout and context errors remain local categories, with no replays", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port })
  for (const [status, code] of [[401, "gateway_auth"], [403, "gateway_auth"], [429, "rate_limited"],
    [500, "unavailable"], [503, "unavailable"], [504, "gateway_timeout"], [413, "limit"], [400, "limit"]] as const) {
    const ctx = configured()
    const before = server.requests.length
    server.routes.chat = () => Response.json({ error: {
      code: status === 400 ? "context_length_exceeded" : "failure", message: "DO_NOT_ECHO",
    } }, { status })
    expect(await api.preflight(ctx.preflight)).toBe("ready")
    await expect(api.complete(ctx.command, "i", "u")).rejects.toMatchObject({ code, message: code })
    expect(server.requests.length - before).toBe(3)
  }
  server.routes.models = () => new Response("DO_NOT_ECHO", { status: 401 })
  await expect(api.preflight(configured().preflight)).rejects.toMatchObject({ code: "gateway_auth" })
})

test("reject truncated, unusable, very large or tool-bearing replies", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port })
  for (const [reason, content, extra, code] of [
    ["length", "part", {}, "limit"], ["stop", "  ", {}, "invalid_output"], ["stop", "abc", { tool_calls: [{}] }, "invalid_output"],
    ["stop", "text", { refusal: "no" }, "invalid_output"], ["stop", "文".repeat(180000), {}, "limit"],
    ["tool_calls", "", {}, "invalid_output"], [undefined, "text", {}, "invalid_output"],
  ] as const) {
    const ctx = configured()
    server.routes.chat = () => Response.json({ choices: [{ finish_reason: reason, message: { role: "assistant", content, ...extra } }] })
    expect(await api.preflight(ctx.preflight)).toBe("ready")
    await expect(api.complete(ctx.command, "i", "u")).rejects.toMatchObject({ code })
  }
})

test("empty, oversized and changed-model requests stop before the first POST", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port })
  for (const [text, payload, model, code] of [
    ["", "source", "team.group", "invalid_input"], ["文".repeat(45000), "short", "team.group", "limit"],
    ["short", "x".repeat(128 * 1024), "team.group", "limit"], ["short", "source", "other", "configuration_required"],
  ]) {
    const ctx = configured()
    expect(await api.preflight(ctx.preflight)).toBe("ready")
    await expect(api.complete({ ...ctx.command, settings: { model } }, text, payload))
      .rejects.toMatchObject({ code })
  }
  expect(server.requests.every(r => r.method === "GET")).toBe(true)
})

test("pending requests time out or abort, late replies cannot produce a second command", async () => {
  using server = loopback()
  const api = magpie(app, { port: async () => server.port, chatMs: 65 })
  for (const cancel of [true, false]) {
    const controller = new AbortController()
    const ctx = configured("team.group", controller)
    expect(await api.preflight(ctx.preflight)).toBe("ready")
    server.routes.chat = async () => {
      if (cancel) controller.abort()
      await Bun.sleep(160)
      return new Response("late")
    }
    await expect(api.complete(ctx.command, "i", "u")).rejects.toMatchObject({ code: cancel ? "cancelled" : "gateway_timeout" })
    await expect(api.complete(ctx.command, "i", "u")).rejects.toMatchObject({ code: "configuration_required" })
  }
  expect(server.requests.filter(r => r.method === "POST")).toHaveLength(2)
})

test("an explicitly selected route cannot silently move to a new endpoint with the same ID", async () => {
  using original = loopback()
  using other = loopback()
  let port = original.port
  const client = magpie(app, { port: async () => port })
  const { storage } = mockOptions()
  await client.model(mockOptions({ storage }))
  port = other.port
  const { preflight, command } = configured()
  expect(await client.preflight({ ...preflight, storage })).toBe("configuration_required")
  expect(other.requests).toHaveLength(0)
  await client.model(mockOptions({ storage }))
  expect(await client.preflight({ ...preflight, storage })).toBe("ready")
  await client.complete({ ...command, storage }, "i", "u")
  expect(other.requests.filter(r => r.method === "POST")).toHaveLength(1)
  expect(original.requests.filter(r => r.method === "POST")).toHaveLength(0)
})

test("an option refresh on another endpoint cannot carry over a configured model", async () => {
  using a = loopback()
  using b = loopback()
  let port = a.port
  const api = magpie(app, { port: async () => port })
  const ctx = mockOptions()
  await api.model(ctx)
  port = b.port
  await expect(api.model({ ...ctx, settings: { model: "team.group" } })).rejects.toMatchObject({ code: "configuration_required" })
  expect(b.requests).toHaveLength(0)
  expect(await api.model(ctx)).toHaveLength(2)
})

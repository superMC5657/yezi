import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { parseManifest } from "../tools/manifest"

const fixture = (name: string) => readFileSync(join(import.meta.dir, "../../../tests/fixtures/plugins", name + ".json"), "utf8")
const manifest = JSON.parse(fixture("valid"))
test("selection packages declare separate fields and result types", () => {
  expect(parseManifest(fixture("selection-v2")).requires).toContain("catalog.selection")
  expect(parseManifest(fixture("licenses-v2")).requires).toEqual(["catalog.selection", "result.text"])
})

test("v2 declares distinct content results, a boolean and a loopback dependency", () => {
  const m = parseManifest(fixture("content-v2"))
  expect(m.api).toBe(2)
  expect(m.settings[2].default).toBe(false)
})

test("Rust and SDK fixtures accept additive metadata and reject an unknown API", () => {
  expect(parseManifest(fixture("valid")).version).toBe("1.0.0")
  expect(() => parseManifest(fixture("invalid"))).toThrow("API")
  expect(() => parseManifest(fixture("valid").replace('"id"', '"\\u0069d":"other.echo","id"'))).toThrow("duplicate")
})

test("internal hello fixtures distinguish IPC version from API and package version", () => {
  const hello = { jsonrpc: "2.0", id: 1, method: "hello", params: { ipc: 2 } }
  expect(JSON.parse(fixture("rpc-valid"))).toEqual(hello)
  expect(JSON.parse(fixture("rpc-invalid"))).not.toEqual(hello)
})

const option = { id: "style", title: "Style", kind: "enum", options: ["one", "two"], default: "one" }
test("valid external declaration and fixed choices", () => {
  const m = parseManifest(JSON.stringify({
    ...manifest, purpose: "Send text", forwarding: true, paid: true,
    permissions: { content: ["readme"], network: ["https://example.org"] },
    settings: [option],
  }))
  expect(m.settings[0].default).toBe("one")
})

test.each([
  { requires: ["next"] },
  { permissions: { content: ["readme"], network: ["https://:bad"] }, purpose: "Send text" },
  { id: "single" },
  { id: "example.CON" },
  { id: "example.prototype" },
  { version: "v1.2.3" },
  { version: "01.2.3" },
  { entry: "index.exe" },
  { permissions: { content: ["changelog"], network: [] } },
  { permissions: { content: ["readme"], network: [], filesystem: true } },
  { permissions: { content: ["readme"], network: ["https://example.org"] } },
  { permissions: { content: ["readme"], network: ["https://token@example.org"] }, purpose: "test" },
  { commands: [...manifest.commands, ...manifest.commands] },
  { commands: [{ ...manifest.commands[0], location: "app.settings" }] },
  { settings: [option, option] },
  { settings: [{ ...option, default: "three" }] },
  { settings: [{ ...option, kind: "text" }] },
  { settings: [{ ...option, kind: "secret" }] },
  { settings: [{ ...option, password: true }] },
])("rejects invalid manifest %#", change => {
  expect(() => parseManifest(JSON.stringify({ ...manifest, ...change }))).toThrow()
})

test.each(JSON.parse(fixture("invalid-combinations")) as [string, string, unknown][])(
  "shared rejection %s %s %#", (name, pointer, value) => {
    const row = JSON.parse(fixture(name))
    const keys = pointer.slice(1).split("/")
    const key = keys.pop()!
    keys.reduce((r, k) => r[k], row)[key] = value
    expect(() => parseManifest(JSON.stringify(row))).toThrow()
  },
)

test("localized v2 display labels are optional and cannot introduce new setting values", () => {
  expect(parseManifest(fixture("content-v2")).settings[1].options).toEqual(["plain", "short"])
})

test("chat providers and consumers have disjoint roles and data scopes", () => {
  const m = JSON.parse(fixture("content-v2"))
  const provider = { ...m, commands: [], settings: [], provides: ["ai.chat"], requires: ["network.loopback"] }
  const parse = (row: object) => parseManifest(JSON.stringify(row))
  expect(parse(provider).provides).toEqual(["ai.chat"])
  for (const provides of [[], null, ["ai.chat", "ai.chat"], ["unknown"]]) {
    expect(() => parse({ ...provider, provides })).toThrow()
  }
  expect(() => parse({ ...provider, commands: m.commands })).toThrow()
  expect(() => parse({ ...provider, requires: ["ai.chat", "network.loopback"] })).toThrow()
  expect(() => parse({ ...m, requires: [...m.requires, "ai.chat"] })).toThrow()
  const selection = JSON.parse(fixture("selection-v2"))
  expect(() => parse({ ...selection, requires: [...selection.requires, "ai.chat"] })).toThrow()
})

test("a configured endpoint requires a provider, a relative path and a required URL field", () => {
  const m = { ...JSON.parse(fixture("content-v2")), commands: [], provides: ["ai.chat"],
    requires: ["network.endpoint"], settings: [{ id: "endpoint", kind: "text", title: "URL", required: true }] }
  const parse = (path: string, extra = {}) => parseManifest(JSON.stringify({
    ...m, permissions: { network: [{ kind: "endpoint", path }] }, ...extra,
  }))
  expect(parse("chat/completions").requires).toEqual(["network.endpoint"])
  for (const path of ["", "/chat", "../route", "https://example.org", "foo?key=x"]) expect(() => parse(path)).toThrow()
  expect(() => parse("chat", { settings: [] })).toThrow()
  expect(() => parse("chat", { requires: [] })).toThrow()
  expect(() => parse("chat", { provides: [] })).toThrow()
})

test("model discovery requires a distinct relative path, capability and editable model", () => {
  const endpoint = { id: "endpoint", kind: "text", title: "URL", required: true }
  const parse = (models_path: string, extra = {}) => parseManifest(JSON.stringify({
    ...JSON.parse(fixture("content-v2")), commands: [], provides: ["ai.chat"],
    requires: ["network.endpoint", "network.models"],
    settings: [endpoint, { id: "model", kind: "text", title: "Model", required: true }],
    permissions: { network: [{ kind: "endpoint", path: "chat/completions", models_path }] }, ...extra,
  }))
  expect(parse("models").requires).toContain("network.models")
  for (const path of ["", "/models", "../models", "chat/completions", "https://example.org"]) {
    expect(() => parse(path)).toThrow()
  }
  expect(() => parse("models", { settings: [endpoint] })).toThrow()
  expect(() => parse("models", { requires: ["network.endpoint"] })).toThrow()
})

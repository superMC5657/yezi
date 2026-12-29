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

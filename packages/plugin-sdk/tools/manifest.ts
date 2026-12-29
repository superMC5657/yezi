import { valid } from "semver"
import { api } from "../src/index"

type Row = Record<string, unknown>
type Named = { id: string, title: string, title_en?: string }
export interface Manifest {
  id: string
  version: string
  api: typeof api
  name: string
  entry: "index.js"
  permissions: { content: ("readme" | "changelog")[], network: string[] }
  commands: (Named & { location: string })[]
  settings: (Named & { kind: "text" | "enum" | "dynamic", default?: string, options?: string[] })[]
}

function check(condition: unknown, field: string): asserts condition {
  if (!condition) throw new Error("Invalid plugin.json: " + field)
}

function record(value: unknown): value is Row {
  return !!value && typeof value === "object" && !Array.isArray(value)
}

function key(value: unknown): value is string {
  return typeof value === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(value)
    && value !== "constructor" && value !== "prototype"
}

function label(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0
    && Buffer.byteLength(value) <= 256 && !/\p{Cc}/u.test(value)
}

function distinct(items: unknown): items is string[] {
  return Array.isArray(items) && items.every(x => typeof x === "string")
    && new Set(items).size === items.length
}

function named(rows: unknown, field: string): asserts rows is Row[] {
  check(Array.isArray(rows) && rows.every(record), field)
  check(rows.every(row => key(row.id) && label(row.title) &&
    (row.title_en === undefined || label(row.title_en))), field + " titles or IDs")
  check(distinct(rows.map(row => row.id)), field + " duplicate ID")
}

// JSON.parse keeps only the last member. Check names in each object,
// including escaped names, before accepting the parsed structure.
function rejectDuplicates(text: string) {
  const stack: Set<string>[] = []
  for (const [token, member] of text.matchAll(/"(?:\\.|[^"\\])*"(\s*:)?|[{}]/g)) {
    if (token === "{") stack.push(new Set())
    if (token === "}") stack.pop()
    if (member) {
      const name = JSON.parse(token.slice(0, -member.length))
      const keys = stack.at(-1)!
      check(!keys.has(name), "duplicate key " + name)
      keys.add(name)
    }
  }
}

export function parseManifest(text: string): Manifest {
  const m: unknown = JSON.parse(text)
  rejectDuplicates(text)
  check(record(m), "object expected")
  check(m.api === api, "unsupported API, expected " + api)
  check(m.requires === undefined || (Array.isArray(m.requires) && !m.requires.length), "unsupported requirement")
  check(typeof m.id === "string" && m.id.includes(".") && m.id.length <= 128 && m.id.split(".").every(key), "id")
  check(label(m.name) && (m.name_en === undefined || label(m.name_en)), "name")
  check(typeof m.version === "string" && /^\d/.test(m.version) && m.version === m.version.trim() && valid(m.version), "version")
  check(m.entry === "index.js", "entry")
  for (const k of ["publisher", "purpose"]) check(m[k] === undefined || typeof m[k] === "string", k)
  for (const k of ["forwarding", "paid"]) check(m[k] === undefined || typeof m[k] === "boolean", k)

  const permissions = m.permissions
  check(record(permissions) && Object.keys(permissions).length === 2, "permissions")
  const { network, content } = permissions
  check(distinct(content) && content.every(v => v === "readme" || v === "changelog"), "content")
  check(distinct(network) && network.every(url => /^https:\/\/[^\s@?#]+$/.test(url) && URL.canParse(url)), "network")
  check(!network.length || label(m.purpose), "purpose")
  named(m.commands, "commands")
  check(m.commands.length && m.commands.every(c => content.some(k => c.location === "app." + k + ".actions")), "command location")
  named(m.settings, "settings")
  for (const s of m.settings) {
    check(Object.keys(s).every(k => ["id", "title", "title_en", "kind", "default", "options"].includes(k)), "setting field")
    const value = s.default === undefined ? "" : s.default
    check(typeof value === "string" && Buffer.byteLength(value) <= 1024 && !/\p{Cc}/u.test(value), "setting default")
    const choices = s.options === undefined ? [] : s.options
    check(distinct(choices) && choices.every(label), "setting choices")
    if (s.kind === "enum") check(choices.includes(value), "enum default")
    else check((s.kind === "text" || s.kind === "dynamic") && !choices.length, "setting kind")
  }
  return m as unknown as Manifest
}

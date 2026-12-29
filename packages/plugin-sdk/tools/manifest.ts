import { valid } from "semver"

type Row = Record<string, unknown>
type Named = { id: string, title: string, title_en?: string }
export interface Manifest {
  id: string
  version: string
  api: 1 | 2
  name: string
  purpose_en?: string
  entry: "index.js"
  permissions: { content?: ("readme" | "changelog")[], network: (string | { kind: "endpoint", path: string, models_path?: string } | { kind: "loopback", service: string, host: "127.0.0.1" })[] }
  requires?: string[]
  provides?: ["ai.chat"]
  commands: (Named & { location: string, input?: {kind: string, fields?: string[], min?: number, max?: number}, result?: "markdown" | "text" | "table" })[]
  settings: (Named & { kind: "text" | "enum" | "dynamic" | "boolean", required?: boolean, default?: string | boolean, options?: string[], option_labels?: Record<string,{title:string,title_en?:string}> })[]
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

function fields(row: Row, allowed: string[], name: string) {
  check(Object.keys(row).every(k => allowed.includes(k)), name + " field")
}

function validateV1(m: Row, permissions: Row, commands: Row[]) {
  check(!("provides" in m), "provides")
  check(m.requires === undefined || (Array.isArray(m.requires) && !m.requires.length), "unsupported requirement")
  fields(permissions, ["network", "content"], "permissions")
  const { network, content } = permissions
  check(distinct(content) && content.every(v => v === "readme" || v === "changelog"), "content")
  check(distinct(network) && network.every(url => /^https:\/\/[^\s@?#]+$/.test(url) && URL.canParse(url)), "network")
  check(!network.length || label(m.purpose), "purpose")
  check(commands.every(c => !("input" in c || "result" in c)
    && content.some(k => c.location === "app." + k + ".actions")), "command location")
}

function validateV2(m: Row, permissions: Row, commands: Row[], settings: Row[]) {
  check(!("content" in permissions), "API v2 uses command input")
  fields(m, ["api", "id", "entry", "name", "name_en", "version", "publisher", "purpose", "purpose_en", "paid",
    "forwarding", "commands", "requires", "provides", "permissions", "settings"], "manifest")
  check(distinct(m.requires), "requires")
  check((m.purpose_en === undefined || label(m.purpose_en)) && label(m.purpose) && (m.publisher === undefined || label(m.publisher))
    && typeof m.forwarding === "boolean" && typeof m.paid === "boolean", "risk declarations")
  fields(permissions, ["network"], "permissions")
  const { network } = permissions
  check(Array.isArray(network) && network.length <= 1, "network")
  const used = new Set<string>()
  const provides = m.provides === undefined ? [] : m.provides
  check(distinct(provides) && provides.every(c => c === "ai.chat"), "provides")
  check((provides.length === 1) === (commands.length === 0), "provider commands")
  if (m.requires.includes("ai.chat")) {
    check(!provides.length && !network.length && !m.forwarding && !m.paid
      && commands.every(c => record(c.input) && c.input.kind !== "catalog.selection"), "ai.chat scope")
    used.add("ai.chat")
  }
  for (const s of network) {
    if (record(s) && s.kind === "endpoint") {
      fields(s, ["kind", "path", "models_path"], "endpoint")
      check(provides.length && typeof s.path === "string" && s.path.length <= 128 && s.path.split("/").every(key)
        && settings.some(f => f.id === "endpoint" && f.kind === "text" && f.required), "endpoint")
      if (s.models_path !== undefined) {
        check(typeof s.models_path === "string" && s.models_path.length <= 128 && s.models_path.split("/").every(key)
          && s.models_path !== s.path && settings.some(f => f.id === "model" && f.kind === "text"), "models_path")
        used.add("network.models")
      }
      used.add("network.endpoint")
      continue
    }
    check(record(s) && s.kind === "loopback" && key(s.service) && s.host === "127.0.0.1", "service")
    fields(s, ["kind", "service", "host"], "service")
    used.add("network.loopback")
  }
  for (const c of commands) {
    fields(c, ["id", "title", "title_en", "location", "input", "result"], "command")
    check(record(c.input), "input")
    const { kind } = c.input
    if (kind === "catalog.selection") {
      fields(c.input, ["kind", "fields", "min", "max"], "selection")
      const { min, max, fields: selected } = c.input
      check(c.location === "app.detail.actions" && !network.length && !m.forwarding && !m.paid, "selection scope")
      check(typeof min === "number" && typeof max === "number" && Number.isInteger(min) && Number.isInteger(max)
        && min >= 2 && min <= max && max <= 4, "selection range")
      check(distinct(selected) && selected.every(f => ["license", "latestVersion", "platforms"].includes(f)), "selection fields")
      check(c.result === "text" || c.result === "table", "selection result")
      used.add(kind)
      used.add("result." + c.result)
      continue
    }
    fields(c.input, ["kind"], "input")
    check((kind === "content.readme" && c.location === "app.readme.actions")
      || (kind === "content.changelog" && c.location === "app.changelog.actions"), "command input")
    check(c.result === "text" || c.result === "markdown", "result")
    used.add(kind)
    used.add("result." + c.result)
  }
  if (used.has("catalog.selection")) check(!used.has("content.readme") && !used.has("content.changelog"), "mixed inputs")
  if (settings.some(s => s.kind === "dynamic")) used.add("settings.dynamic")
  check(used.size === m.requires.length && m.requires.every(v => used.has(v)), "requires must match usage")
}

export function parseManifest(text: string): Manifest {
  const m: unknown = JSON.parse(text)
  rejectDuplicates(text)
  check(record(m), "object expected")
  check(m.api === 1 || m.api === 2, "unsupported API")
  check(typeof m.id === "string" && m.id.includes(".") && m.id.length <= 128 && m.id.split(".").every(key), "id")
  check(label(m.name) && (m.name_en === undefined || label(m.name_en)), "name")
  check(typeof m.version === "string" && /^\d/.test(m.version) && m.version === m.version.trim() && valid(m.version), "version")
  check(m.entry === "index.js", "entry")
  for (const k of ["publisher", "purpose"]) check(m[k] === undefined || typeof m[k] === "string", k)
  for (const k of ["forwarding", "paid"]) check(m[k] === undefined || typeof m[k] === "boolean", k)

  check(record(m.permissions), "permissions")
  named(m.commands, "commands")
  check(m.commands.length || m.api === 2, "commands")
  named(m.settings, "settings")
  if (m.api === 1) validateV1(m, m.permissions, m.commands)
  else validateV2(m, m.permissions, m.commands, m.settings)
  for (const s of m.settings) {
    fields(s, ["id", "title", "title_en", "kind", "default", "options", ...(m.api === 2 ? ["required", "option_labels"] : [])], "setting")
    check(s.required === undefined || typeof s.required === "boolean", "required")
    if (s.option_labels !== undefined) {
      check(s.kind === "enum" && record(s.option_labels) && Array.isArray(s.options), "option labels")
      for (const [key, data] of Object.entries(s.option_labels)) {
        check(s.options.includes(key) && record(data) && label(data.title) &&
          (data.title_en === undefined || label(data.title_en)), "option label")
        fields(data, ["title", "title_en"], "option label")
      }
    }
    if (m.api === 2 && s.kind === "boolean") {
      check((s.default === undefined || typeof s.default === "boolean") &&
        (s.options === undefined || (Array.isArray(s.options) && !s.options.length)), "boolean setting")
      continue
    }
    if (m.api === 2 && s.kind === "dynamic") check(s.default === undefined, "dynamic default")
    const value = s.default === undefined ? "" : s.default
    check(typeof value === "string" && Buffer.byteLength(value) <= 1024 && !/\p{Cc}/u.test(value), "setting default")
    const choices = s.options === undefined ? [] : s.options
    check(distinct(choices) && choices.every(label), "setting choices")
    if (s.kind === "enum") check(choices.includes(value), "enum default")
    else check((s.kind === "text" || s.kind === "dynamic") && !choices.length, "setting kind")
  }
  return m as unknown as Manifest
}

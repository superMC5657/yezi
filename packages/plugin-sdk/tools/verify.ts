// This runs only during an author's build, in a disposable Bun process.
import { readFileSync } from "node:fs"
import type { Manifest } from "./manifest"

function matches(map: unknown, names: string[]) {
  if (!map || typeof map !== "object" || Array.isArray(map)) return false
  return Object.keys(map).length === names.length
    && names.every(k => Object.hasOwn(map, k) && typeof Reflect.get(map, k) === "function")
}

const manifest: Manifest = JSON.parse(readFileSync("plugin.json", "utf8"))
const url = URL.createObjectURL(new Blob([readFileSync("index.js")], { type: "text/javascript" }))
const entry = await import(url)
URL.revokeObjectURL(url)
const plugin = entry.default
const dynamic = manifest.settings.filter(s => s.kind === "dynamic").map(s => s.id)
const needsCheck = manifest.api === 2 && manifest.settings.some(s => s.kind === "dynamic" && s.required)
if (!plugin || Object.keys(entry).length !== 1
    || (manifest.api === 2 && (Object.keys(plugin).some(k => !["commands", "options", "preflight", "provides"].includes(k))
      || (needsCheck ? typeof plugin.preflight !== "function" : Object.hasOwn(plugin, "preflight"))))
    || !matches(plugin.provides ?? {}, manifest.provides ?? [])
    || !matches(plugin.commands, manifest.commands.map(c => c.id))
    || !matches(plugin.options ?? {}, dynamic)) process.exit(1)
// Explicit success code distinguishes a premature process.exit(0).
process.exit(42)

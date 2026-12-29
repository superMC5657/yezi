import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { pack, packages } from "./build"
import listings from "./listings.json"
import { parseManifest } from "../packages/plugin-sdk/tools/manifest"

const folder = join(import.meta.dir, "..", "assets", "plugins")
const config = join(import.meta.dir, "..", "config", "yezi.toml")
const digest = (data: Uint8Array) => Bun.SHA256.hash(data, "hex")

export async function release(mode: "write" | "check") {
  const dir = mkdtempSync(join(tmpdir(), "yezi-release-"))
  try {
    const artifacts = new Map<string, Buffer>()
    const entries = []
    for (const name of packages) {
      const manifest = parseManifest(readFileSync(join(import.meta.dir, name, "plugin.json"), "utf8"))
      const { id, version, api, requires } = manifest
      if (api !== 2 || !("publisher" in manifest) || manifest.publisher !== "YeZi") throw Error("Invalid bundled identity")
      const bytes = readFileSync(await pack(name, dir))
      const path = name + ".zip"
      artifacts.set(path, bytes)
      entries.push({
        id, version, api, requires, publisher: manifest.publisher, official: true, ...listings[name],
        path, bytes: bytes.length, sha256: digest(bytes), manifest,
      })
    }
    const index = { format: 1, packages: entries }
    const raw = Buffer.from(JSON.stringify(index, null, 2) + "\n")
    artifacts.set("index.json", raw)
    const settings = readFileSync(config, "utf8")
    const line = 'bundled_index_sha256 = "' + digest(raw) + '"'
    if (mode === "write") {
      mkdirSync(folder, { recursive: true })
      for (const [name, bytes] of artifacts) writeFileSync(join(folder, name), bytes)
      const pattern = /^(?:bundled_index_sha256 = "[0-9a-f]*")$/m
      const next = pattern.test(settings) ? settings.replace(pattern, line)
        : settings.replace(/^\[plugins\]$/m, "[plugins]\n" + line)
      if (!next.includes(line)) throw Error("Missing [plugins] policy")
      writeFileSync(config, next)
    } else if (!settings.includes(line)) {
      throw Error("The index digest differs from the compile lock")
    }
    for (const [name, bytes] of artifacts) {
      if (!readFileSync(join(folder, name)).equals(bytes)) throw Error("Unreviewed resource: " + name)
    }
    if (readdirSync(folder).length !== artifacts.size) throw Error("Unexpected plugin resources")
    return index
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

if (import.meta.main) {
  const mode = process.argv[2] ?? "check"
  if (mode !== "write" && mode !== "check") throw Error("Expected check or write")
  for (const entry of (await release(mode)).packages) console.log(entry.id, entry.version, entry.bytes, entry.sha256)
}

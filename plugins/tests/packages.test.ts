import { expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { parseManifest } from "../../packages/plugin-sdk/tools/manifest"
import { pack } from "../build"

for (const [key, result] of [["translate", "markdown"], ["digest", "text"]] as const) {
  test(key + " is a reproducible standalone v2 package with two matching commands", async () => {
    const folder = mkdtempSync(join(tmpdir(), "yezi plugin "))
    try {
      const manifest = parseManifest(readFileSync(join(import.meta.dir, "..", key, "plugin.json"), "utf8"))
      expect(manifest.api).toBe(2)
      expect(JSON.stringify(manifest)).not.toMatch(/magpie/i)
      expect(manifest.id).toBe("dev.yezi." + key)
      expect(manifest.requires?.sort()).toEqual([
        "ai.chat", "content.changelog", "content.readme", "result." + result,
      ])
      expect(manifest.permissions.network).toEqual([])
      expect(manifest.commands.map(c => [c.id, c.input?.kind, c.location, c.result])).toEqual(
        ["readme", "changelog"].map(k => [key + "-" + k, "content." + k, "app." + k + ".actions", result]))
      expect(manifest.settings.map(s => s.id)).toEqual(key === "translate" ? ["target"] : [])
      if (key === "translate") expect(manifest.settings[0]).toMatchObject({ default: "auto", options: ["auto", "zh-CN", "en-US"] })
      const first = readFileSync(await pack(key, folder))
      expect(readFileSync(await pack(key, folder))).toEqual(first)
    } finally {
      rmSync(folder, { recursive: true, force: true })
    }
  }, 20000)
}

test("the four shipping archives and pinned index exactly match the reviewed sources", async () => {
  const { release } = await import("../release")
  const index = await release("check")
  expect(index.packages.map(p => p.id)).toEqual(["dev.yezi.translate", "dev.yezi.digest", "dev.yezi.magpie", "dev.yezi.openai"])
  const direct = index.packages[3].manifest
  expect(direct.provides).toEqual(["ai.chat"])
  expect(direct.requires).toEqual(["network.endpoint", "network.models"])
  expect(direct.settings.map(field => field.id)).toEqual(["endpoint", "model"])
  expect(direct.permissions.network).toEqual([{ kind: "endpoint", path: "chat/completions", models_path: "models" }])
  const provider = index.packages[2].manifest
  expect(provider.provides).toEqual(["ai.chat"])
  expect(provider.commands).toEqual([])
  expect(provider.permissions.network).toEqual([{ kind: "loopback", service: "magpie", host: "127.0.0.1" }])
  expect(provider.settings).toMatchObject([{ id: "model", kind: "dynamic", required: true }])
  for (const p of index.packages) {
    expect(p.official).toBe(true)
    expect(p.api).toBe(2)
    expect(p.publisher).toBe("YeZi")
    expect(p.requires).toEqual(p.manifest.requires)
    expect(p.version).toEqual(p.manifest.version)
    expect(p.sha256).toMatch(/^[a-f0-9]{64}$/)
  }
}, 30000)

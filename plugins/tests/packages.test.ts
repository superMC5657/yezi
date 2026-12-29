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
      expect(manifest.id).toBe("dev.yezi." + key)
      expect(manifest.requires?.sort()).toEqual([
        "content.changelog", "content.readme", "network.loopback", "result." + result, "settings.dynamic",
      ])
      expect(manifest.permissions.network).toEqual([{ kind: "loopback", service: "magpie", host: "127.0.0.1" }])
      expect(manifest.commands.map(c => [c.id, c.input?.kind, c.location, c.result])).toEqual(
        ["readme", "changelog"].map(k => [key + "-" + k, "content." + k, "app." + k + ".actions", result]))
      expect(manifest.settings.map(s => s.id)).toEqual(key === "translate" ? ["model", "target"] : ["model"])
      expect(manifest.settings[0]).toMatchObject({ kind: "dynamic", required: true })
      expect(manifest.settings[0]).not.toHaveProperty("default")
      if (key === "translate") expect(manifest.settings[1]).toMatchObject({ default: "auto", options: ["auto", "zh-CN", "en-US"] })
      const first = readFileSync(await pack(key, folder))
      expect(readFileSync(await pack(key, folder))).toEqual(first)
    } finally {
      rmSync(folder, { recursive: true, force: true })
    }
  }, 20000)
}

test("the two shipping archives and pinned index exactly match the reviewed sources", async () => {
  const { release } = await import("../release")
  const index = await release("check")
  expect(index.packages.map(p => p.id)).toEqual(["dev.yezi.translate", "dev.yezi.digest"])
  for (const p of index.packages) {
    expect(p.official).toBe(true)
    expect(p.api).toBe(2)
    expect(p.publisher).toBe("YeZi")
    expect(p.requires).toEqual(p.manifest.requires)
    expect(p.version).toEqual(p.manifest.version)
    expect(p.sha256).toMatch(/^[a-f0-9]{64}$/)
  }
}, 30000)

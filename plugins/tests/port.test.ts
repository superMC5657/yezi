import { expect, test } from "bun:test"
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { tmpdir } from "node:os"
import { gatewayPort } from "../magpie/src/port"

test("only the configured port is read from XDG or the user config directory", async () => {
  const dir = mkdtempSync(join(tmpdir(), "叶子 port "))
  const root = join(dir, "custom")
  const home = join(dir, ".config")
  function config(base: string, text: string) {
    mkdirSync(join(base, "magpie"), { recursive: true })
    writeFileSync(join(base, "magpie", "settings.json"), text)
  }
  try {
    expect(await gatewayPort({ HOME: dir })).toBe(3425)
    config(home, JSON.stringify({ port: 26789, upstream: "ignored" }))
    expect(await gatewayPort({ HOME: dir })).toBe(26789)
    expect(await gatewayPort({ USERPROFILE: dir })).toBe(26789)
    const env = { HOME: dir, XDG_CONFIG_HOME: root }
    expect(await gatewayPort(env)).toBe(3425)
    config(root, JSON.stringify({ host: "example.invalid", port: 12345 }))
    expect(await gatewayPort(env)).toBe(12345)
    config(root, "{}")
    expect(await gatewayPort(env)).toBe(3425)
    for (const port of [0, -1, 1.23, "3000", true, null, 65536, "PROBE"]) {
      config(root, JSON.stringify({ port }))
      await expect(gatewayPort(env)).rejects.toMatchObject({ code: "unavailable", message: "unavailable" })
    }
    for (const malformed of ["[42]", "{", "null", "x".repeat(1024 * 1024 + 1)]) {
      config(root, malformed)
      await expect(gatewayPort(env)).rejects.toMatchObject({ code: "unavailable" })
    }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

import { afterEach, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { unzipSync } from "fflate"
import { scaffold } from "../create"
import { build, checkBundle } from "../tools/build"
import { mockCommand, mockOptions } from "../src/testing"
import type { Plugin } from "../src/index"

const dirs: string[] = []
function emptyDir() {
  const path = mkdtempSync(join(tmpdir(), "叶子 SDK "))
  dirs.push(path)
  return path
}
afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true })
})

async function run(code: Uint8Array) {
  const plugin: Plugin = (await import("data:text/javascript;base64," + Buffer.from(code).toString("base64"))).default
  return [
    await plugin.commands.echo(mockCommand({ text: "sample" })),
    await plugin.options!.format(mockOptions()),
  ]
}

test("isolated scaffold produces equivalent dev and deterministic ZIP modules", async () => {
  const root = scaffold(emptyDir())
  expect(() => scaffold(root)).toThrow("empty")
  const dev = await build(root, false)
  const first = readFileSync(await build(root, true))
  const second = readFileSync(await build(root, true))
  expect(Bun.SHA256.hash(first, "hex")).toBe(Bun.SHA256.hash(second, "hex"))
  const files = unzipSync(first)
  expect(Object.keys(files)).toEqual(["plugin.json", "index.js", "README.md", "LICENSE"])
  const expected = [{ type: "text" as const, content: "sample" }, ["text", "markdown"]]
  expect(await run(readFileSync(join(dev, "index.js")))).toEqual(expected)
  expect(await run(files["index.js"])).toEqual(expected)
  const isolated = emptyDir()
  writeFileSync(join(isolated, "index.js"), files["index.js"])
  const result = Bun.spawnSync({
    cmd: [process.execPath, "--no-install", "--no-env-file", "-e",
      "import p from './index.js'; console.log(await p.options.format({signal:new AbortController().signal}))"],
    cwd: isolated,
  })
  expect(result.exitCode).toBe(0)
  expect(result.stdout.toString()).toContain("markdown")
}, 30000)

test("inline a pure package and refuse mismatched exports without overwriting dev", async () => {
  const root = scaffold(emptyDir())
  const dep = join(root, "node_modules", "example-script")
  mkdirSync(dep, { recursive: true })
  writeFileSync(join(dep, "index.js"), "export const format = (s) => s.toUpperCase()")
  const entry = join(root, "src/index.ts")
  const source = "import {format} from 'example-script'\n" + readFileSync(entry, "utf8").replace("content: text", "content: format(text)")
  writeFileSync(entry, source)
  const dev = join(await build(root, false), "index.js")
  const last = readFileSync(dev)
  expect((await run(last))[0]).toEqual({ type: "text", content: "SAMPLE" })
  writeFileSync(entry, source.replace("async echo(", "async mismatch("))
  await expect(build(root, false)).rejects.toThrow("exports")
  expect(readFileSync(dev)).toEqual(last)
  writeFileSync(entry, source.replace("async format(", "async wrong("))
  await expect(build(root, true)).rejects.toThrow("exports")
  writeFileSync(entry, source)
  writeFileSync(join(root, "dist/dev/extra.js"), "bad")
  await expect(build(root, false)).rejects.toThrow("Unexpected")
}, 30000)

test.each([
  'import "./missing.ts"',
  'import "./native.node"',
  'import { readFile } from "node:fs"; readFile("bad")',
  'export const f = () => import("https://example.invalid/script.js")',
  'export const f = (path: string) => import(path)',
  'import "./theme.css"',
])("reject unsupported dependency %#", async bad => {
  const root = scaffold(emptyDir())
  const entry = join(root, "src/index.ts")
  writeFileSync(join(root, "src/theme.css"), "body { color: red; }")
  writeFileSync(entry, bad + "\n" + readFileSync(entry, "utf8"))
  await expect(build(root, true)).rejects.toThrow()
}, 10000)

test("inspect final emitted JavaScript including computed imports", () => {
  for (const code of [
    'export * from "pkg"', 'require(name)', 'import("https://example.org")',
    'process.dlopen("bad")', 'import fs from "fs"', 'import.meta.require(id)',
  ]) expect(() => checkBundle(code)).toThrow("Runtime imports")
  checkBundle('export default { description: "import(name)" }')
})

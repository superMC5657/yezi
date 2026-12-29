import { copyFileSync, mkdirSync, readdirSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { scaffold } from "./create"
import { build } from "./tools/build"

export async function acceptance(destination: string) {
  const root = resolve(destination)
  mkdirSync(root, { recursive: true })
  if (readdirSync(root).length) throw new Error("Choose an empty directory")
  const ids = { a: "local.a" + crypto.randomUUID(), b: "local.b" + crypto.randomUUID() }
  for (const name of ["a", "b", "upgrade"] as const) {
    const dir = scaffold(join(root, name))
    const letter = name === "upgrade" ? "a" : name
    const manifest = {
      id: ids[letter], name: "Probe " + letter, publisher: "Offline probe",
      purpose: "Test local plugin execution and recovery",
      version: name === "upgrade" ? "1.1.0" : "1.0.0", api: 1, entry: "index.js",
      permissions: { content: ["readme", "changelog"], network: [] },
      commands: [
        { id: "echo", title: "Echo " + letter, location: "app.readme.actions" },
        { id: "changes", title: "Changes " + letter, location: "app.changelog.actions" },
      ],
      settings: [
        { id: "mode", title: "Mode", kind: "dynamic", default: "echo" },
        { id: "delay_ms", title: "Delay (ms)", kind: "text", default: "2000" },
      ],
    }
    writeFileSync(join(dir, "plugin.json"), JSON.stringify(manifest, null, 2))
    writeFileSync(join(dir, "README.md"), "Local failure and recovery probe. Use isolated data only.")
    copyFileSync(join(import.meta.dir, "fixtures/probe.ts"), join(dir, "src/index.ts"))
    writeFileSync(join(dir, "echo.test.ts"), `import { expect, test } from "bun:test"
import { mockCommand } from "@yezi/plugin-sdk/testing"
import plugin from "./src/index"
test("default echo", async () => {
  expect(await plugin.commands.echo(mockCommand({ text: "ok" }))).toEqual({ type: "text", content: "ok" })
})
`)
    if (name === "a") await build(dir, false)
    copyFileSync(await build(dir, true), join(root, name + ".zip"))
  }
  return ids
}

if (import.meta.main) {
  if (!process.argv[2]) throw new Error("Usage: bun acceptance.ts <empty-directory>")
  console.log(JSON.stringify(await acceptance(process.argv[2])))
}

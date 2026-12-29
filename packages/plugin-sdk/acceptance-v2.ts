import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { scaffold } from "./create"
import { build } from "./tools/build"

export async function archive(root: string, name: string, port: number) {
  const project = scaffold(join(root, name), 2)
  const manifest = await Bun.file(join(import.meta.dir, "../../tests/fixtures/plugins", name + "-v2.json")).json()
  manifest.id = "local." + name + "-" + crypto.randomUUID()
  const entry = readFileSync(join(import.meta.dir, "fixtures", name + "-v2.ts"), "utf8")
  writeFileSync(join(project, "plugin.json"), JSON.stringify(manifest, null, 2))
  writeFileSync(join(project, "src/index.ts"), entry.replace("FIXTURE_PORT", String(port)))
  rmSync(join(project, "echo.test.ts"))
  const target = join(root, name + ".zip")
  copyFileSync(await build(project, true), target)
  console.log(name, manifest.id, Bun.SHA256.hash(readFileSync(target), "hex"))
}

async function main([root, tauri, gpui, plugins]: string[]) {
  if (!plugins) throw Error("Use scripts/test-windows-plugin-runtime.ps1")
  mkdirSync(root)
  const counts = { options: 0, check: 0, readme: 0, changelog: 0, rejected: 0 }
  const endpoint = join(root, "endpoint")
  const replacement = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch() { counts.rejected++; return new Response(null, { status: 503 }) },
  })
  let rotate = false
  const server = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname
      if (request.method === "GET" && !request.body && !request.headers.has("authorization")) {
        if (path === "/options") {
          counts.options++
          return Response.json([{ value: "team/A", label: "Sample" }, { value: "team/B", label: "Sample" }])
        }
        if (path === "/check") {
          counts.check++
          if (rotate) writeFileSync(endpoint, String(replacement.port))
          return new Response("ok")
        }
      }
      if (path === "/run" && request.method === "POST" && !request.headers.has("authorization")) {
        const { kind, text, source, ...other } = await request.json() as {
          kind: string, text: string, source: { repo: string, language: string }
        }
        if (Object.keys(other).length === 0 && source.repo === "acme/widget" && source.language === "") {
          if (kind === "content.readme" && text === "Sample README for the selected application.") {
            counts.readme++
            return new Response("verified echo")
          }
          if (kind === "content.changelog" && text.startsWith("v2.1 drops Windows 7 support.")) {
            counts.changelog++
            return new Response("verified changes")
          }
        }
      }
      counts.rejected++
      return new Response(null, { status: 400 })
    },
  })
  try {
    writeFileSync(endpoint, String(server.port))
    for (const name of ["content", "selection", "licenses"]) await archive(root, name, server.port!)
    for (const cmd of [[tauri, "fixed_plugin_packages", "--ignored"], [gpui, "fixed_plugin_packages", "--ignored"],
      [tauri, "fixed_catalog_packages", "--ignored"], [gpui, "fixed_catalog_packages", "--ignored"],
      [plugins, "--include-ignored", "--test-threads=1"]]) {
      rotate = cmd[0] === plugins
      if (rotate) rmSync(join(root, "delivery"), { force: true })
      const proc = Bun.spawn([...cmd, "--nocapture"], { stdout: "inherit", stderr: "inherit",
        env: { ...process.env, YEZI_TEST_V2: root, XDG_CONFIG_HOME: root } })
      if (await proc.exited !== 0) throw Error("Fixed build test failed")
    }
    console.log("Loopback counts", counts)
    if (counts.options !== 2 || counts.check !== 5 || counts.readme !== 2 || counts.changelog !== 2 || counts.rejected) {
      throw Error("Unexpected mock service request count")
    }
  } finally {
    server.stop(true)
    replacement.stop(true)
  }
}

if (import.meta.main) await main(process.argv.slice(2))

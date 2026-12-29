// Generate releases only after the script has frozen the desktop clients and test bridges.
import { readFileSync, mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { unzipSync, zipSync, strFromU8, strToU8 } from "fflate"
import { scaffold } from "./create"
import { build } from "./tools/build"
import { testMarket } from "./test-market"

function manifest(id: string, api: 1 | 2) {
  return {
    id, name: "原文摘录", name_en: "Excerpt", api, version: api === 1 ? "1.0.0" : "1.1.0", entry: "index.js",
    publisher: "Example Studio", purpose: "摘录所选应用的公开 README", purpose_en: "Extract a public README excerpt",
    forwarding: false, paid: false, settings: [],
    permissions: api === 1 ? { content: ["readme"], network: [] } : { network: [] },
    ...(api === 2 ? { requires: ["content.readme", "result.text"] } : {}),
    commands: [{ id: "echo", location: "app.readme.actions", title: "摘录", title_en: "Excerpt",
      ...(api === 2 ? { input: { kind: "content.readme" }, result: "text" } : {}) }],
  }
}

async function makeArchive(root: string, id: string, api: 1 | 2) {
  const directory = scaffold(join(root, "v" + api), api)
  writeFileSync(join(directory, "plugin.json"), JSON.stringify(manifest(id, api)))
  writeFileSync(join(directory, "src/index.ts"), `import { definePlugin } from "@yezi/plugin-sdk"
    export default definePlugin({commands:{echo(ctx){
      ctx.signal.throwIfAborted()
      return {type:"text",content:"v${api} · " + ctx.${api === 1 ? "text" : "input.text"}}
    }}})`)
  writeFileSync(join(directory, "README.md"), "# Excerpt\nRead the authorized public README without services.")
  return readFileSync(await build(directory, true))
}

function includeReferences(market: ReturnType<typeof testMarket>, official: string, catalog: string) {
  const published = JSON.parse(readFileSync(join(official, "index.json"), "utf8"))
  const bundled: Record<string, string> = {}
  for (const record of published.packages) {
    const row = market.add(readFileSync(join(official, record.path)), { official: true })
    if (row.record.sha256 !== record.sha256) throw Error("Bundled archive mismatch")
    bundled[record.id] = record.sha256
  }
  const add = (name: string, command: string) => {
    const row = market.add(readFileSync(join(catalog, name + ".zip")))
    return { id: row.record.id, digest: row.record.sha256, command }
  }
  const selection = add("selection", "compare")
  const licenses = add("licenses", "group")
  const content = add("content", "echo")
  return { bundled, selection, licenses, content }
}

function rejections(market: ReturnType<typeof testMarket>, bytes: Uint8Array, content: string) {
  const denied: Record<string, string> = { [content]: "unreviewed" }
  const sample = unzipSync(bytes)
  for (const [name, reason] of [
    ["future", "unsupported_api"], ["unknown", "unsupported_capability"],
    ["private", "unsupported_capability"], ["action", "unsupported_capability"],
    ["platform", "unsupported"], ["unreviewed", "unreviewed"],
  ] as const) {
    const raw = JSON.parse(strFromU8(sample["plugin.json"]))
    raw.id = "test." + name
    if (name === "future") raw.api = 3
    if (name === "unknown") raw.requires.push("unknown.future")
    if (name === "private") raw.commands[0].input.kind = "library.personal"
    if (name === "action") raw.commands[0].location = "app.install"
    const zip = zipSync({ ...sample, "plugin.json": strToU8(JSON.stringify(raw)) })
    const row = market.addRejectionFixture(zip)
    if (name === "platform") row.target = "linux-x86_64"
    if (name === "unreviewed") row.reviewed = false
    denied[raw.id] = reason
  }
  return denied
}

async function main([dir, official, catalog, tauri, gpui]: string[]) {
  if (!gpui) throw Error("Use scripts/test-windows-plugin-market.ps1")
  mkdirSync(dir)
  const id = "local.excerpt-" + crypto.randomUUID()
  const v1 = await makeArchive(dir, id, 1)
  const v2 = await makeArchive(dir, id, 2)
  let requests: string[] = []
  const indices: string[] = []
  const server = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch(request) {
      const url = new URL(request.url)
      if (request.method !== "GET" || request.body || url.search || url.origin !== server.url.origin ||
          ["authorization", "cookie", "referer", "proxy-authorization"].some(h => request.headers.has(h))) {
        requests.push("denied")
        return new Response(null, { status: 400 })
      }
      const name = url.pathname.slice(1)
      requests.push(name)
      if (name === "index.json") {
        const order = requests.filter(item => item === name).length
        const body = indices[order - 1]
        if (body) return new Response(body, { headers: { "Content-Type": "application/json" } })
      }
      const bytes = market.files.get(name)
      return bytes ? new Response(Uint8Array.from(bytes)) : new Response(null, { status: 404 })
    },
  })
  const source = server.url.origin + "/index.json"
  const market = testMarket(source)
  try {
    const { bundled, selection, licenses, content } = includeReferences(market, official, catalog)
    const denied = rejections(market, v2, content.id)
    const first = market.add(v1)
    first.notes = "Initial public README support"
    indices.push(market.signed())
    market.index.sequence++
    const second = market.add(v2)
    second.notes = "API v2 · explicit README input and plain text result"
    indices.push(market.signed())
    market.index.sequence++
    first.listed = second.listed = false
    indices.push(market.signed())
    market.index.sequence++
    market.index.revocations.push({ scope: "id", id })
    indices.push(market.signed())
    const one = first.record.sha256
    const two = second.record.sha256
    const path = join(dir, "review.json")
    writeFileSync(path, JSON.stringify({ source, id, bundled, selection, licenses, denied, one, two,
      root: market.root, official: market.official }))
    for (const [name, bytes] of market.files) writeFileSync(join(dir, name), bytes)
    indices.forEach((body, i) => writeFileSync(join(dir, "index-" + (i + 1) + ".json"), body))
    console.log("Market packages", JSON.stringify({ id, one, two, selection, licenses, denied }))
    for (const client of [tauri, gpui]) {
      requests = []
      const test = Bun.spawn([client, "fixed_market_packages", "--ignored", "--nocapture", "--test-threads=1"], {
        env: { ...process.env, YEZI_TEST_MARKET: path, XDG_CONFIG_HOME: dir },
        stdout: "inherit", stderr: "inherit",
      })
      if (await test.exited !== 0) throw Error("Fixed client market test failed")
      const expected = ["index.json", one + ".zip", "index.json", two + ".zip", "index.json", "index.json",
        selection.digest + ".zip", licenses.digest + ".zip"]
      if (JSON.stringify(requests) !== JSON.stringify(expected)) throw Error("Unexpected requests " + JSON.stringify(requests))
      console.log("Anonymous GETs", requests.length, client)
    }
  } finally {
    server.stop(true)
  }
}

if (import.meta.main) await main(process.argv.slice(2))

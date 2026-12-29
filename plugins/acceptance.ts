// Offline Windows acceptance. The compiled clients and both release trees are immutable inputs.
import assert from "node:assert/strict"
import { mkdtemp, mkdir } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { migration } from "./tests/examples"
import { loopback, success, type Exchange } from "./tests/loopback"

const [tauri, gpui, core, stable, preview] = process.argv.slice(2)
assert(tauri && gpui && core && stable && preview && Bun.env.YEZI_TEST_PACKAGES && Bun.env.YEZI_TEST_BUN_EXE)
const root = await mkdtemp(join(tmpdir(), "yezi-official-"))
const readme = "Sample README for the selected application."
const provider = "Bearer magpie-yezi"

function check(req: Exchange, direct = false) {
  if (direct) assert.equal(req.authorization, "Bearer fixture-only-key")
  else assert([provider, provider + "-translate", provider + "-digest"].includes(req.authorization ?? ""))
  if (req.path !== "/v1/chat/completions") {
    assert(["/api/hello", "/v1/models"].includes(req.path))
    assert.equal(req.method, "GET")
    assert.equal(req.body, "")
    return
  }
  assert.equal(req.method, "POST")
  const { model, stream, messages } = JSON.parse(req.body)
  assert.equal(model, direct ? "test/chat" : "org/one/A")
  assert.equal(stream, false)
  const system: string = messages[0].content
  const translation = system.startsWith("Translate")
  if (!direct) assert.equal(req.authorization, provider + (translation ? "-translate" : "-digest"))
  const input: string = messages[1].content
  assert.deepEqual(JSON.parse(req.body), { model, stream, messages: [
    { role: "system", content: system }, { role: "user", content: input },
  ] })
  assert.doesNotMatch(system, /acme|widget|USERPROFILE|AppData|config.toml|Windows 7|Sample README/)
  const release = system.includes("changelog")
  assert(system.startsWith((translation ? "Translate" : "Summarize") + (release ? " this changelog" : " this readme")))
  assert(system.includes(release ? "zh-CN" : "en-US"))
  if (translation) {
    const source = release ? "⟦0⟧ drops ⟦1⟧ support. Back up ⟦2⟧ before upgrading. Run ⟦3⟧ once." : readme
    assert.deepEqual(JSON.parse(input), [{ id: 0, text: source }])
    return [{ id: 0, text: release ? "⟦0⟧ 不再支持 ⟦1⟧。升级前请备份 ⟦2⟧。运行一次 ⟦3⟧。" : readme }]
  }
  assert.equal(input, release ? migration : readme)
  return release
    ? { compatibility: ["不再支持 Windows 7。"], actions: ["升级前备份 config.toml。", "运行一次 yezi-demo migrate。"], changes: [] }
    : { purpose: readme, capabilities: [], requirements: [] }
}

async function exercise(name: string, binary: string, resources: string, isCore = false, direct = false) {
  const dir = join(root, name)
  await mkdir(join(dir, "magpie"), { recursive: true })
  using server = loopback()
  using other = loopback()
  const portFile = join(dir, "magpie", "settings.json")
  await Bun.write(portFile, JSON.stringify({ port: server.port }))
  const mode = async () => isCore ? Bun.file(join(dir, "mode")).text() : "normal"
  const { hello, models } = server.routes
  const barriers: string[] = []
  async function hold(stage: string) {
    barriers.push(stage)
    await Bun.write(join(dir, stage + ".pending"), "")
    const deadline = Date.now() + 6000
    while (!await Bun.file(join(dir, stage + ".changed")).exists()) {
      assert(Date.now() < deadline, "The test client did not replace its evidence")
      await Bun.sleep(10)
    }
  }
  server.routes.hello = async (req, e) =>
    (await mode()) === "down" ? new Response(null, { status: 503 }) : hello(req, e)
  server.routes.models = async (req, e) => {
    if (direct) return Response.json({ data: [{ id: "test/chat" }, { id: "test/other" }] })
    const state = await mode()
    if (state === "checking") await hold(state)
    if (state === "switch") await Bun.write(portFile, JSON.stringify({ port: other.port }))
    return state === "removed" ? Response.json({ data: [{ id: "another" }] }) : models(req, e)
  }
  let started = 0
  const seen: string[] = []
  server.routes.chat = async (_, e) => {
    const state = await mode()
    const response = check(e, direct)
    seen.push(state)
    if (state === "delivering") await hold(state)
    if (state === "parallel") {
      if (++started === 2) await Bun.write(join(dir, "both"), "")
      const until = Date.now() + 10000
      while (!await Bun.file(join(dir, "release")).exists() && Date.now() < until) await Bun.sleep(10)
    }
    return success(JSON.stringify(response))
  }
  const args = isCore ? ["--include-ignored", "--test-threads=1"] : ["fixed_plugin_packages", "--ignored"]
  const process = Bun.spawn([binary, ...args, "--nocapture"], {
    stdout: "inherit", stderr: "inherit", env: {
      ...Bun.env, YEZI_TEST_CHAT_URL: direct ? "http://127.0.0.1:" + server.port + "/v1" : undefined, YEZI_TEST_V2: undefined, YEZI_TEST_OFFICIAL: resources, YEZI_TEST_GATEWAY: dir, XDG_CONFIG_HOME: dir,
    },
  })
  const status = await process.exited
  const posts = server.requests.filter(r => r.method === "POST")
  console.log(name, "GET", server.requests.length - posts.length, "POST", posts.length, "scenarios", seen)
  assert.equal(status, 0)
  for (const req of server.requests) check(req, direct)
  if (direct) {
    assert.equal(server.requests.length, 5)
    assert.equal(server.requests[0].path, "/v1/models")
    assert.equal(posts.length, 4)
    assert(posts.every(p => p.path === "/v1/chat/completions"))
    return
  }
  for (const p of posts) {
    const previous = server.requests.slice(0, server.requests.indexOf(p)).filter(r => r.client === p.client)
    assert.deepEqual(previous.slice(-2).map(r => r.path), ["/api/hello", "/v1/models"])
    assert(previous.slice(-2).every(r => r.authorization === p.authorization))
  }
  if (isCore) {
    assert.deepEqual(barriers, ["checking", "delivering"])
    assert.deepEqual(seen, ["parallel", "parallel", "delivering", "retry"])
    assert.deepEqual(other.requests.map(r => r.path), ["/api/hello", "/v1/models"])
    for (const req of other.requests) check(req)
    console.log(name, "new port, same routes: 2 GET, 0 POST")
  } else {
    assert(server.requests.slice(0, 2).every(r => r.authorization === provider))
    assert.equal(posts.length, 4)
    assert.equal(posts.filter(p => JSON.parse(p.body).messages[0].content.startsWith("Translate")).length, 2)
    assert.equal(server.requests.length, 14)
  }
}
await exercise("stable-direct", tauri, stable, false, true)
await exercise("preview-direct", gpui, preview, false, true)
await exercise("stable", tauri, stable)
await exercise("preview", gpui, preview)
await exercise("stable-core", core, stable, true)
await exercise("preview-core", core, preview, true)
console.log("Verified with isolated loopback fixtures:", root)

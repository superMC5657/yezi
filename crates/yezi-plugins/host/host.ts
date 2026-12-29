// Build with Bun 1.5.0. Only the main thread owns the pipe.
import { connect } from "node:net"
import { StringDecoder } from "node:string_decoder"

type Frame = { jsonrpc: "2.0"; id: number; method: string; params: any }
type Slot = {
  worker: Worker
  pending?: Frame
  awaitingResume?: boolean
  ready: boolean
  closing?: Frame
  timer?: ReturnType<typeof setTimeout>
}

function host() {
  const [path, cap, grace] = process.argv.slice(2)
  const socket = connect(path)
  const workers = new Map<string, Slot>()
  const decoder = new StringDecoder("utf8")
  let buffer = "", lastId = 0
  function fail(): never { process.exit(2) }
  function finish(id: number, result: unknown, code?: number) {
    const packet = JSON.stringify(code
      ? {jsonrpc: "2.0", id, error: {code, message: "plugin"}}
      : {jsonrpc: "2.0", id, result})
    if (Buffer.byteLength(packet) > Number(cap)) fail()
    socket.write(packet + "\n")
  }
  function dispatch(frame: Frame) {
    const {jsonrpc, id, method, params} = frame
    if (jsonrpc !== "2.0" || !Number.isSafeInteger(id) || id <= lastId || !params) fail()
    lastId = id
    if (method === "hello" && id === 1 && params.ipc === 2) {
      return finish(id, {ipc: 2, version: Bun.version, pid: process.pid})
    }
    if (method === "shutdown") return socket.end(() => process.exit(0))
    const key = params.generation
    if (typeof key !== "string") fail()
    const slot = workers.get(key)
    if (method === "cancel" || method === "release") {
      if (!slot) return finish(id, true)
      if (slot.closing) fail()
      slot.closing = frame
      if ((slot.pending || slot.awaitingResume) && method === "cancel") {
        slot.worker.postMessage({method: "cancel"})
        slot.timer = setTimeout(() => slot.worker.terminate(), Number(grace))
      } else slot.worker.terminate()
      return
    }
    if (slot) {
      if (slot.closing || slot.pending || !slot.ready) fail()
      if (method === "load") return finish(id, true)
      if (!!slot.awaitingResume !== (method === "resume")) fail()
      if (!["command", "options", "preflight", "chat", "resume"].includes(method)) fail()
      slot.pending = frame
      slot.worker.postMessage(frame)
      return
    }
    if (method !== "load") return finish(id, null, -32001)
    const worker = new Worker(import.meta.url)
    const next: Slot = {worker, pending: frame, ready: false}
    workers.set(key, next)
    worker.addEventListener("close", () => {
      clearTimeout(next.timer)
      workers.delete(key)
      if (next.pending) finish(next.pending.id, null, -32001)
      if (next.closing) finish(next.closing.id, true)
    })
    worker.onerror = event => { event.preventDefault(); worker.terminate() }
    worker.onmessage = ({data}) => {
      if (next.closing) return
      if (!next.ready && data === "ready") {
        next.ready = true
        worker.postMessage(frame)
        return
      }
      if (!next.pending || data?.id !== next.pending.id) return
      // A relay completes the RPC while its callback is still waiting in the Worker.
      next.awaitingResume = !!(data.result?.chat || data.result?.post)
      next.pending = undefined
      finish(data.id, data.result, data.error)
    }
  }
  socket.on("data", chunk => {
    buffer += decoder.write(chunk)
    let end: number
    while ((end = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, end)
      buffer = buffer.slice(end + 1)
      if (Buffer.byteLength(line) > Number(cap)) fail()
      dispatch(JSON.parse(line))
    }
    if (buffer.length > Number(cap)) fail()
  })
  socket.on("end", () => process.exit(0))
  socket.on("error", fail)
  socket.on("close", () => process.exit(0))
}

function worker() {
  let plugin: any
  let api = 1
  let abort: AbortController | undefined
  let resume: ((id: number, answer: unknown) => void) | undefined
  const matches = (table: object, expected: string[]) =>
    (table != null && typeof table === "object" && !Array.isArray(table)) &&
    Object.keys(table).length === expected.length &&
    expected.every(k => Object.hasOwn(table,k) && typeof table[k] === "function")
  self.onmessage = async ({data: {id, method, params}}) => {
    if (method === "resume") {
      const waiting = resume
      resume = undefined
      if (!waiting) return postMessage({ id, error: -32002 })
      return waiting(id, params.answer)
    }
    if (method === "cancel") { abort?.abort(); return }
    let retain = false
    try {
      if (method === "load") {
        const url = URL.createObjectURL(new Blob([params.script], {type: "text/javascript"}))
        try {
          const entry = await import(url)
          plugin = entry.default
          api = params.api ?? 1
          if (api === 2 && (Object.keys(entry).length !== 1
              || Object.keys(plugin).some(k => !["commands", "options", "preflight", "provides"].includes(k))
              || !matches(plugin.provides ?? {}, params.provides ?? [])
              || (params.preflight ? typeof plugin.preflight !== "function" : Object.hasOwn(plugin, "preflight")))) throw Error()
        } finally { URL.revokeObjectURL(url) }
        if (!matches(plugin.commands, params.commands) || !matches(plugin.options ?? {}, params.options)) throw Error()
        postMessage({id, result: true})
        return
      }
      // The approved command continues the same cancellation scope as its input-free check.
      if ((method !== "command" && method !== "chat") || !abort) abort = new AbortController()
      const data = new Map(Object.entries(params.data))
      const storage = {
        get: (key: string) => structuredClone(data.get(key)),
        set(key: string, value: unknown) {
          if (!/^[a-z][a-z0-9_-]{0,63}$/.test(key) ||
              Buffer.byteLength(JSON.stringify(value)) > params.value_bytes) throw Error()
          data.set(key, structuredClone(value))
          if (Buffer.byteLength(JSON.stringify(Object.fromEntries(data))) > params.storage_bytes) throw Error()
        },
        delete(key: string) { data.delete(key) }
      }
      const categories = ["started", "completed", "cancelled", "invalid_input", "unavailable"]
      let noted = 0
      const ctx = {...params.context, storage, signal: abort.signal,
        diagnostic(code: string) { noted = categories.indexOf(code) + 1 }}
      let used = false
      function relay<T>(packet: object): Promise<T> {
        if (used) throw { code: "invalid_input" }
        used = true
        if (Buffer.byteLength(JSON.stringify(packet)) > params.output_bytes) throw { code: "limit" }
        return new Promise<T>(resolve => {
          resume = (next, answer) => { id = next; resolve(answer as T) }
          postMessage({ id, result: packet })
        })
      }
      if (method === "chat" && params.endpoint) {
        ctx.http = { postJson: (post: object) => relay({ post }) }
      }
      if (method === "command" && params.chat) {
        // Yield to Rust for a fresh permit check before crossing the Worker boundary.
        ctx.ai = { chat(request: {system: string, input: string}) {
          if (!request || typeof request.system !== "string" || typeof request.input !== "string")
            throw { code: "invalid_input" }
          return relay<string>({ chat: { system: request.system, input: request.input } })
        } }
      }
      const fn = method === "chat" ? plugin.provides["ai.chat"] : method === "preflight" ? plugin.preflight :
        (method === "command" ? plugin.commands : plugin.options)[params.name]
      const value = await fn(ctx)
      if (Buffer.byteLength(JSON.stringify(value)) > params.output_bytes) throw {code: "limit"}
      retain = method === "preflight" && value === "ready"
      postMessage({id, result: {value, data: Object.fromEntries(data), noted}})
    } catch (error) {
      const codes = ["invalid_input", "unavailable", "cancelled", "storage"]
      if (api === 2) codes.push("limit", "configuration_required", "invalid_output", "rate_limited", "gateway_auth", "gateway_timeout")
      const code = (error as {code?: string})?.code ?? ""
      const index = api === 1 && code === "unavailable" ? -1 : codes.indexOf(code)
      postMessage({id, error: method === "load" ? -32001 : index < 0 ? -32002 : -32003 - index})
    } finally {
      if (!retain) abort = undefined
    }
  }
  postMessage("ready")
}
if (Bun.isMainThread) host()
else worker()

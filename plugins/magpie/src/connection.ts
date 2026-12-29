import { PluginError } from "@yezi/plugin-sdk/v2"
import { ReplyReader, type Reply } from "./response"

type Pending = {
  reader: ReplyReader
  request: Buffer
  sent: number
  finish: (reply: Reply) => void
  fail: (error: PluginError) => void
}

export type Path = "/api/hello" | "/v1/models" | "/v1/chat/completions"

/** One direct socket per action. Never let an HTTP pool replace a checked peer. */
export class Connection {
  private socket?: Bun.Socket
  private pending?: Pending
  private failure?: PluginError
  private abort = () => this.close(new PluginError("cancelled"))

  constructor(readonly port: number, private app: string, private signal: AbortSignal) {
    if (!/^[a-z0-9-]+$/.test(app) || !Number.isInteger(port) || port < 1 || port > 65535) throw new PluginError("unavailable")
    signal.addEventListener("abort", this.abort, { once: true })
  }

  close(reason = new PluginError("unavailable")) {
    if (this.failure) return
    this.failure = reason
    this.signal.removeEventListener("abort", this.abort)
    this.pending?.fail(reason)
    this.pending = undefined
    this.socket?.terminate()
    this.socket = undefined
  }

  private send() {
    const p = this.pending
    if (!p || !this.socket || p.sent >= p.request.length) return
    try {
      const n = this.socket.write(p.request, p.sent, p.request.length - p.sent)
      if (n < 0) this.close()
      else p.sent += n
    } catch {
      this.close()
    }
  }

  private receive(data: Uint8Array) {
    const p = this.pending
    if (!p || p.sent !== p.request.length) return this.close()
    try {
      const reply = p.reader.append(data)
      if (reply) {
        this.pending = undefined
        p.finish(reply)
      }
    } catch (error) {
      this.close(error instanceof PluginError ? error : new PluginError("invalid_output"))
    }
  }

  async exchange(path: Path, limit: number, timeout: number, body?: string): Promise<Reply> {
    if (this.signal.aborted) throw new PluginError("cancelled")
    if (this.failure) throw this.failure
    if (this.pending) throw new PluginError("unavailable")
    const headers = [
      (body === undefined ? "GET " : "POST ") + path + " HTTP/1.1",
      "Host: 127.0.0.1:" + this.port,
      "Authorization: Bearer " + this.app,
      "Accept: application/json",
      "Accept-Encoding: identity",
      "Connection: keep-alive",
    ]
    if (body !== undefined) headers.push("Content-Type: application/json", "Content-Length: " + Buffer.byteLength(body))
    const request = Buffer.from(headers.join("\r\n") + "\r\n\r\n" + (body ?? ""))
    const timer = setTimeout(() => this.close(new PluginError("gateway_timeout")), timeout)
    try {
      return await new Promise<Reply>((finish, fail) => {
        this.pending = { request, reader: new ReplyReader(limit), sent: 0, finish, fail }
        if (this.socket) {
          if (this.socket.readyState !== 1) this.close()
          else this.send()
          return
        }
        void Bun.connect({
          hostname: "127.0.0.1",
          port: this.port,
          socket: {
            open: socket => {
              if (this.failure) socket.terminate()
              else {
                this.socket = socket
                this.send()
              }
            },
            data: (_, data) => this.receive(data),
            drain: () => this.send(),
            close: () => this.close(),
            end: () => this.close(),
            error: () => this.close(),
            connectError: () => this.close(),
          },
        }).catch(() => this.close())
      })
    } finally {
      clearTimeout(timer)
    }
  }
}

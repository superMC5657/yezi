import { PluginError } from "@yezi/plugin-sdk/v2"

const maxHead = 16 * 1024
const maxFraming = 64 * 1024

export type Reply = { status: number, bytes: Uint8Array }

// A single HTTP/1.1 reply, with no pipelining, compression, upgrades or implicit reconnect.
export class ReplyReader {
  private readonly raw: Buffer
  private used = 0
  private start = 0
  private status = 0
  private size?: number
  private chunks: Buffer[] = []
  private content = 0
  private cursor = 0
  private next?: number

  constructor(private readonly limit: number) {
    this.raw = Buffer.alloc(limit + maxHead + maxFraming)
  }

  append(data: Uint8Array): Reply | undefined {
    const before = this.used
    this.used += data.byteLength
    if (this.used > this.raw.length) throw new PluginError("limit")
    this.raw.set(data, before)
    const raw = this.raw.subarray(0, this.used)
    if (!this.start) {
      const end = raw.indexOf("\r\n\r\n", Math.max(0, before - 3))
      if (end < 0 && raw.length <= maxHead) return
      if (end < 0 || end + 4 > maxHead) throw new PluginError("limit")
      this.head(raw.toString("latin1", 0, end))
      this.cursor = this.start = end + 4
    }
    if (this.size !== undefined) {
      if (raw.length < this.start + this.size) return
      if (raw.length !== this.start + this.size) throw new PluginError("invalid_output")
      return { status: this.status, bytes: raw.subarray(this.start) }
    }
    while (this.cursor < raw.length) {
      if (this.next === undefined) {
        const eol = raw.indexOf("\r\n", this.cursor)
        if (eol < 0) {
          if (raw.length - this.cursor > 128) throw new PluginError("invalid_output")
          return
        }
        const line = raw.toString("latin1", this.cursor, eol)
        if (!/^[0-9a-fA-F]{1,12}$/.test(line)) throw new PluginError("invalid_output")
        this.next = parseInt(line, 16)
        this.cursor = eol + 2
        if (this.content + this.next > this.limit) throw new PluginError("limit")
      }
      const end = this.cursor + this.next
      if (raw.length < end + 2) return
      if (raw[end] !== 13 || raw[end + 1] !== 10) throw new PluginError("invalid_output")
      if (!this.next) {
        if (end + 2 !== raw.length) throw new PluginError("invalid_output")
        return { status: this.status, bytes: Buffer.concat(this.chunks, this.content) }
      }
      this.chunks.push(raw.subarray(this.cursor, end))
      this.content += this.next
      this.cursor = end + 2
      this.next = undefined
      if (this.cursor - this.start - this.content > maxFraming) throw new PluginError("limit")
    }
  }

  private head(header: string) {
    const [first, ...lines] = header.split("\r\n")
    const match = /^HTTP\/1\.1 ([1-5]\d\d)(?: |$)/.exec(first)
    if (!match) throw new PluginError("invalid_output")
    this.status = Number(match[1])
    if (this.status >= 300 && this.status < 400) throw new PluginError("unavailable")
    if (this.status === 401 || this.status === 403) throw new PluginError("gateway_auth")
    if (this.status === 429) throw new PluginError("rate_limited")
    if (this.status === 408 || this.status === 504) throw new PluginError("gateway_timeout")
    if (this.status === 413) throw new PluginError("limit")
    if (this.status >= 500) throw new PluginError("unavailable")
    const headers = new Headers()
    for (const line of lines) {
      const colon = line.indexOf(":")
      if (colon < 1 || /\s/.test(line.slice(0, colon))) throw new PluginError("invalid_output")
      headers.append(line.slice(0, colon), line.slice(colon + 1).trim())
    }
    const coding = headers.get("transfer-encoding")
    const length = headers.get("content-length")
    if (headers.has("content-encoding") && headers.get("content-encoding") !== "identity") throw new PluginError("invalid_output")
    if (coding?.toLowerCase() === "chunked" && length === null) return
    if (coding !== null || !length || !/^\d+$/.test(length)) throw new PluginError("invalid_output")
    this.size = Number(length)
    if (this.size > this.limit) throw new PluginError("limit")
  }
}

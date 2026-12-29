import { expect, test } from "bun:test"
import { ReplyReader } from "../magpie/src/response"
import { loopback } from "./loopback"
import { magpie } from "../magpie/src/client"
import { mockOptions } from "@yezi/plugin-sdk/v2/testing"

const head = "HTTP/1.1 200 OK\r\n"
const chunked = head + "Transfer-Encoding: chunked\r\n\r\n"

test("framed responses can arrive one byte at a time, including a multibyte character", () => {
  const payload = JSON.stringify({ text: "叶子" })
  const bytes = Buffer.from(payload)
  const chunks = [bytes.subarray(0, 3), bytes.subarray(3, 11), bytes.subarray(11)]
  const encoded = Buffer.concat([Buffer.from(chunked), ...chunks.flatMap(c =>
    [Buffer.from(c.length.toString(16) + "\r\n"), c, Buffer.from("\r\n")]), Buffer.from("0\r\n\r\n")])
  const plain = Buffer.from(head + "Content-Length: " + bytes.length + "\r\n\r\n" + payload)
  for (const block of [encoded, plain]) {
    const reader = new ReplyReader(bytes.length)
    for (let i = 0; i < block.length - 1; i++) expect(reader.append(block.subarray(i, i + 1))).toBeUndefined()
    const out = reader.append(block.subarray(-1))
    expect(out?.status).toBe(200)
    expect(out?.bytes).toEqual(bytes)
  }
})

test("malformed boundaries, ambiguous framing, extra replies and oversized messages fail closed", () => {
  for (const reply of [
    head + "Content-Length: 5\r\n\r\n",
    head + "Content-Length: 1\r\nContent-Length: 1\r\n\r\na",
    head + "Content-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
    head + "Content-Length: 1\r\n\r\nax",
    head + "Content-Encoding: gzip\r\nContent-Length: 1\r\n\r\na",
    chunked + "5\r\n", chunked + "G\r\n", chunked + "0\r\n\r\nX",
    chunked + "1\r\nXab", head + "X: " + "x".repeat(16 * 1024),
  ]) expect(() => new ReplyReader(4).append(Buffer.from(reply))).toThrow()
})

test("a real chunked model response parses and a stalled hello is time limited", async () => {
  using server = loopback()
  const api = magpie("magpie-yezi-translate", { port: async () => server.port, probeMs: 85 })
  server.routes.models = () => new Response(new ReadableStream({
    async start(out) {
      out.enqueue(Buffer.from('{"data":['))
      await Bun.sleep(5)
      out.enqueue(Buffer.from('{"id":"route"}]}'))
      out.close()
    },
  }), { headers: { "Content-Type": "application/json" } })
  expect(await api.model(mockOptions())).toEqual([{ value: "route", label: "route" }])
  server.routes.hello = async () => {
    await Bun.sleep(180)
    return Response.json({ name: "magpie" })
  }
  await expect(api.model(mockOptions())).rejects.toMatchObject({ code: "gateway_timeout" })
  expect(server.requests.map(r => r.path)).toEqual(["/api/hello", "/v1/models", "/api/hello"])
})

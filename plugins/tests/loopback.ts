export type Exchange = {
  path: string
  client: number
  method: string
  authorization: string | null
  body: string
}
export const success = (text: string) => Response.json({
  choices: [{ finish_reason: "stop", message: { role: "assistant", content: text } }],
})

/** All sockets are ephemeral and loopback-only. No proxy, external engine or user config. */
export function loopback() {
  const requests: Exchange[] = []
  const routes = {
    hello: () => Response.json({ name: "magpie", version: "test" }),
    models: () => Response.json({ data: [
      { id: "org/one/A", display_name: "Shared", kind: "chat" },
      { id: "team.group", name: "Shared", owned_by: "group" },
      { id: "vision", kind: "image" }, { id: "embedding", kind: "embedding" },
      { id: "video", kind: "video" }, { id: "svc/rerank", kind: "rerank" },
    ] }),
    chat: () => success("done"),
  } as Record<"hello" | "models" | "chat", (req: Request, exchange: Exchange) => Response | Promise<Response>>
  const server = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    async fetch(req, server) {
      const path = new URL(req.url).pathname
      const exchange = { path, client: server.requestIP(req)!.port, method: req.method,
        authorization: req.headers.get("authorization"), body: await req.text() }
      requests.push(exchange)
      switch (path) {
        case "/api/hello": return routes.hello(req, exchange)
        case "/v1/models": return routes.models(req, exchange)
        case "/v1/chat/completions": return routes.chat(req, exchange)
        default: return new Response(null, { status: 404 })
      }
    },
  })
  return { port: server.port!, requests, routes, stop: () => server.stop(true), [Symbol.dispose]() { void server.stop(true) } }
}

import { definePlugin } from "@yezi/plugin-sdk/v2"
import { magpie } from "./client"

const client = magpie("magpie-yezi")
const translation = magpie("magpie-yezi-translate")
const digest = magpie("magpie-yezi-digest")

function route(consumer?: string) {
  if (consumer === "dev.yezi.translate") return translation
  if (consumer === "dev.yezi.digest") return digest
  return client
}

export default definePlugin({
  commands: {},
  options: { model: client.model },
  preflight: ctx => route(ctx.consumer).preflight(ctx),
  provides: {
    "ai.chat": ctx => route(ctx.consumer).complete(ctx, ctx.request.system, ctx.request.input),
  },
})

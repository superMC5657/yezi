import { expect } from "bun:test"
import type { Gateway } from "../shared/client"

export function fakeGateway(id: string, complete: Gateway["complete"] = async () => { throw Error("No inference expected") }): Gateway {
  return {
    async model(ctx) {
      expect(ctx).not.toHaveProperty("input")
      return [{ label: "Shared", value: id }]
    },
    async preflight(ctx) {
      expect(ctx).not.toHaveProperty("input")
      return ctx.settings.model === id ? "ready" : "configuration_required"
    },
    complete,
  }
}

import { expect, test } from "bun:test"
import { strToU8, zipSync } from "fflate"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { testMarket } from "../test-market"

const source = "http://127.0.0.1:39143/index.json"
const archive = (api: number) => {
  const raw = JSON.parse(readFileSync(join(import.meta.dir, "../../../tests/fixtures/plugins/selection-v2.json"), "utf8"))
  return zipSync({ "plugin.json": strToU8(JSON.stringify({ ...raw, api })) })
}

test("market generation separates official review, third-party review and intentionally invalid fixtures", () => {
  const market = testMarket(source)
  expect(market.add(archive(2)).key).not.toBe(market.official)
  expect(() => market.add(archive(2), { official: true })).toThrow("publisher")
  expect(() => market.add(archive(3))).toThrow()
  expect<number>(market.addRejectionFixture(archive(3)).record.api).toBe(3)
  const official = testMarket(source)
  expect(official.add(archive(2), { official: true }).key).toBe(official.official)
})

test("the signing exercise enforces the same package and manifest limits as the scaffold", () => {
  const { plugins } = Bun.TOML.parse(readFileSync(join(import.meta.dir, "../../../config/yezi.toml"), "utf8")) as
    { plugins: Record<string, number> }
  const market = testMarket(source)
  expect(() => market.add(new Uint8Array(plugins.zip_bytes + 1))).toThrow("Package too large")
  const excessive = zipSync({ "plugin.json": new Uint8Array(plugins.manifest_bytes + 1) })
  expect(() => market.add(excessive)).toThrow("plugin.json")
})

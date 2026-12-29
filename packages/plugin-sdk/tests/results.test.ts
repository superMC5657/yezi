import { expect, test } from "bun:test"
import { mockSelection } from "../src/testing-v2"
import { validateResult, validateOptions } from "../tools/results"
import { readFileSync } from "node:fs"
const { plugins: limits } = Bun.TOML.parse(readFileSync(new URL("../../../config/yezi.toml", import.meta.url), "utf8")) as { plugins: Record<string, number> }
const { input } = mockSelection([{ name: "A", ref: "a" }, { name: "B", ref: "b" }])
const table = {
  type: "table", columns: [{ key: "version", title: "Version" }],
  rows: [{ ref: "b", cells: { version: null } }, { ref: "a", cells: { version: "1.0" } }],
}
test("authors can check rows and quotas offline", () => {
  validateResult(table, "table", input, limits)
  for (const patch of [
    { type: "text" }, { columns: [] }, { columns: [table.columns[0], table.columns[0]] },
    { rows: [table.rows[0]] }, { rows: [table.rows[0], table.rows[0]] },
    { rows: [table.rows[0], { ...table.rows[1], ref: "unknown" }] },
    { rows: [table.rows[0], { ref: "a", cells: { version: "汉".repeat(342) } }] },
    { rows: [table.rows[0], { ref: "a", cells: { version: null, name: "forged" } }] },
    { onclick: "not a supported control" },
  ]) expect(() => validateResult({ ...table, ...patch }, "table", input, limits)).toThrow()
})
test("option labels may repeat but stable values must be unique", () => {
  validateOptions([], limits)
  const oversized = Array.from({length: 600}, (_, i) => ({value: String(i), label: "a".repeat(1024)}))
  expect(() => validateOptions(oversized, limits)).toThrow()
  const a = { value: "group/A", label: "Same" }
  validateOptions([a, { value: "group/B", label: "Same" }], limits)
  for (const bad of [[a, a], [{ ...a, value: "" }], ["v1"], [{...a, unknown: true}]]) {
    expect(() => validateOptions(bad, limits)).toThrow()
  }
})

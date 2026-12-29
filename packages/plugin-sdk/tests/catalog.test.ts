import { expect, test } from "bun:test"
import { mockSelection } from "../src/testing-v2"
import compare from "../fixtures/selection-v2"
import licenses from "../fixtures/licenses-v2"

const items = [
  { name: "甲", ref: "a", license: "MIT" },
  { name: "乙", ref: "b", license: "MPL-2.0" },
  { name: "丙", ref: "c", license: null },
  { name: "丁", ref: "d", license: "MIT" },
]

test("license groups use only selected names, references and licenses", async () => {
  const run = () => licenses.commands.group(mockSelection(items, { locale: "zh-CN" }))
  expect(await run()).toEqual({ type: "text", content: "MIT 2 款\n甲、丁\n\nMPL-2.0 1 款\n乙\n\n未提供许可证 1 款\n丙" })
  expect(() => licenses.commands.group(mockSelection([{ ...items[0], platforms: null }, items[1]]))).toThrow()
})

test("the comparison returns reverse references without manufacturing display names or missing data", async () => {
  const result = await compare.commands.compare(mockSelection(items.slice(0, 2).map(item =>
    ({ ...item, latestVersion: null, platforms: null }))))
  if (result.type !== "table") throw Error("Expected table")
  expect(result.rows[0]).toEqual({ ref: "b", cells: { license: "MPL-2.0", version: null, platforms: null } })
  expect(() => compare.commands.compare(mockSelection(items))).toThrow()
})

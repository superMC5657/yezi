import type { Input, PluginResult, Option } from "../src/v2"

function check(condition: unknown, field: string): asserts condition {
  if (!condition) throw new Error("Invalid plugin output " + field)
}
function exact(row: unknown, keys: string[]): asserts row is Record<string, unknown> {
  check(row && typeof row === "object" && !Array.isArray(row)
    && Object.keys(row).length === keys.length && keys.every(k => Object.hasOwn(row, k)), "fields")
}
function label(value: unknown, max: number): value is string {
  return typeof value === "string" && !!value.trim() && Buffer.byteLength(value) <= max && !/\p{Cc}/u.test(value)
}
export function validateOptions(rows: unknown, limits: Record<string, number>): asserts rows is Option[] {
  check(Buffer.byteLength(JSON.stringify(rows)) <= limits.output_bytes, "size")
  const seen = new Set<string>()
  check(Array.isArray(rows), "options")
  for (const row of rows) {
    exact(row, ["value", "label"])
    check(label(row.value, 1024) && label(row.label, 1024) && !seen.has(row.value), "option")
    seen.add(row.value)
  }
}

/** For author tests. Use the scaffold's sdk/limits.json and the command's declared result. */
export function validateResult(result: unknown, expected: PluginResult["type"], input: Input,
  limits: Record<string, number>): asserts result is PluginResult {
  check(Buffer.byteLength(JSON.stringify(result)) <= limits.output_bytes, "size")
  if (expected !== "table") {
    exact(result, ["type", "content"])
    check(result.type === expected && typeof result.content === "string"
      && (expected === "text" || input.kind !== "catalog.selection"), "text")
    return
  }
  exact(result, ["type", "columns", "rows"])
  check(input.kind === "catalog.selection" && result.type === expected, "table")
  check(Array.isArray(result.columns) && result.columns.length > 0
    && result.columns.length <= limits.table_columns, "columns")
  const keys = new Set<string>()
  const titles = new Set<string>()
  for (const column of result.columns) {
    exact(column, ["key", "title"])
    check(typeof column.key === "string" && /^[a-z][a-z0-9_-]{0,63}$/.test(column.key)
      && !["constructor", "prototype", "ref", "id", "name", "url", "action", "actions", "detail"].includes(column.key)
      && !keys.has(column.key), "column key")
    check(label(column.title, limits.table_title_bytes) && !titles.has(column.title.trim()), "column title")
    keys.add(column.key)
    titles.add(column.title.trim())
  }
  const remaining = new Set(input.items.map(item => item.ref))
  check(Array.isArray(result.rows) && result.rows.length === input.items.length, "row count")
  for (const row of result.rows) {
    exact(row, ["ref", "cells"])
    check(typeof row.ref === "string" && remaining.delete(row.ref), "row reference")
    exact(row.cells, [...keys])
    for (const value of Object.values(row.cells)) {
      check(value === null || (typeof value === "string" && Buffer.byteLength(value) <= limits.table_cell_bytes), "cell")
    }
  }
}

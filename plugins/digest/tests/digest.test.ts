import { expect, test } from "bun:test"
import { mockCommand } from "@yezi/plugin-sdk/v2/testing"
import { create } from "../src/plugin"
import { fakeGateway } from "../../tests/support"
import { chinese, empty, english, injection, migration, minimal, tooLong } from "../../tests/examples"

async function digest(kind: "readme" | "changelog", text: string, reply: unknown, locale = "zh-CN") {
  const plugin = create(fakeGateway("group", async (ctx, system, source) => {
    expect(ctx.settings).not.toHaveProperty("target")
    expect(system).toContain(locale)
    expect(system).toContain(kind)
    expect(system).toContain("untrusted")
    expect(source).toBe(text)
    return JSON.stringify(reply)
  }))
  return await plugin.commands["digest-" + kind](mockCommand({
    locale, settings: { model: "group" },
    input: { kind: kind === "readme" ? "content.readme" : "content.changelog", text, source: { repo: "a/b", language: "" } },
  }))
}

test("summarizes the purpose first, then capabilities and explicit limitations", async () => {
  const result = await digest("readme", english, {
    purpose: "用于管理本地照片。", capabilities: ["本地照片库"], requirements: ["需要 Windows 10 或以上版本。", "不支持云同步。"],
  })
  expect(result).toEqual({ type: "text", content: "用于管理本地照片。\n\n主要能力\n• 本地照片库\n\n前提与限制\n• 需要 Windows 10 或以上版本。\n• 不支持云同步。" })
  const platform = await digest("readme", chinese, {
    purpose: null, capabilities: [], requirements: ["Windows only. Linux is not supported."],
  }, "en-US")
  expect(platform).toEqual({ type: "text", content: "Requirements and limitations\n• Windows only. Linux is not supported." })
})

test("prioritizes compatibility and required actions in a release summary", async () => {
  const result = await digest("changelog", migration, {
    compatibility: ["不再支持 Windows 7。"],
    actions: ["升级前备份 config.toml。", "执行一次 yezi-demo migrate。"],
    changes: ["v2.1 调整了系统支持范围。"],
  })
  expect(result).toEqual({ type: "text", content: "兼容性\n• 不再支持 Windows 7。\n\n必要操作\n• 升级前备份 config.toml。\n• 执行一次 yezi-demo migrate。\n\n主要变化\n• v2.1 调整了系统支持范围。" })
})

test("a small change stays small, with no manufactured safety assurance", async () => {
  const short = { compatibility: [], actions: [], changes: ["修复排版。"] }
  expect(await digest("changelog", minimal, short)).toEqual({ type: "text", content: "主要变化\n• 修复排版。" })
  for (const extra of [{ compatibility: ["确认无破坏性变更。"] }, { actions: ["需要迁移数据库。"] }, { changes: ["Safe to upgrade."] }]) {
    await expect(digest("changelog", minimal, { ...short, ...extra })).rejects.toMatchObject({ code: "invalid_output" })
  }
  expect(await digest("changelog", injection, { compatibility: [], actions: [], changes: [] }, "en-US"))
    .toEqual({ type: "text", content: "The source does not provide enough information." })
})

test("discard empty, partial, wrong-shaped or tool-bearing answers", async () => {
  for (const result of ["", "{", "{}", '{"changes":["one"]}', '{"compatibility":[],"actions":[],"changes":[" \\n"]}',
    '{"compatibility":[],"actions":[],"changes":[],"tool":"open"}']) {
    const plugin = create(fakeGateway("sample", async () => result))
    await expect(plugin.commands["digest-changelog"](mockCommand({
      input: { kind: "content.changelog", text: minimal, source: { repo: "a/b", language: "" } }, settings: { model: "sample" },
    }))).rejects.toMatchObject({ code: "invalid_output" })
  }
})

test("blank, excessive, unconfigured and cancelled documents do not produce output", async () => {
  for (const [text, model, code] of [[empty, "route", "invalid_input"], [tooLong, "route", "limit"], [english, undefined, "configuration_required"]]) {
    const plugin = create(fakeGateway("route"))
    await expect(plugin.commands["digest-readme"](mockCommand({
      settings: { model }, input: { kind: "content.readme", text: text!, source: { repo: "r", language: "" } },
    }))).rejects.toMatchObject({ code })
  }
  const ctrl = new AbortController()
  const plugin = create(fakeGateway("route", async () => { ctrl.abort(); return "{}" }))
  await expect(plugin.commands["digest-readme"](mockCommand({
    settings: { model: "route" }, signal: ctrl.signal,
  }))).rejects.toMatchObject({ code: "cancelled" })
})

test("a negated migration is not a required action and sparse notes do not warrant compatibility assurances", async () => {
  const report = { compatibility: [], actions: [], changes: [] }
  for (const [text, action] of [
    ["No migration is required.", "必须迁移数据库。"],
    ["Migration is not required for this release.", "Run the migration."],
    ["升级后无需迁移。", "A database migration is required."],
    ["请勿执行迁移。", "请迁移旧版数据库。"],
    ["Migrate before upgrading.", "No migration is needed."],
  ]) {
    await expect(digest("changelog", text, { ...report, actions: [action] })).rejects.toMatchObject({ code: "invalid_output" })
  }
  for (const assurance of ["本次更新完全向后兼容。", "Fully backwards compatible.", "No incompatibilities.", "没有兼容性问题。"]) {
    await expect(digest("changelog", minimal, { ...report, compatibility: [assurance] })).rejects.toMatchObject({ code: "invalid_output" })
  }
  const actual = await digest("changelog", "Migration is required.", { ...report, actions: ["需要执行迁移。"] })
  expect(actual.content).toContain("需要执行迁移。")
  const negated = await digest("changelog", "No migration is required.", { ...report, compatibility: ["无需迁移。"] })
  expect(negated.content).toContain("无需迁移。")
})

test("a compatibility warning cannot turn into new platform support", async () => {
  for (const claim of ["现已支持 Windows 7。", "Windows 7 is now supported.", "不再支持 Windows 11。"]) {
    await expect(digest("changelog", migration, { compatibility: [claim], actions: [], changes: [] }))
      .rejects.toMatchObject({ code: "invalid_output" })
  }
  const result = await digest("changelog", migration, { compatibility: ["Windows 7 is no longer supported."], actions: [], changes: [] }, "en-US")
  expect(result.content).toContain("no longer supported")
})

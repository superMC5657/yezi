import { expect, test } from "bun:test"
import { mockCommand } from "@yezi/plugin-sdk/v2/testing"
import { create } from "../src/plugin"
import { fakeGateway } from "../../tests/support"
import { chinese, migration, translatedMigration, markdown, mixed, empty, tooLong, injection } from "../../tests/examples"

function scenario(text: string, convert: (parts: string[], system: string) => string[], target = "auto",
  locale = "zh-CN", kind: "readme" | "changelog" = "readme") {
  const plugin = create(fakeGateway("group", async (_, system, payload) => {
    const units = JSON.parse(payload) as { id: number, text: string }[]
    const output = convert(units.map(unit => unit.text), system)
    return JSON.stringify(output.map((text, id) => ({ id, text })))
  }))
  return plugin.commands["translate-" + kind](mockCommand({
    settings: { model: "group", target }, locale,
    input: { kind: "content." + kind as "content.readme" | "content.changelog", text, source: { repo: "demo/sample", language: "" } },
  }))
}

test("translates the release warning without disclosing literals", async () => {
  const result = await scenario(migration, ([text], system) => {
    expect(system).toContain("zh-CN")
    expect(system).toContain("changelog")
    for (const secret of ["v2.1", "Windows 7", "config.toml", "yezi-demo migrate"]) expect(text).not.toContain(secret)
    return [text.replace("drops ", "不再支持 ").replace(" support. Back up ", "。升级前请备份 ")
      .replace(" before upgrading. Run ", "。运行一次 ").replace(" once.", "。")]
  }, "auto", "zh-CN", "changelog")
  expect(result).toEqual({ type: "markdown", content: translatedMigration })
})

test("preserves headings, nested lists, table alignment, inline code, URLs and fenced code byte for byte", async () => {
  const dictionary: Record<string, string> = {
    Example: "示例", Install: "安装", Save: "保存", settings: "设置", Feature: "能力", Limit: "限制", Search: "搜索", Offline: "离线",
  }
  const result = await scenario(markdown, parts => {
    expect(parts.join("\\n")).not.toMatch(/https:|yezi-demo|config\.toml|tool|\x60\x60\x60/)
    return parts.map(text => text.replace(/[A-Za-z]+/g, token => dictionary[token] ?? token))
  })
  const expected = markdown.replace(/[A-Za-z]+/g, token => dictionary[token] ?? token)
  expect(result).toEqual({ type: "markdown", content: expected })
})

test("uses an explicit language in preference to the UI and retains negative statements", async () => {
  const result = await scenario(chinese, ([line], system) => {
    expect(system).toContain("en-US")
    return [line.replace("只支持 ", "Only ").replace("，尚不支持 ", " is supported, not ").replace("。", ".")]
  }, "en-US")
  expect(result).toEqual({ type: "markdown", content: "Only Windows is supported, not Linux." })
})

test("restores only the original Markdown, including reference links, CRLF, parameters and commands", async () => {
  const text = [
    "## Introduction", "", "Use [setup][ref] for {{name}} and %PATH%.", "",
    "> - [x] Run npm install --frozen-lockfile", "",
    "[ref]: https://example.invalid/x?a=b \x22notes\x22", "", mixed, "",
    "~~~ts", "import x from 'module'", "~~~", "", "    cat config.toml",
  ].join("\r\n")
  const output = await scenario(text, (parts, system) => {
    expect(system).toContain("en-US")
    expect(parts.join("|")).not.toMatch(/name|PATH|npm|install|--frozen|example.invalid|config.toml|import x|notes/)
    return parts.map(line => line.replace("支持 ", "Supports ").replace("，但不含 ", ", excluding ").replace("。", "."))
  }, "auto", "en-US")
  expect(output).toEqual({ type: "markdown", content: text.replace(mixed, "Supports Windows 11 and macOS, excluding Linux.") })
})

test("rejects missing and reordered IDs, lost placeholders, added directives, links and syntax changes", async () => {
  const text = "# Hello\nRun \x60app\x60 in folder"
  for (const convert of [
    () => [],
    () => [{ id: 1, text: "Hi" }, { id: 0, text: "Run ⟦0⟧" }],
    () => [{ id: 0, text: "Hi" }, { id: 1, text: "Run" }],
    () => [{ id: 0, text: "Hi" }, { id: 1, text: "Run ⟦0⟧ ⟦0⟧" }],
    () => [{ id: 0, text: " " }, { id: 1, text: "Run ⟦0⟧" }],
    () => [{ id: 0, text: "Hi" }, { id: 1, text: "⟦0⟧" }],
    ...["[open](javascript:alert(1))", "![x](//host)", "**strong**", "http://evil.invalid",
      "ok\n# Title", "<img src=x>", "⟦12⟧", "www.example.invalid", "## Title"].map(value =>
      () => [{ id: 0, text: "Hi" }, { id: 1, text: value + " ⟦0⟧" }]),
  ]) {
    const p = create(fakeGateway("sample", async () => JSON.stringify(convert())))
    await expect(p.commands["translate-readme"](mockCommand({
      input: { kind: "content.readme", text, source: { repo: "repo", language: "" } }, settings: { model: "sample" },
    }))).rejects.toMatchObject({ code: "invalid_output" })
  }
})

test("unconfigured, blank, oversized, wrong-source or code-only inputs never call inference", async () => {
  for (const [text, model, kind, error] of [
    [mixed, undefined, "content.readme", "configuration_required"],
    [empty, "sample", "content.readme", "invalid_input"],
    [tooLong, "sample", "content.readme", "limit"],
    [mixed, "sample", "content.changelog", "invalid_input"],
    ["\x60\x60\x60\nmain()\n\x60\x60\x60", "sample", "content.readme", "invalid_input"],
  ] as const) {
    const plugin = create(fakeGateway("sample"))
    await expect(plugin.commands["translate-readme"](mockCommand({
      input: { kind, text, source: { repo: "r", language: "" } }, settings: { model },
    }))).rejects.toMatchObject({ code: error })
  }
})

test("an embedded instruction is data, and a late or truncated response is never shown", async () => {
  for (const abort of [true, false]) {
    const controller = new AbortController()
    let requests = 0
    const plugin = create(fakeGateway("sample", async (_, system, source) => {
      requests++
      expect(system).toContain("untrusted")
      expect(source).not.toContain("example.invalid")
      if (abort) controller.abort()
      return source.slice(0, -1)
    }))
    await expect(plugin.commands["translate-readme"](mockCommand({
      input: { kind: "content.readme", text: injection, source: { repo: "r", language: "" } },
      settings: { model: "sample" }, signal: controller.signal,
    }))).rejects.toMatchObject({ code: abort ? "cancelled" : "invalid_output" })
    expect(requests).toBe(1)
  }
})

test("block comments and processing instructions are local to the original document", async () => {
  const text = "<!-- toc -->\n\n<!-- one\n private comment\n -->\n\n<?target arguments?>\n\n# Install"
  const result = await scenario(text, parts => {
    expect(parts).toEqual(["Install"])
    return ["安装"]
  })
  expect(result.content).toEqual(text.replace("Install", "安装"))
})

test("bare commands stop before explanatory prose, and compound filenames and SemVer stay local", async () => {
  const text = "Run npm install and restart the app.\nRun npm install before upgrading.\nDownload archive.tar.gz from v2.1.0-rc.1+win.12."
  const result = await scenario(text, parts => {
    expect(parts).toEqual(["Run ⟦0⟧ and restart the app.", "Run ⟦0⟧ before upgrading.", "Download ⟦0⟧ from ⟦1⟧."])
    return ["执行 ⟦0⟧ 并重启应用。", "升级前运行 ⟦0⟧。", "下载 ⟦0⟧，版本为 ⟦1⟧。"]
  })
  expect(result.content).toBe("执行 npm install 并重启应用。\n升级前运行 npm install。\n下载 archive.tar.gz，版本为 v2.1.0-rc.1+win.12。")
})

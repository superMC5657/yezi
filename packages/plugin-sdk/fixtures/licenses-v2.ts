import { definePlugin, type Selection } from "@yezi/plugin-sdk/v2"

export default definePlugin<Selection>({
  commands: {
    group({ input, locale, signal }) {
      signal.throwIfAborted()
      if (Object.keys(input).sort().join() !== "items,kind" || input.kind !== "catalog.selection") throw Error("Unexpected input")
      const en = locale.startsWith("en")
      const groups = new Map<string, string[]>()
      for (const app of input.items) {
        if (Object.keys(app).sort().join() !== "license,name,ref") throw Error("Unexpected fields")
        const license = app.license ?? (en ? "Unknown license" : "未提供许可证")
        groups.set(license, [...groups.get(license) ?? [], app.name])
      }
      const content = [...groups].map(([key, names]) =>
        key + " " + names.length + (en ? (names.length === 1 ? " app" : " apps") : " 款") + "\n" +
        names.join(en ? ", " : "、")).join("\n\n")
      return { type: "text", content }
    },
  },
})

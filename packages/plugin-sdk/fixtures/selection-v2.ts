import { definePlugin, type Selection } from "@yezi/plugin-sdk/v2"

export default definePlugin<Selection>({
  commands: {
    compare({ input, signal }) {
      signal.throwIfAborted()
      if (Object.keys(input).sort().join() !== "items,kind" || input.kind !== "catalog.selection" ||
        input.items.some(app => Object.keys(app).sort().join() !== "latestVersion,license,name,platforms,ref")) {
        throw Error("Unexpected fields")
      }
      return {
        type: "table",
        columns: [
          { key: "license", title: "License" },
          { key: "version", title: "Version" },
          { key: "platforms", title: "Platforms" },
        ],
        rows: input.items.map(app => ({
          ref: app.ref,
          cells: { license: app.license ?? null, version: app.latestVersion ?? null, platforms: app.platforms?.join(", ") ?? null },
        })).reverse(),
      }
    },
  },
})

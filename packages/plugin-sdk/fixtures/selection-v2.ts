import { definePlugin, type Selection } from "@yezi/plugin-sdk/v2"

export default definePlugin<Selection>({
  commands: {
    compare({ input, signal }) {
      signal.throwIfAborted()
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

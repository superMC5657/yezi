import { cpSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import sdk from "./package.json"
import config from "./tsconfig.json"

export function pluginLimits() {
  const raw = readFileSync(join(import.meta.dir, "../../config/yezi.toml"), "utf8")
  const { plugins } = Bun.TOML.parse(raw) as { plugins: Record<string, number> }
  const { manifest_bytes, unpacked_bytes, zip_bytes, output_bytes, table_columns, table_title_bytes, table_cell_bytes } = plugins
  return { manifest_bytes, unpacked_bytes, zip_bytes, output_bytes, table_columns, table_title_bytes, table_cell_bytes }
}

const localName = "yezi-local-plugin"
export function scaffold(destination: string, api: 1 | 2 = 1) {
  const dir = resolve(destination)
  mkdirSync(dir, { recursive: true })
  if (readdirSync(dir).length) throw new Error("Choose an empty directory")
  const copy = (src: string, dst: string) =>
    cpSync(join(import.meta.dir, src), join(dir, dst), { recursive: true })
  copy(api === 2 ? "template-v2" : "template", ".")
  copy("src", "sdk/src")
  copy("tools", "sdk/tools")
  const json = (file: string, value: unknown) =>
    writeFileSync(join(dir, file), JSON.stringify(value, null, 2) + "\n")
  json("package.json", {
    name: localName, private: true, type: "module", packageManager: sdk.packageManager,
    scripts: {
      dev: "bun --no-install sdk/tools/build.ts dev",
      build: "bun --no-install sdk/tools/build.ts build",
      typecheck: "tsc --noEmit",
    },
    devDependencies: sdk.devDependencies,
  })
  json("tsconfig.json", {
    ...config,
    compilerOptions: {
      ...config.compilerOptions,
      paths: {
        "@yezi/plugin-sdk/v2": ["./sdk/src/v2.ts"],
        "@yezi/plugin-sdk/v2/testing": ["./sdk/src/testing-v2.ts"],
        "@yezi/plugin-sdk": [api === 2 ? "./sdk/src/v2.ts" : "./sdk/src/index.ts"],
        "@yezi/plugin-sdk/testing": [api === 2 ? "./sdk/src/testing-v2.ts" : "./sdk/src/testing.ts"],
      },
    },
  })
  const read = (name: string) => readFileSync(join(import.meta.dir, name), "utf8")
  writeFileSync(join(dir, "bun.lock"), read("bun.lock").replace(sdk.name, localName))
  json("sdk/limits.json", pluginLimits())
  writeFileSync(join(dir, ".gitignore"), "node_modules/\ndist/\n")
  return dir
}

if (import.meta.main) {
  if (!process.argv[2]) throw new Error("Usage: bun create.ts <empty-directory>")
  if (process.argv[3] && process.argv[3] !== "--api=2") throw new Error("Expected --api=2")
  console.log(scaffold(process.argv[2], process.argv[3] ? 2 : 1))
  console.log("Inside the new project, run bun install --frozen-lockfile --ignore-scripts, then bun run dev")
}

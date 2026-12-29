import { cpSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import sdk from "./package.json"
import config from "./tsconfig.json"

const localName = "yezi-local-plugin"
export function scaffold(destination: string) {
  const dir = resolve(destination)
  mkdirSync(dir, { recursive: true })
  if (readdirSync(dir).length) throw new Error("Choose an empty directory")
  const copy = (src: string, dst: string) =>
    cpSync(join(import.meta.dir, src), join(dir, dst), { recursive: true })
  copy("template", ".")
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
        "@yezi/plugin-sdk": ["./sdk/src/index.ts"],
        "@yezi/plugin-sdk/testing": ["./sdk/src/testing.ts"],
      },
    },
  })
  const read = (name: string) => readFileSync(join(import.meta.dir, name), "utf8")
  writeFileSync(join(dir, "bun.lock"), read("bun.lock").replace(sdk.name, localName))
  const { plugins } = Bun.TOML.parse(read("../../config/yezi.toml")) as { plugins: Record<string, number> }
  const { manifest_bytes, unpacked_bytes, zip_bytes } = plugins
  json("sdk/limits.json", { manifest_bytes, unpacked_bytes, zip_bytes })
  writeFileSync(join(dir, ".gitignore"), "node_modules/\ndist/\n")
  return dir
}

if (import.meta.main) {
  if (!process.argv[2]) throw new Error("Usage: bun create.ts <empty-directory>")
  console.log(scaffold(process.argv[2]))
  console.log("Inside the new project, run bun install --frozen-lockfile --ignore-scripts, then bun run dev")
}

import {
  existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync,
  renameSync, rmSync, writeFileSync,
} from "node:fs"
import { join, resolve } from "node:path"
import { isBuiltin } from "node:module"
import { zipSync } from "fflate"
import ts from "typescript"
import { parseManifest } from "./manifest"

const files = ["plugin.json", "index.js", "README.md", "LICENSE"]

/** Runtime builtin imports are empty in API v1. Web globals remain available. */
export function checkBundle(code: string) {
  const tree = ts.createSourceFile("index.js", code, ts.ScriptTarget.ESNext, false, ts.ScriptKind.JS)
  function visit(node: ts.Node) {
    if (ts.isImportDeclaration(node) || (ts.isExportDeclaration(node) && node.moduleSpecifier)
        || node.kind === ts.SyntaxKind.ImportKeyword || (ts.isIdentifier(node)
        && ["require", "__require", "dlopen"].includes(node.text))) {
      throw new Error("Runtime imports, require and native modules are unsupported")
    }
    ts.forEachChild(node, visit)
  }
  visit(tree)
}

async function bundle(root: string) {
  const result = await Bun.build({
    entrypoints: [join(root, "src", "index.ts")],
    tsconfig: join(root, "tsconfig.json"),
    target: "browser", format: "esm", splitting: false,
    minify: { whitespace: true },
    plugins: [{
      name: "script-only",
      setup(build) {
        build.onResolve({ filter: /.*/ }, ({ path }) => {
          if (isBuiltin(path) || /^(?:https?:|bun:|data:)|\.(?:node|dll|so|dylib|wasm)(?:$|[?#])/i.test(path)) {
            throw new Error("Use inline JavaScript dependencies only")
          }
          return undefined
        })
      },
    }],
  })
  if (!result.success || result.outputs.length !== 1 || result.outputs[0].kind !== "entry-point") {
    throw new Error("Plugin must produce a single JavaScript file")
  }
  const code = await result.outputs[0].text()
  checkBundle(code)
  return Buffer.from(code)
}

function verify(dir: string) {
  const proc = Bun.spawnSync({
    cmd: [process.execPath, "--no-install", "--no-env-file", join(import.meta.dir, "verify.ts")],
    cwd: dir, timeout: 5000, stdout: "ignore", stderr: "ignore",
  })
  if (proc.exitCode !== 42) {
    throw new Error("Module failed to load or exports do not match plugin.json")
  }
}

function publish(dir: string, target: string, previous: string) {
  if (existsSync(target)) {
    if (!lstatSync(target).isDirectory() || readdirSync(target).some(f =>
        !files.includes(f) || !lstatSync(join(target, f)).isFile())) {
      throw new Error("Unexpected files in dist/dev")
    }
    renameSync(target, previous)
  }
  try {
    renameSync(dir, target)
  } catch (error) {
    if (existsSync(previous)) renameSync(previous, target)
    throw error
  }
}

export async function build(project: string, archive: boolean) {
  if (Bun.version !== "1.5.0") throw new Error("Use Bun 1.5.0 for reproducible output")
  const root = resolve(project)
  const limits = JSON.parse(readFileSync(join(root, "sdk/limits.json"), "utf8"))
  const read = (file: string) => {
    const path = join(root, file)
    if (!lstatSync(path).isFile()) throw new Error("Expected a regular file: " + file)
    return readFileSync(path)
  }
  const raw = read("plugin.json")
  if (raw.length > limits.manifest_bytes) throw new Error("plugin.json exceeds manifest_bytes")
  const manifest = parseManifest(new TextDecoder("utf-8", { fatal: true }).decode(raw))
  const payload = {
    "plugin.json": raw,
    "index.js": await bundle(root),
    "README.md": read("README.md"),
    "LICENSE": read("LICENSE"),
  }
  if (Object.values(payload).reduce((sum, b) => sum + b.length, 0) > limits.unpacked_bytes) {
    throw new Error("Package exceeds unpacked_bytes")
  }
  const dist = join(root, "dist")
  mkdirSync(dist, { recursive: true })
  const stage = mkdtempSync(join(dist, ".build-"))
  const entry = join(stage, "entry")
  const dev = join(dist, "dev")
  try {
    mkdirSync(entry)
    for (const [name, bytes] of Object.entries(payload)) writeFileSync(join(entry, name), bytes)
    verify(entry)
    if (!archive) {
      publish(entry, dev, join(stage, "old"))
      return dev
    }
    // DOS timestamps are local. Fixed local midnight gives the same bytes in every time zone.
    const zip = zipSync(payload, { level: 9, mtime: new Date(1980, 0, 1) })
    if (zip.length > limits.zip_bytes) throw new Error("Package exceeds zip_bytes")
    const path = join(dist, manifest.id + "-" + manifest.version + ".zip")
    writeFileSync(join(stage, "package.zip"), zip)
    renameSync(join(stage, "package.zip"), path)
    return path
  } finally {
    rmSync(stage, { recursive: true, force: true })
  }
}

if (import.meta.main) console.log(await build(process.cwd(), process.argv[2] === "build"))

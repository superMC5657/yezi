import { copyFileSync, cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { basename, join } from "node:path"
import { scaffold } from "../packages/plugin-sdk/create"
import { build } from "../packages/plugin-sdk/tools/build"

export const packages = ["translate", "digest", "magpie", "openai"] as const
export type Project = typeof packages[number]

// Build each package in a fresh v2 scaffold so no sibling plugin can leak into the ZIP.
export async function pack(name: Project, output = join(import.meta.dir, name, "dist")) {
  if (!packages.some(p => p === name)) throw Error("Unknown plugin package")
  const source = join(import.meta.dir, name)
  // Resolve only build-time libraries installed under this project's locked package.
  const scratch = join(source, "dist")
  mkdirSync(scratch, { recursive: true })
  const stage = mkdtempSync(join(scratch, ".v2-"))
  try {
    const project = scaffold(stage, 2)
    for (const file of ["plugin.json", "README.md", "LICENSE"]) copyFileSync(join(source, file), join(project, file))
    cpSync(join(source, "src"), join(project, name, "src"), { recursive: true })
    cpSync(join(import.meta.dir, "shared"), join(project, "shared"), { recursive: true })
    writeFileSync(join(project, "src", "index.ts"), 'export { default } from "../' + name + '/src/index"\n')
    const zip = await build(project, true)
    mkdirSync(output, { recursive: true })
    const dest = join(output, basename(zip))
    copyFileSync(zip, dest)
    return dest
  } finally {
    rmSync(stage, { recursive: true, force: true })
  }
}

if (import.meta.main) {
  const name = process.argv[2] as Project
  console.log(await pack(name, process.argv[3]))
}

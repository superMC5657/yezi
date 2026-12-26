#!/usr/bin/env node
/**
 * 同步版本号到 package.json、根 Cargo.toml ([workspace.package])、根 Cargo.lock（全部 workspace 成员）、apps/tauri/src-tauri/tauri.conf.json。
 *
 * 用法:
 *   pnpm bump <x.y.z> | --patch | --minor | --major [--dry-run]
 */
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')

// 与 xtask 的 semver::Version 一致，核心版本号使用无符号 64 位整数。
const MAX_COMPONENT = (1n << 64n) - 1n
const SEMVER = /^(\d+)\.(\d+)\.(\d+)(?:-([\dA-Za-z-]+(?:\.[\dA-Za-z-]+)*))?(?:\+[\dA-Za-z-]+(?:\.[\dA-Za-z-]+)*)?$/

function parseVersion(value) {
  const parts = value.match(SEMVER)
  if (!parts || parts.slice(1, 4).some(n => /^0\d/.test(n) || n.length > 20 || BigInt(n) > MAX_COMPONENT)
    || parts[4]?.split('.').some(id => /^0\d+$/.test(id))) {
    console.error('错误: 非法版本号 "' + value + '",需符合 semver(如 1.2.3 或 1.2.3-rc.1)')
    process.exit(1)
  }
  return parts.slice(1, 4).map(BigInt)
}

// JSON 顶层 "version": "x.y.z"(取文件中第一个匹配,即根节点 version)
const jsonGet = (s) => s.match(/^(\s*"version":\s*")([^"]+)(")/m)?.[2]
const jsonSet = (s, v) => s.replace(/^(\s*"version":\s*")[^"]+(")/m, `$1${v}$2`)

// 根 Cargo.toml: [workspace.package] 下的 version = "x.y.z"
const workspaceTomlRe = /(\[workspace\.package\][\s\S]*?^version\s*=\s*")([^"]+)(")/m
const workspaceTomlGet = (s) => s.match(workspaceTomlRe)?.[2]
const workspaceTomlSet = (s, v) => s.replace(workspaceTomlRe, `$1${v}$3`)

// 从根 Cargo.toml 解析全部 workspace.members 的 package.name
function resolveWorkspacePackageNames() {
  const rootToml = readFileSync(resolve(ROOT, 'Cargo.toml'), 'utf8')
  const membersBlock = rootToml.match(/members\s*=\s*\[([\s\S]*?)\]/)?.[1] ?? ''
  const memberDirs = [...membersBlock.matchAll(/"([^"]+)"/g)].map((m) => m[1])
  const names = []
  for (const dir of memberDirs) {
    const memberToml = readFileSync(resolve(ROOT, dir, 'Cargo.toml'), 'utf8')
    const name = memberToml.match(/\[package\][\s\S]*?^name\s*=\s*"([^"]+)"/m)?.[1]
    if (name) names.push(name)
  }
  return names
}

const workspacePackages = resolveWorkspacePackageNames()

function lockPkgPattern(pkgName) {
  const escaped = pkgName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return new RegExp(`(name = "${escaped}"\\r?\\nversion = ")([^"]+)(")`)
}

const cargoLockGet = (s) => {
  const versions = workspacePackages.map((name) => s.match(lockPkgPattern(name))?.[2]).filter(Boolean)
  if (versions.length !== workspacePackages.length) return null
  const unique = new Set(versions)
  return unique.size === 1 ? versions[0] : `${versions[0]} (mixed)`
}

const cargoLockSet = (s, v) => {
  let out = s
  for (const name of workspacePackages) {
    out = out.replace(lockPkgPattern(name), `$1${v}$3`)
  }
  return out
}

const TARGETS = [
  { file: 'package.json', label: 'package.json', get: jsonGet, set: jsonSet },
  { file: 'Cargo.toml', label: 'Cargo.toml', get: workspaceTomlGet, set: workspaceTomlSet },
  { file: 'Cargo.lock', label: 'Cargo.lock', get: cargoLockGet, set: cargoLockSet },
  { file: 'apps/tauri/src-tauri/tauri.conf.json', label: 'tauri.conf.json', get: jsonGet, set: jsonSet },
]

function usage() {
  return [
    '用法:',
    '  pnpm bump <x.y.z>                             直接设置版本',
    '  pnpm bump --patch|--minor|--major             基于当前版本递增',
    '  pnpm bump <...> --dry-run                     只预览,不写文件',
  ].join('\n')
}

function parseArgs(argv) {
  const args = { version: null, bump: null, dryRun: false, help: false }
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--dry-run') args.dryRun = true
    else if (a === '--help' || a === '-h') args.help = true
    else if (args.version !== null || args.bump !== null) {
      console.error('错误: 版本号、--patch、--minor 和 --major 只能选择一项。')
      process.exit(1)
    } else if (a === '--patch' || a === '--minor' || a === '--major') args.bump = a.slice(2)
    else if (a === '--version') args.version = argv[++i]?.trim()
    else if (a.startsWith('-')) {
      console.error('未知参数: ' + a + '\n\n' + usage())
      process.exit(1)
    } else args.version = a.trim()
  }
  return args
}

function loadTargets() {
  return TARGETS.map((t) => {
    const abs = resolve(ROOT, t.file)
    const text = readFileSync(abs, 'utf8')
    const current = t.get(text)
    if (!current) {
      console.error(`错误: 无法在 ${t.file} 中定位版本号(文件格式可能已变化)`)
      process.exit(1)
    }
    return { ...t, abs, text, current }
  })
}

function bump(current, type) {
  const parts = parseVersion(current.trim())
  const index = ['major', 'minor', 'patch'].indexOf(type)
  if (parts[index] === MAX_COMPONENT) {
    console.error('错误: 版本号递增超出范围')
    process.exit(1)
  }
  parts[index]++
  return parts.fill(0n, index + 1).join('.')
}

const args = parseArgs(process.argv.slice(2))
if (args.help) {
  console.log(usage())
  process.exit(0)
}

if (workspacePackages.length === 0) {
  console.error('错误: 无法从根 Cargo.toml 解析 workspace.members')
  process.exit(1)
}

const targets = loadTargets()
// 两个发布工具都从 workspace.package.version 递增。
const current = targets.find(t => t.file === 'Cargo.toml').current

let next
if (args.version) {
  parseVersion(args.version)
  next = args.version
} else if (args.bump) {
  next = bump(current, args.bump)
} else {
  console.error(`错误: 未指定版本。\n\n${usage()}`)
  process.exit(1)
}

// 写前校验各文件与工作区版本是否一致。
const outOfSync = targets.filter((t) => t.current !== current)
if (outOfSync.length) {
  console.warn(`警告: 以下文件当前版本与 Cargo.toml(${current})不一致,将一并修正为 ${next}:`)
  for (const t of outOfSync) console.warn(`  - ${t.label}: ${t.current}`)
}

console.log(
  `版本 ${current} -> ${next} (${workspacePackages.length} workspace crates)${args.dryRun ? '  (dry-run,不写文件)' : ''}`,
)

for (const t of targets) {
  const updated = t.set(t.text, next)
  if (updated === t.text) {
    console.log(`  = ${t.label.padEnd(16)}已是 ${next},跳过`)
    continue
  }
  console.log(`  ✎ ${t.label.padEnd(16)}${t.current} -> ${next}`)
  if (!args.dryRun) writeFileSync(t.abs, updated)
}

// 写后复核
if (!args.dryRun) {
  const failed = targets.filter((t) => {
    const text = readFileSync(t.abs, 'utf8')
    return t.get(text) !== next
  })
  if (failed.length) {
    console.error(`错误: 复核未通过 →${failed.map((t) => ` ${t.label}`).join(',')}`)
    process.exit(1)
  }
  console.log(`✔ 四个文件已同步为 ${next}`)
}

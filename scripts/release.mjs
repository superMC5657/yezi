#!/usr/bin/env node
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { selectReleaseRun } from './release-ci.mjs'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const HELP = `
用法: pnpm release [--all | --tauri | --gpui] [--dry-run]

  --all       同时发布 Tauri 稳定版和 GPUI 预览版（默认）
  --tauri     仅发布 Tauri 稳定版（vX.Y.Z）
  --gpui      仅发布 GPUI 预览版（gpui-vX.Y.Z）
  --dry-run   预检所选标签和当前提交的 CI，不创建标签或推送
  -h, --help  显示帮助

先用 pnpm bump 更新版本号并提交到 main。正式发布会推送未同步的提交，
待当前提交的 CI 通过后再推送标签。若一端已发布，请单独选择另一端。
`

function run(command, ...args) {
  return execFileSync(command, args, { cwd: ROOT, encoding: 'utf8' }).trim()
}

function parseArgs(args) {
  const targets = new Set()
  for (const arg of args) {
    if (['--tauri', '--gpui', '--all'].includes(arg)) targets.add(arg)
    else if (['--patch', '--minor', '--major'].includes(arg) || /^\d+\.\d+\.\d+/.test(arg)) {
      throw new Error(`请先使用 pnpm bump ${arg} 修改版本号并提交。`)
    } else if (!['--dry-run', '-h', '--help'].includes(arg)) {
      throw new Error(`未知参数 ${arg}，请使用 --help 查看说明。`)
    }
  }
  if (targets.size > 1) throw new Error('--all、--tauri 和 --gpui 只能选择一个。')
  return {
    target: [...targets][0] ?? '--all',
    dryRun: args.includes('--dry-run'),
    help: args.includes('-h') || args.includes('--help'),
  }
}

function releaseTags(target) {
  const { version } = JSON.parse(readFileSync(resolve(ROOT, 'package.json'), 'utf8'))
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$/.test(version)) {
    throw new Error(`无效版本号 ${version}`)
  }
  const tags = []
  if (target !== '--gpui') tags.push(`v${version}`)
  if (target !== '--tauri') tags.push(`gpui-v${version}`)
  return tags
}

function checkTags(run, tags, headSha) {
  const refs = tags.map(tag => `refs/tags/${tag}`)
  const existing = run('git', 'ls-remote', '--refs', '--tags', 'origin', ...refs)
  if (existing) {
    const taken = existing.split('\n').map(line => line.split('refs/tags/')[1].trim())
    const remaining = tags.filter(tag => !taken.includes(tag))
    const hint = remaining.length
      ? `如需补发，请使用 pnpm release ${remaining[0].startsWith('gpui-') ? '--gpui' : '--tauri'}。`
      : '请先使用 pnpm bump 更新版本号并提交。'
    throw new Error(`远端已存在标签 ${taken.join(', ')}。${hint}`)
  }

  // 推送失败后可复用同一提交上的本地标签，避免覆盖指向其他提交的标签。
  const local = run('git', 'tag', '--list', ...tags).split(/\r?\n/)
  for (const tag of tags) {
    if (local.includes(tag) && run('git', 'rev-parse', `refs/tags/${tag}^{commit}`) !== headSha) {
      throw new Error(`本地标签 ${tag} 指向其他提交，请先检查。`)
    }
  }
  return tags.filter(tag => !local.includes(tag))
}

function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms))
}

async function requireCI(run, repo, currentBranch, headSha) {
  // 检索 CI 任务
  console.log(`🔍 正在检索 GitHub Actions CI 任务...`)
  let runId = null
  let runUrl = null
  const searchStart = Date.now()
  const searchTimeout = 90 * 1000

  while (!runId && Date.now() - searchStart < searchTimeout) {
    try {
      const jsonStr = run(
        'gh', 'run', 'list', '--repo', repo, '--branch', currentBranch, '--commit', headSha,
        '--workflow', 'ci.yml', '--json', 'databaseId,url,event,headBranch,headSha',
      )
      const selected = selectReleaseRun(JSON.parse(jsonStr), currentBranch, headSha)
      if (selected) {
        runId = selected.databaseId
        runUrl = selected.url
        break
      }
    } catch {}
    process.stdout.write('.')
    await sleep(3000)
  }
  console.log('')

  if (!runId) {
    throw new Error(`未找到 ${currentBranch} 分支提交 ${headSha.slice(0, 8)} 的 push 或 workflow_dispatch 全量 CI 任务。`)
  }

  console.log(`🔗 对应 CI 任务: ${runUrl}`)

  // 轮询 CI 状态
  const pollStart = Date.now()
  let finalConclusion = null

  while (true) {
    try {
      const viewJson = run('gh', 'run', 'view', String(runId), '--repo', repo, '--json', 'status,conclusion,jobs')
      const info = JSON.parse(viewJson)

      if (info.status === 'completed') {
        finalConclusion = info.conclusion
        break
      }

      const elapsedSec = Math.floor((Date.now() - pollStart) / 1000)
      const jobsSummary = (info.jobs || [])
        .map(
          (j) =>
            `${j.name}: ${j.status === 'completed' ? (j.conclusion === 'success' ? '✔' : '✖') : '⏳'}`,
        )
        .join(' | ')

      process.stdout.write(`\r⏳ CI 门禁运行中... [${elapsedSec}s] ${jobsSummary} `)
    } catch {}

    await sleep(5000)
  }
  console.log('\n')

  if (finalConclusion !== 'success') {
    throw new Error(`CI 门禁未通过 (${finalConclusion})，未创建标签。查看日志 ${runUrl}`)
  }

  console.log(`✨ CI 门禁已 100% 全绿通过 (success)！`)
}

export async function release(args, execute = run) {
  const { target, dryRun, help } = parseArgs(args)
  if (help) return console.log(HELP)

  const tags = releaseTags(target)
  console.log(`🏷️ ${dryRun ? '[DRY-RUN] ' : ''}目标标签 ${tags.join(', ')}`)
  try {
    execute('gh', '--version')
    execute('gh', 'auth', 'status')
  } catch {
    throw new Error('请安装 GitHub CLI 并执行 gh auth login。')
  }

  const origin = execute('git', 'remote', 'get-url', 'origin')
  const repo = origin.match(/github\.com[:/]([^/]+\/[^/]+?)(?:\.git)?\/?$/)?.[1]
  if (!repo) throw new Error('无法从 origin 识别 GitHub 仓库。')
  const branch = execute('git', 'rev-parse', '--abbrev-ref', 'HEAD')
  if (!['main', 'master'].includes(branch)) throw new Error(`请切换到主分支，当前分支为 ${branch}。`)
  const status = execute('git', 'status', '--porcelain')
  if (status) throw new Error(`请先提交工作区改动。\n${status}`)

  const headSha = execute('git', 'rev-parse', 'HEAD')
  console.log(`📍 目标提交 ${headSha} (${repo})`)
  const missing = checkTags(execute, tags, headSha)
  const unpushed = execute('git', 'log', '@{u}..HEAD', '--oneline')
  if (unpushed) {
    if (dryRun) console.log(`[DRY-RUN] 本地有尚未推送的提交\n${unpushed}`)
    else execute('git', 'push', 'origin', branch)
  }

  await requireCI(execute, repo, branch, headSha)
  if (dryRun) return console.log('[DRY-RUN] 预检通过，未创建标签或推送。')

  for (const tag of missing) {
    execute('git', 'tag', '-a', tag, '-m', `Release ${tag}`, headSha)
  }
  // 双端标签在远端同时创建或同时失败，两个构建工作流仍各自执行。
  execute('git', 'push', '--atomic', 'origin', ...tags.map(tag => `refs/tags/${tag}`))
  console.log(`🎉 已推送 ${tags.join(', ')}，发布进度 https://github.com/${repo}/actions`)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  release(process.argv.slice(2)).catch(err => {
    console.error('❌', err.message)
    process.exitCode = 1
  })
}

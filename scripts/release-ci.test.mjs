import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { release } from './release.mjs'
import { selectReleaseRun } from './release-ci.mjs'

test('release requires full CI for the release branch and commit', () => {
  const runs = JSON.parse(readFileSync(new URL('../tests/fixtures/release-ci.json', import.meta.url), 'utf8'))
  const selected = items => selectReleaseRun(items, 'main', 'abc')?.databaseId
  assert.equal(selected(runs.slice(0, 4)), undefined)
  assert.equal(selected(runs), 5)
  assert.equal(selected(runs.slice(5)), 6)
})

const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'))
const tauri = `v${version}`
const gpui = `gpui-v${version}`

// All Git and GitHub calls stay in memory, including the non-dry-run paths.
function scenario(overrides = {}) {
  const calls = []
  const responses = {
    'git remote get-url origin': 'git@github.com:owner/repo.git',
    'git rev-parse --abbrev-ref HEAD': 'main',
    'git rev-parse HEAD': 'abc',
    'gh run list': JSON.stringify([
      { headBranch: 'main', headSha: 'abc', event: 'push', databaseId: 42, url: 'ci/42' },
    ]),
    'gh run view': JSON.stringify({ status: 'completed', conclusion: 'success' }),
    ...overrides,
  }
  function execute(...args) {
    const command = args.join(' ')
    calls.push(command)
    const key = Object.keys(responses).find(k => command === k || command.startsWith(k + ' '))
    return responses[key] ?? ''
  }
  return {
    calls,
    run: args => release(args, execute),
    writes: () => calls.filter(command => /^git (push|tag -a) /.test(command)),
  }
}

for (const [args, tags] of [
  [[], [tauri, gpui]],
  [['--all'], [tauri, gpui]],
  [['--tauri'], [tauri]],
  [['--gpui'], [gpui]],
]) {
  test(`release ${args[0] ?? 'default'} checks CI once and pushes only selected tags`, async () => {
    const { calls, run, writes } = scenario()
    await run(args)
    const refs = tags.map(tag => `refs/tags/${tag}`).join(' ')
    assert.ok(calls.includes(`git ls-remote --refs --tags origin ${refs}`))
    assert.deepEqual(calls.filter(c => c.startsWith('gh run ')), [
      'gh run list --repo owner/repo --branch main --commit abc --workflow ci.yml --json databaseId,url,event,headBranch,headSha',
      'gh run view 42 --repo owner/repo --json status,conclusion,jobs',
    ])
    assert.deepEqual(writes(), [
      ...tags.map(tag => `git tag -a ${tag} -m Release ${tag} abc`),
      `git push --atomic origin ${refs}`,
    ])
  })

  test(`dry-run ${args[0] ?? 'default'} checks CI without pushing even with local commits`, async () => {
    const { calls, run, writes } = scenario({ 'git log': 'abc local' })
    await run(['--dry-run', ...args])
    assert.ok(calls.some(c => c.startsWith('gh run view ')))
    assert.deepEqual(writes(), [])
  })
}

test('rejects conflicting targets and unknown arguments before running commands', async () => {
  const { calls, run } = scenario()
  await assert.rejects(run(['--all', '--gpui']), /只能选择一个/)
  await assert.rejects(run(['--tauri', '--gpui']), /只能选择一个/)
  await assert.rejects(run(['--gpuii']), /未知参数/)
  assert.deepEqual(calls, [])
})

test('a failed CI run prevents all tag writes', async () => {
  const { run, writes } = scenario({
    'gh run view': JSON.stringify({ status: 'completed', conclusion: 'failure' }),
  })
  await assert.rejects(run([]), /CI 门禁未通过/)
  assert.deepEqual(writes(), [])
})

test('one existing remote tag blocks the whole batch before pushing local commits', async () => {
  const { run, writes } = scenario({
    'git ls-remote': `abc\trefs/tags/${tauri}`,
    'git log': 'abc local',
  })
  await assert.rejects(run([]), /pnpm release --gpui/)
  assert.deepEqual(writes(), [])
})

test('local tags are reusable only at the checked commit', async () => {
  const local = { 'git tag --list': gpui, [`git rev-parse refs/tags/${gpui}^{commit}`]: 'abc' }
  const retry = scenario(local)
  await retry.run(['--gpui'])
  assert.deepEqual(retry.writes(), [`git push --atomic origin refs/tags/${gpui}`])

  const conflict = scenario({ ...local, 'git rev-parse HEAD': 'def' })
  await assert.rejects(conflict.run([]), /指向其他提交/)
  assert.deepEqual(conflict.writes(), [])
})

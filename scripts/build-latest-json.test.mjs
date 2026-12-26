import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const fixture = JSON.parse(readFileSync(new URL('../tests/fixtures/latest-json.json', import.meta.url), 'utf8'))
const script = fileURLToPath(new URL('./build-latest-json.mjs', import.meta.url))

test('latest.json matches the updater contract for direct and mirrored downloads', t => {
  const dir = mkdtempSync(join(tmpdir(), 'yezi-latest-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  for (const [subdir, file, content, sig] of fixture.files) {
    mkdirSync(join(dir, subdir), { recursive: true })
    writeFileSync(join(dir, subdir, file), content)
    if (sig) writeFileSync(join(dir, subdir, file + '.sig'), sig + '\n')
  }
  const run = (...flags) => {
    execFileSync(process.execPath, [
      script, '--name', 'YeZi', '--repo', 'superMC5657/yezi', '--tag', 'v0.2.4',
      '--assets', JSON.stringify(fixture.assets), '--downloads', JSON.stringify(fixture.downloads),
      ...flags,
    ], { cwd: dir })
    return JSON.parse(readFileSync(join(dir, 'latest.json'), 'utf8'))
  }
  const direct = run('--proxy-prefix', '', '--extended')
  assert.equal(direct.version, '0.2.4')
  assert.equal(direct.notes, 'YeZi v0.2.4')
  assert.deepEqual(Object.keys(direct.platforms), fixture.assets.map(a => a.target))
  assert.deepEqual(direct.platforms['windows-x86_64'], fixture.windows)
  assert.equal(direct.downloads.length, fixture.downloads.length)
  assert.equal(direct.downloads[0].sha256, fixture.windows.sha256)
  const prefix = 'https://gh-proxy.com/'
  const mirrored = run('--proxy-prefix', prefix)
  assert.deepEqual(mirrored.platforms['windows-x86_64'], {
    signature: fixture.windows.signature, url: prefix + fixture.windows.url,
  })
  assert.equal(mirrored.downloads, undefined)
})

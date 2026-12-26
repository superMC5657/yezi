import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'

const fixture = JSON.parse(readFileSync(new URL('../tests/fixtures/bump-version.json', import.meta.url), 'utf8'))

for (const eol of ['\n', '\r\n']) {
  test('bump synchronizes only workspace versions with ' + JSON.stringify(eol), t => {
    const root = mkdtempSync(join(tmpdir(), 'yezi-bump-'))
    t.after(() => rmSync(root, { recursive: true, force: true }))
    const script = join(root, 'scripts', 'bump-version.mjs')
    mkdirSync(dirname(script))
    copyFileSync(new URL('./bump-version.mjs', import.meta.url), script)
    for (const { args, expected, current = fixture.version, package: pkg = current } of fixture.cases) {
      const render = (text, next) => text
        .replaceAll('{version}', next ?? current)
        .replaceAll('{package}', next ?? pkg)
        .replaceAll('{other}', next ?? fixture.other)
        .replaceAll('\n', eol)
      for (const [file, text] of Object.entries(fixture.files)) {
        const path = join(root, file)
        mkdirSync(dirname(path), { recursive: true })
        writeFileSync(path, render(text))
      }
      const run = flags => spawnSync(process.execPath, [script, ...args, ...flags], { cwd: root, encoding: 'utf8' })
      const check = next => {
        for (const [file, text] of Object.entries(fixture.files)) {
          assert.equal(readFileSync(join(root, file), 'utf8'), render(text, next), args.join(' ') + ' ' + file)
        }
      }
      if (expected) {
        const preview = run(['--dry-run'])
        assert.equal(preview.status, 0, preview.stderr)
        assert.ok(preview.stdout.includes('-> ' + expected))
        check()
      }
      const result = run([])
      assert.equal(result.status === 0, !!expected, args.join(' ') + ' ' + result.stderr)
      check(expected)
    }
  })
}

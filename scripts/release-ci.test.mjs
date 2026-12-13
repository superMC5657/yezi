import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { selectReleaseRun } from './release-ci.mjs'

test('release requires full CI for the release branch and commit', () => {
  const runs = JSON.parse(readFileSync(new URL('../tests/fixtures/release-ci.json', import.meta.url), 'utf8'))
  const selected = items => selectReleaseRun(items, 'main', 'abc')?.databaseId
  assert.equal(selected(runs.slice(0, 4)), undefined)
  assert.equal(selected(runs), 5)
  assert.equal(selected(runs.slice(5)), 6)
})

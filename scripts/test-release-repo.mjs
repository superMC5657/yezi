// Run from YeZi with a local yezi-catalog checkout. All outputs go to a new temporary directory.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

if (!process.argv[2]) throw new Error('Usage: node scripts/test-release-repo.mjs <yezi-catalog>');
const script = name => import(pathToFileURL(path.resolve(process.argv[2], 'scripts', name + '.mjs')));
const { extractPayload, prepareItem, toAppItem } = await script('ingest-issue');
const { buildCatalogFromApps } = await script('build-catalog');
const { refreshCatalog } = await script('refresh-catalog');
const { reorderCatalogFields } = await script('lib/catalog-shared');
const { validateCatalog } = await script('validate-catalog');
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'yezi-release-'));
console.log('Temporary fixtures', root);
const test = args => execFileSync('cargo', ['test', ...args], {
  env: { ...process.env, YEZI_052_FIXTURE_DIR: root },
  stdio: 'inherit',
});
test(['-p', 'yezi-tauri', '-p', 'yezi-gpui', 'split_draft_']);
globalThis.fetch = () => { throw new Error('Unexpected network request'); };

const version = 'v0.21.1';
const app = 'yetone/cumora';
const target = app + '-releases';
const assets = [
  'Cumora-Setup-0.21.1.exe', 'Cumora-0.21.1-arm64.dmg', 'Cumora-0.21.1.AppImage',
  'cumora_0.21.1_amd64.deb', 'latest.yml', 'Cumora-Setup-0.21.1.exe.blockmap',
].map((name, i) => ({
  name, id: i + 1, size: 20_000_000,
  browser_download_url: `https://github.com/${target}/releases/download/${version}/${name}`,
}));

async function mockRest(url) {
  if (url.endsWith('/repos/' + app)) {
    return Response.json({ name: 'Cumora', license: { spdx_id: 'MIT' }, stargazers_count: 110, forks_count: 15 });
  }
  if (url.endsWith('/repos/' + target + '/releases/latest')) {
    return Response.json({ id: 494102258, tag_name: version, assets });
  }
  if (url === 'https://example.org/cumora.png') {
    return new Response(new Uint8Array(600), { headers: { 'Content-Type': 'image/png' } });
  }
  throw new Error(url);
}

async function mockGraphQL(_url, opts) {
  const { query } = JSON.parse(opts.body);
  assert.match(query, /r0: repository.*"cumora".*stargazerCount/);
  assert.match(query, /r1: repository.*"cumora-releases".*latestRelease/);
  return Response.json({ data: {
    r0: { stargazerCount: 120, forkCount: 17 },
    r1: { latestRelease: { tagName: version, publishedAt: '2026-08-02T01:20:00+08:00' } },
  } });
}

async function roundTrip(client) {
  const payload = fs.readFileSync(path.join(root, client + '.json'), 'utf8');
  const raw = extractPayload('### payload_json\n\n```json\n' + payload + '\n```');
  const { item, reasons } = await prepareItem(raw, {
    today: '2026-12-27', enrich: true, headers: {}, fetchImpl: mockRest, retryDelayMs: 0,
  });
  assert.ok(reasons.some(msg => msg.includes(target)));
  const dir = path.join(root, client, 'apps');
  fs.mkdirSync(path.join(dir, 'yetone'), { recursive: true });
  fs.writeFileSync(path.join(dir, app + '.json'), JSON.stringify(toAppItem(item)));
  const compiled = buildCatalogFromApps(dir);
  await refreshCatalog(compiled, { fetchImpl: mockGraphQL });
  const catalog = compiled.map(reorderCatalogFields);
  assert.deepEqual(validateCatalog(catalog).errors, []);
  assert.equal(catalog[0].id, app);
  assert.equal(catalog[0].release_repo, target);
  assert.equal(catalog[0].default_version, version);
  assert.equal(catalog[0].released_at, '2026-08-01');
  assert.equal(catalog[0].license, 'MIT');
  assert.equal(catalog[0].stars, 120);
  const repeated = buildCatalogFromApps(dir, new Map(catalog.map(i => [i.id, i])));
  assert.deepEqual(catalog, repeated);
  console.log(client, app, target, version, catalog[0].released_at, catalog[0].identifiers);
  return catalog;
}

const tauri = await roundTrip('tauri');
assert.deepEqual(await roundTrip('gpui'), tauri);
fs.writeFileSync(path.join(root, 'catalog.json'), JSON.stringify(tauri));
test(['-p', 'yezi-core', '--lib', 'split_']);

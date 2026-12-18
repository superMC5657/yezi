/** 架构守卫：前端源码禁止直接发起网络请求，且 Tauri CSP 禁止放行外网。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '../../..');
const srcDir = path.join(repoRoot, 'src');
const tauriConfPath = path.join(repoRoot, 'src-tauri/tauri.conf.json');

function collectNonTestSourceFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...collectNonTestSourceFiles(full));
      continue;
    }
    if (!/\.(ts|tsx)$/.test(entry.name)) continue;
    if (/\.test\.(ts|tsx)$/.test(entry.name)) continue;
    out.push(full);
  }
  return out;
}

const FORBIDDEN_PATTERNS: ReadonlyArray<{ label: string; pattern: RegExp }> = [
  { label: 'fetch(', pattern: /\bfetch\s*\(/ },
  { label: 'globalThis.fetch', pattern: /\bglobalThis\.fetch\b/ },
  { label: 'window.fetch', pattern: /\bwindow\.fetch\b/ },
  { label: 'XMLHttpRequest', pattern: /\bXMLHttpRequest\b/ },
  { label: 'new WebSocket', pattern: /\bnew\s+WebSocket\b/ },
  { label: 'new EventSource', pattern: /\bnew\s+EventSource\b/ },
  { label: 'navigator.sendBeacon', pattern: /\bnavigator\.sendBeacon\b/ },
];

// Exact tokens by directive: the Windows image origin belongs only to img-src.
// Do not grant localhost generally or trust a token just because it lacks an HTTP prefix.
const CSP_SOURCES: ReadonlyMap<string, readonly string[]> = new Map([
  ['default-src', ["'self'", 'ipc:', 'http://ipc.localhost']],
  ['img-src', ["'self'", 'asset:', 'data:', 'blob:', 'yezi-asset:', 'http://yezi-asset.localhost']],
  ['script-src', ["'self'"]],
  ['style-src', ["'self'", "'unsafe-inline'"]],
  ['font-src', ["'self'", 'data:']],
  ['connect-src', ["'self'", 'ipc:', 'http://ipc.localhost']],
]);

function cspViolations(csp: unknown): string[] {
  if (typeof csp !== 'string') return ['missing CSP string'];
  const violations: string[] = [];
  const seen = new Set<string>();
  for (const field of csp.split(';')) {
    if (field.trim() === '') continue;
    const [name, ...tokens] = field.trim().split(/\s+/);
    const approved = CSP_SOURCES.get(name);
    if (!approved) {
      violations.push(`unexpected directive: ${name}`);
      continue;
    }
    if (seen.has(name)) violations.push(`duplicate directive: ${name}`);
    seen.add(name);
    const sources = new Set<string>();
    for (const token of tokens) {
      if (!approved.includes(token)) violations.push(`${name}: unapproved source ${token}`);
      if (sources.has(token)) violations.push(`${name}: duplicate source ${token}`);
      sources.add(token);
    }
    for (const token of approved) {
      if (!sources.has(token)) violations.push(`${name}: missing source ${token}`);
    }
  }
  for (const name of CSP_SOURCES.keys()) {
    if (!seen.has(name)) violations.push(`missing directive: ${name}`);
  }
  return violations;
}

const APPROVED_CSP = `
  connect-src http://ipc.localhost ipc: 'self';
  img-src http://yezi-asset.localhost yezi-asset: blob: data: asset: 'self';
  font-src data: 'self'; style-src 'unsafe-inline' 'self';
  script-src 'self'; default-src ipc: 'self' http://ipc.localhost;
`;

describe('frontend network lockdown and CSP connect-src', () => {
  it('src/ 下非测试源码不包含任何直接网络请求 API', () => {
    const files = collectNonTestSourceFiles(srcDir);
    expect(files.length).toBeGreaterThan(20);
    const violations: string[] = [];
    for (const file of files) {
      const content = fs.readFileSync(file, 'utf8');
      for (const { label, pattern } of FORBIDDEN_PATTERNS) {
        if (pattern.test(content)) {
          violations.push(`${path.relative(repoRoot, file)}: ${label}`);
        }
      }
    }
    expect(violations).toEqual([]);
  });

  it('tauri.conf.json 的 CSP 仅允许各指令批准的来源', () => {
    const conf = JSON.parse(fs.readFileSync(tauriConfPath, 'utf8')) as {
      app?: { security?: { csp?: unknown } };
    };
    expect(cspViolations(conf.app?.security?.csp)).toEqual([]);
  });

  it('两种本地图标协议拼写仅在 img-src 合法（来源和指令顺序可变）', () => {
    expect(cspViolations(APPROVED_CSP)).toEqual([]);
  });

  it.each([
    ['img-src', 'http://yezi-asset.localhost.example.invalid'],
    ['img-src', 'http://yezi-asset.localhost:8080'],
    ['img-src', 'https://yezi-asset.localhost'],
    ['img-src', 'http://ipc.localhost'],
    ['img-src', 'https:'],
    ['img-src', 'http:'],
    ['img-src', '*'],
    ['img-src', '*.localhost'],
    ['img-src', 'example.invalid'],
    ['connect-src', 'http://yezi-asset.localhost'],
    ['connect-src', 'yezi-asset:'],
    ['connect-src', 'http://ipc.localhost.example.invalid'],
    ['default-src', 'yezi-asset:'],
    ['script-src', 'http://yezi-asset.localhost'],
    ['script-src', "'unsafe-inline'"],
    ['font-src', 'http://ipc.localhost'],
  ])('拒绝 %s 放行 %s', (directive, source) => {
    const widened = APPROVED_CSP.replace(`${directive} `, `${directive} ${source} `);
    expect(cspViolations(widened)).toEqual([`${directive}: unapproved source ${source}`]);
  });

  it('拒绝能覆盖脚本策略的新指令或重复指令', () => {
    expect(cspViolations(APPROVED_CSP + "script-src-elem https:;")).toEqual([
      'unexpected directive: script-src-elem',
    ]);
    expect(cspViolations(APPROVED_CSP + 'connect-src *;')).toContain('duplicate directive: connect-src');
  });

  it('不允许移除 Windows 图标来源或省略完整的连接策略', () => {
    expect(cspViolations(APPROVED_CSP.replace('http://yezi-asset.localhost ', ''))).toEqual([
      'img-src: missing source http://yezi-asset.localhost',
    ]);
    expect(cspViolations(APPROVED_CSP.replace(/connect-src [^;]*;/, ''))).toEqual([
      'missing directive: connect-src',
    ]);
  });
});

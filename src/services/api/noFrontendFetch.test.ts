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

  it('tauri.conf.json 的 CSP connect-src/img-src/font-src 不放行外网', () => {
    const conf = JSON.parse(fs.readFileSync(tauriConfPath, 'utf8')) as {
      app?: { security?: { csp?: string } };
    };
    const csp = conf.app?.security?.csp ?? '';
    const directives = csp.split(';').map((s) => s.trim());

    for (const name of ['connect-src', 'img-src', 'font-src']) {
      const directive = directives.find((s) => s.startsWith(name));
      expect(directive, `missing ${name}`).toBeDefined();
      const tokens = (directive ?? '').split(/\s+/).slice(1);
      expect(tokens.length).toBeGreaterThan(0);
      expect(tokens).not.toContain('https:');
      expect(tokens).not.toContain('http:');
      for (const tok of tokens) {
        if (tok.startsWith('http://') || tok.startsWith('https://')) {
          expect(tok).toBe('http://ipc.localhost');
        }
      }
    }
  });
});

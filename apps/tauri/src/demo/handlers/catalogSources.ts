import { PROJECT_CONFIG } from '../../config/projectConfig';

const bytes = (value: string) => new TextEncoder().encode(value).length;
const drive = /^[a-z]:[/\\]/i;
const network = /^[/\\]{2}/;

function sourceKey(address: string): string {
  if (/^https?:\/\//i.test(address)) {
    if (!/^https?:\/\/[^/?#]+/i.test(address) || /[\\\s]/.test(address)) throw new Error('Invalid URL');
    const url = new URL(address);
    if (url.username || url.password || address.split('/')[2].split(/[?#]/)[0].includes('@')) {
      throw new Error('Credentials not allowed');
    }
    url.hash = '';
    return url.href;
  }
  const path = address.replace(/^file:\/\//i, '');
  if (path !== address && !path.startsWith('/') && !drive.test(path)) throw new Error('Not a local file');
  if (path.includes(':') && !drive.test(path) && !/^\/[a-z]:[/\\]/i.test(path)) throw new Error('Invalid protocol');
  if (network.test(path) || network.test(decodeURIComponent(path))) throw new Error('Not a local file');
  const local = path.replace(/^\/(?=[a-z]:[/\\])/i, '');
  return drive.test(local) ? local.toLowerCase().replace(/\\/g, '/') : local;
}

// Demo 仅模拟设置契约，不加载用户输入的远程地址或本地文件。
export function demoSources(raw: string, stored = false): string {
  if (bytes(raw) > 65536) throw new Error('Source list too large');
  const sources: unknown = JSON.parse(raw);
  if (!Array.isArray(sources) || sources.length > 32) throw new Error('Invalid source list');
  const official = PROJECT_CONFIG.catalog.defaultSourceUrl;
  const reserved = official && sourceKey(official);
  const seen = new Set<string>();
  const rows: string[] = [];
  for (const item of sources) {
    if (typeof item !== 'string') throw new Error('Invalid address');
    const address = item.trim().replace(/^(https?|file):\/\//i, (scheme) => scheme.toLowerCase());
    if (!address || bytes(address) > 4096 || /[\u0000-\u001f\u007f-\u009f]/.test(address)) {
      throw new Error('Invalid address');
    }
    const key = sourceKey(address);
    if (stored && reserved === key) continue;
    if (reserved === key || seen.has(key)) throw new Error('Duplicate source');
    seen.add(key);
    rows.push(address);
  }
  return JSON.stringify(rows);
}

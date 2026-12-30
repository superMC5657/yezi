import { fieldKey } from '../../lib/pluginFields';
import type { Action, CatalogDetail, CatalogOutput, CatalogPage, Delivery, Installed, Named, Offer, Package, Prompt, SelectionRow } from '../../services/api/plugins';
import { PROJECT_CONFIG } from '../../config/projectConfig';
import { formatPlatformLabels } from '../../lib/platformFilter';
import { summaries } from '../fixtures';

export const sampleFiles: Named[] = [
  { id: 'sample', title: '正文示例', title_en: 'Content example' },
  { id: 'compare', title: '对比应用', title_en: 'Compare apps' },
  { id: 'licenses', title: '按许可证分组', title_en: 'Group by license' },
];

export function catalogSample(key: string): Package {
  const item = sampleFiles.find(s => s.id === key);
  if (!item) throw 'invalid_package';
  const table = key === 'compare';
  const result = table ? 'table' : 'text';
  return {
    digest: 'demo', source: 'local',
    manifest: {
      id: 'example.' + key, name: item.title, name_en: item.title_en, version: '1.0.0',
      publisher: 'Demo', purpose: '仅演示本地公开资料的选择和授权。', purpose_en: 'Simulate sharing selected public catalog fields.',
      api: 2, forwarding: false, paid: false, settings: [], permissions: { content: [], network: [] },
      requires: ['catalog.selection', 'result.' + result],
      commands: [{ ...item, result, location: 'app.detail.actions',
        input: { kind: 'catalog.selection', min: 2, max: 4, fields: table ? ['license', 'latestVersion', 'platforms'] : ['license'] } }],
    },
  };
}

/** Third-party entries for the Demo market. They reuse the local samples and are never published. */
export const marketSamples: Offer[] = sampleFiles.slice(1).map((item, index) => {
  const pkg = catalogSample(item.id);
  return { action: 'install', icon: 'package', tone: 5 + index, summary: pkg.manifest.purpose, summary_en: pkg.manifest.purpose_en,
    package: { ...pkg, source: 'market', digest: String(index + 1).repeat(64) } };
});

function detail(id: string): CatalogDetail {
  const row = summaries.find(item => item.id === id);
  if (!row) throw 'missing_evidence';
  const platforms = row.platforms?.filter(p => p && p !== 'other').map(p => formatPlatformLabels([p]));
  const license = row.license?.trim();
  return { id, name: row.name, description: row.description, description_en: row.description_en, release_repo: id,
    latest_version: row.latest_version || null,
    license: !license || /^(noassertion|unknown|other|opensource|\.\.\.)$/i.test(license) ? null : license,
    platforms: platforms?.length ? platforms : null };
}

function host(address: string) {
  try { return new URL(address).host || address; } catch { return address; }
}
export function deliveryOf(plugin: Installed, provider?: Installed): Delivery {
  const items = [plugin, ...(provider ? [provider] : [])];
  return {
    hosts: [...new Set(items.flatMap(({ package: { manifest: { permissions: p } }, settings }) => [
      ...p.network.map(host), ...(p.services ?? []).map(s => s.host), ...(p.endpoint && settings.endpoint ? [host(settings.endpoint)] : []),
    ]))],
    model: provider?.settings.model || null,
    forwarding: items.some(item => item.package.manifest.forwarding),
    paid: items.some(item => item.package.manifest.paid),
  };
}

type Selection = Extract<Action, { action: 'select' }>;
type Recordset = { action: Selection; selection: SelectionRow[]; expires: number; table: boolean };

// Isolated browser state. No filesystem, plugin code, network or host process.
export function createCatalogDemo(next: () => string) {
  const { catalog_page_size: size, permit_seconds: ttl } = PROJECT_CONFIG.plugins.limits;
  const grants = new Map<string, Recordset>();
  const results = new Map<string, Recordset>();

  function cancel(id?: string, request?: string) {
    for (const list of [grants, results]) {
      for (const [key, { action, expires }] of list) {
        if (expires <= Date.now() || ((!id || action.id === id) && (!request || action.request === request))) list.delete(key);
      }
    }
  }

  function search({ current, query, page }: Extract<Action, { action: 'catalog' }>): CatalogPage {
    const { id, name } = detail(current);
    const match = query.trim().toLowerCase();
    const rows = summaries.filter(s => s.id !== current && [s.id, s.name, s.description, s.description_en]
      .some(field => field?.toLowerCase().includes(match)));
    return { current: { id, name }, has_more: rows.length > (page + 1) * size,
      items: rows.slice(page * size, (page + 1) * size).map(row => ({ id: row.id, name: row.name })) };
  }

  function prepare(action: Selection, plugin: Installed): Prompt {
    const { items, current, command } = action;
    const cmd = plugin.package.manifest.commands.find(c => c.id === command);
    const scope = cmd?.input;
    if (!plugin.enabled || !cmd || scope?.kind !== 'catalog.selection' || items[0] !== current ||
      new Set(items).size !== items.length || items.length < scope.min || items.length > scope.max) throw 'denied';
    const selection = items.map(item => {
      const row = detail(item);
      return { name: row.name, reference: next(), values: Object.fromEntries(scope.fields.map(field => {
        const k = fieldKey(field);
        return [k, row[k]];
      })) };
    });
    const permit = next();
    grants.set(permit, { selection, action: structuredClone(action), expires: Date.now() + ttl * 1000, table: cmd.result === 'table' });
    return structuredClone({ delivery: deliveryOf(plugin), selection, plugin, repo: '', command, account: 'Demo', permit, granted: false });
  }

  function run({ permit, access }: Extract<Action, { action: 'run' }>): CatalogOutput {
    const row = grants.get(permit);
    grants.delete(permit);
    if (!row || row.expires <= Date.now()) throw 'expired';
    if (access !== 'once') throw 'denied';
    const receipt = next();
    const valid_ms = ttl * 1000;
    results.set(receipt, { ...row, expires: Date.now() + valid_ms });
    const en = row.action.locale.startsWith('en');
    if (!row.table) {
      const groups = new Map<string, string[]>();
      for (const { name, values } of row.selection) {
        const license = String(values.license ?? (en ? 'Unknown' : '未知'));
        groups.set(license, [...groups.get(license) ?? [], name]);
      }
      return { type: 'text', receipt, valid_ms,
        content: [...groups].map(([key, apps]) => key + ' · ' + apps.length + '\n' + apps.join(', ')).join('\n\n') };
    }
    return { type: 'table', receipt, valid_ms, columns: [
      { key: 'license', title: en ? 'License' : '许可证' }, { key: 'release', title: en ? 'Latest version' : '最新版本' },
      { key: 'platforms', title: en ? 'Known platforms' : '已知支持平台' },
    ], rows: row.selection.map(({ reference, name, values }) => ({
      ref: reference, name, cells: { license: values.license as string | null, release: values.latest_version as string | null,
        platforms: Array.isArray(values.platforms) ? values.platforms.join(', ') : null },
    })) };
  }

  function inspect({ request, receipt, reference }: Extract<Action, { action: 'inspect' }>) {
    const set = results.get(receipt);
    if (!set || set.action.request !== request || set.expires <= Date.now()) throw 'expired';
    if (reference === undefined) return null;
    const index = set.selection.findIndex(row => row.reference === reference);
    if (index < 0) throw 'denied';
    return detail(set.action.items[index]);
  }
  return { verify: (current: string) => { detail(current); }, search, prepare, run, inspect, cancel };
}

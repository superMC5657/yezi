import { PROJECT_CONFIG } from '../../config/projectConfig';
import type { Action, Offer, Package, Preview, Prompt, Snapshot } from '../../services/api/plugins';
import bundled from '../../../../../assets/plugins/index.json';
import { catalogSample, createCatalogDemo, deliveryOf, marketSamples, sampleFiles } from './pluginCatalog';
import { emitDemoEvent } from '../demoState';

export function checkDemoReference(ref: Record<string, unknown>) {
  if (typeof ref.appId !== 'string' || !ref.appId || typeof ref.digest !== 'string' ||
    !/^[0-9a-f]{64}$/.test(ref.digest) || typeof ref.language !== 'string' ||
    Object.keys(ref).some(key => !['appId', 'kind', 'language', 'digest', 'releaseId', 'tag'].includes(key)) ||
    (ref.kind !== 'readme' && ref.kind !== 'changelog') ||
    (ref.kind === 'changelog' && (!ref.releaseId || !ref.tag || ref.language)) ||
    (ref.kind === 'readme' && (ref.releaseId || ref.tag))) throw 'missing_evidence';
}

const demoTones = { languages: 0, list: 1, plug: 2, bird: 3, package: 4 };

// Static descriptions only. The Demo never loads the ZIPs or resolves the named services.
export const demoOffers: Offer[] = bundled.packages.map(item => {
  const m = item.manifest;
  const network = m.permissions.network[0];
  const manifest: Package['manifest'] = {
    ...m, api: 2,
    commands: m.commands as Package['manifest']['commands'],
    permissions: { content: m.commands.length ? ['readme', 'changelog'] : [], network: [],
      endpoint: network && 'path' in network ? network.path : undefined,
      models_path: network && 'models_path' in network ? network.models_path : undefined,
      services: network && 'service' in network ? [network] : [] },
    settings: m.settings.map(s => ({ ...s, default: 'default' in s ? s.default : '', options: 'options' in s ? s.options : [] })) as Package['manifest']['settings'],
  };
  const icon = item.icon as Offer['icon'];
  return {
    action: 'install', icon, tone: demoTones[icon], summary: item.summary, summary_en: item.summary_en,
    package: { source: 'bundled', digest: item.sha256, manifest, capabilities: m.requires },
  };
});

// In-memory fixtures only. No access to local packages, Bun or application text.
export function createPluginDemo(fixture?: Package, discovery: Offer[] = []) {
  const id = fixture?.manifest.id ?? 'example.preview';
  const sample: Package = fixture ?? {
    source: 'local', digest: 'demo',
    manifest: {
      id, api: 1, requires: [], name: '示例插件', name_en: 'Sample plugin', version: '1.0.0',
      publisher: 'Demo', purpose: 'Demo', forwarding: false, paid: false,
      permissions: { content: ['readme', 'changelog'], network: [] },
      commands: [
        { id: 'view', location: 'app.readme.actions', title: '示例', title_en: 'Preview' },
        { id: 'notes', location: 'app.changelog.actions', title: '示例', title_en: 'Preview' },
      ],
      settings: [{ id: 'format', title: '格式', title_en: 'Format', kind: 'dynamic', default: 'Text', options: [] }],
    },
  };
  let serial = 0;
  const next = () => String(++serial);
  const catalog = createCatalogDemo(next);
  const runtimeBuild = PROJECT_CONFIG.plugins.targets['windows-x86_64'];
  const state: Snapshot = {
    shelves: { builtin: [], discover: [], installed: [] }, updates: [], official: [],
    market: { state: 'unconfigured', refreshing: false, reviews: [], downloads: {}, installed: {}, rollback: {}, notices: {}, publications: {} },
    sample_files: import.meta.env.VITE_DEMO ? sampleFiles : undefined,
    storage_error: false, revision: 0, plugins: {}, bundle_error: false, discovery: structuredClone(discovery), diagnostics: [], development: false,
    runtime: { state: 'missing', version: runtimeBuild.version, target: 'Demo', bytes: runtimeBuild.bytes, downloaded: 0, disk: 0 },
  };
  const permits = new Map<string, Extract<Action, { action: 'authorize' }>>();
  let preview: Preview | null = null;
  const defaults = (pkg: Package) => Object.fromEntries(pkg.manifest.settings.filter(s =>
    s.kind !== 'dynamic' || s.default).map(s => [s.id, s.default]));
  const retained = new Map<string, Record<string, string>>();
  const missing = (pkg: Package, settings: Record<string, string>) =>
    pkg.manifest.settings.filter(s => s.required && !settings[s.id]?.trim()).map(s => s.id);
  function ready() {
    state.runtime.state = 'ready';
    state.runtime.disk = runtimeBuild.size;
    return changed();
  }
  const providers = () => Object.values(state.plugins).filter(item =>
    item.enabled && item.package.manifest.provides?.includes('ai.chat'));
  function providerFor(item: Snapshot['plugins'][string]) {
    const selected = item.settings['ai.provider'] || Object.values(state.plugins)
      .find(i => i.settings['ai.default'] === 'true')?.package.manifest.id;
    const candidates = providers().filter(i => !selected || i.package.manifest.id === selected);
    return candidates.length === 1 && !candidates[0].needs_configuration?.length ? candidates[0] : undefined;
  }
  const official = new Set(discovery.filter(o => o.package.source === 'bundled').map(o => o.package.manifest.id));
  function shelve() {
    const offered = state.discovery.map(o => o.package.manifest.id);
    state.shelves = {
      builtin: [...official],
      discover: [...offered, ...Object.keys(state.market.notices).filter(id => !offered.includes(id))].filter(id => !official.has(id)),
      installed: Object.keys(state.plugins).filter(id => !official.has(id)),
    };
    state.updates = state.discovery.filter(o => o.action === 'update').map(o => o.package.manifest.id);
    state.official = [...official];
    const providers = [...state.shelves.builtin, ...state.shelves.installed].flatMap(id => {
      const pkg = state.plugins[id]?.package ?? state.discovery.find(o => o.package.manifest.id === id)?.package;
      return pkg?.manifest.provides?.includes('ai.chat') ? [pkg.manifest] : [];
    });
    state.connect = (providers.find(m => state.plugins[m.id]?.enabled) ?? providers.find(m => m.permissions.endpoint) ?? providers[0])?.id;
  }
  shelve();
  function changed() {
    for (const item of Object.values(state.plugins)) {
      if (item.package.manifest.provides?.includes('ai.chat')) {
        item.provider_choice = { id: 'ai.default', title: '设为默认 AI 对话提供方', title_en: 'Use as default AI chat provider',
          kind: 'boolean', options: [], default: 'false' };
      }
      if (!item.package.manifest.requires.includes('ai.chat')) continue;
      item.provider_missing = !providerFor(item);
      item.provider_choice = {
        id: 'ai.provider', title: 'AI 对话提供方', title_en: 'AI chat provider', kind: 'enum', default: '',
        options: ['', ...providers().map(i => i.package.manifest.id)],
        option_labels: { '': { title: '跟随默认提供方', title_en: 'Use default provider' },
          ...Object.fromEntries(providers().map(i => [i.package.manifest.id, { title: i.package.manifest.name }])) },
      };
    }
    for (const offer of state.discovery) {
      const item = state.plugins[offer.package.manifest.id];
      offer.action = item ? 'installed' : 'install';
    }
    shelve();
    emitDemoEvent('yezi://plugins-changed', ++state.revision);
    return null;
  }
  function previewPackage(pkg: Package) {
    const key = pkg.manifest.id;
    const current = state.plugins[key];
    if (current && pkg.source === 'local') pkg.manifest.version = '1.0.' + next();
    preview = { token: next(), id: key, package: pkg, current,
      settings: { ...(current?.settings ?? retained.get(key) ?? defaults(pkg)) } };
    if (!current) delete preview.settings['ai.default'];
    return structuredClone(preview);
  }
  const choose = (file?: string) => previewPackage(file && file !== 'sample' ? catalogSample(file) : structuredClone(sample));
  function dispatch(a: Action) {
    const id = 'id' in a ? a.id : a.action === 'install' ? preview?.id ?? ''
      : a.action === 'run' ? permits.get(a.permit)?.id ?? '' : '';
    if (a.action === 'refresh_market') {
      if (state.market.state === 'unconfigured') throw 'denied';
      return changed();
    }
    if (a.action === 'download') {
      const offer = state.discovery.find(o => o.package.manifest.id === a.id && o.package.source === 'market');
      if (!offer || offer.package.digest !== a.digest) throw 'denied';
      const review = previewPackage(structuredClone(offer.package));
      state.market.reviews = [a.request];
      changed();
      return review;
    }
    if (a.action === 'enable' && a.enabled && !state.plugins[id] && official.has(id)) {
      const pkg = structuredClone(discovery.find(o => o.package.manifest.id === id)!.package);
      const settings = { ...(retained.get(id) ?? defaults(pkg)) };
      delete settings['ai.default'];
      state.plugins[id] = { generation: '', grants: [], enabled: false, settings,
        needs_configuration: missing(pkg, settings), package: pkg };
    }
    const p = state.plugins[id];
    const providerChange = (a.action === 'install' ? preview?.package : p?.package)?.manifest.provides?.includes('ai.chat');
    const routes = new Map(providerChange ? Object.entries(state.plugins)
      .filter(([, item]) => item.package.manifest.requires.includes('ai.chat'))
      .map(([key, item]) => [key, providerFor(item)?.generation] as const) : []);
    if ('id' in a && !p) throw 'disabled';
    switch (a.action) {
      case 'bundled': {
        const offer = state.discovery.find(o => o.package.manifest.id === a.name);
        if (!offer || offer.action !== 'install') throw 'identity';
        return previewPackage(structuredClone(offer.package));
      }
      case 'snapshot': return structuredClone(state);
      case 'discover': {
        const result = structuredClone(state);
        const words = a.query.trim().toLowerCase().split(/\s+/);
        const match = (pkg: Package, ...extra: (string | undefined | null)[]) => {
          const m = pkg.manifest;
          const text = [m.id, m.publisher, m.name, m.name_en, m.purpose, m.purpose_en, ...(pkg.capabilities ?? m.requires), ...(m.provides ?? []), ...extra].join(' ').toLowerCase();
          return words.every(word => text.includes(word));
        };
        result.discovery = result.discovery.filter(o => match(o.package, o.summary, o.summary_en));
        const ids = new Set(result.discovery.map(o => o.package.manifest.id));
        result.shelves.discover = result.shelves.discover.filter(id => ids.has(id));
        result.plugins = Object.fromEntries(Object.entries(result.plugins).filter(([key, item]) => ids.has(key) || match(item.package)));
        result.shelves.installed = result.shelves.installed.filter(id => id in result.plugins);
        return result;
      }
      case 'install':
        if (!preview || preview.token !== a.token) throw 'expired';
        state.plugins[id] = { generation: next(), grants: [], enabled: p?.enabled ?? a.enable,
          previous: p?.package, settings: preview.settings, needs_configuration: missing(preview.package, preview.settings), package: preview.package };
        preview = null;
        break;
      case 'enable': p.enabled = a.enabled; break;
      case 'remove':
        if (a.purge) retained.delete(id); else retained.set(id, p.settings);
        delete state.plugins[id];
        preview = null;
        break;
      case 'rollback':
        if (!p.previous) throw 'expired';
        p.package = p.previous;
        p.previous = null;
        break;
      case 'revoke': break;
      case 'probe_models':
        if (!p.enabled || !p.package.manifest.permissions.models_path) throw 'disabled';
        if (a.generation !== p.generation) throw 'stale';
        if (p.has_api_key && a.apiKey === undefined && p.settings.endpoint !== a.endpoint) throw 'replace_key';
        return ['demo/chat', 'demo/fast'].map(value => ({ value, label: value }));
      case 'configure_endpoint':
      case 'configure':
        if (a.action === 'configure' && p.package.manifest.permissions.endpoint && 'endpoint' in a.settings) throw 'invalid_setting';
        if (a.action === 'configure_endpoint') {
          if (p.generation !== a.generation) throw 'stale';
          if (p.has_api_key && a.apiKey === undefined && a.settings.endpoint !== p.settings.endpoint) throw 'replace_key';
          if (a.apiKey !== undefined) p.has_api_key = !!a.apiKey;
        }
        if (p.package.manifest.api === 1 && a.settings.format !== undefined && !['Text', 'Markdown'].includes(a.settings.format)) throw 'invalid_setting';
        if (p.package.manifest.provides?.includes('ai.chat') && a.settings['ai.default'] === 'true') {
          for (const item of Object.values(state.plugins)) delete item.settings['ai.default'];
        }
        p.settings = { ...p.settings, ...a.settings };
        for (const field of p.package.manifest.settings) {
          if (p.package.manifest.api === 2 && field.kind === 'dynamic' && !p.settings[field.id]) delete p.settings[field.id];
        }
        p.needs_configuration = missing(p.package, p.settings);
        break;
      case 'clean': state.runtime.state = 'missing'; state.runtime.disk = 0; return changed();
      case 'repair': return ready();
      case 'options':
        if (!p.enabled || !p.package.manifest.settings.some(s => s.id === a.key && s.kind === 'dynamic')) throw 'disabled';
        ready();
        return p.package.manifest.api === 2 ? [{ value: 'demo/A', label: 'Demo' }, { value: 'demo/B', label: 'Demo' }]
          : ['Text', 'Markdown'];
      case 'catalog_context': return catalog.verify(a.current);
      case 'catalog': return catalog.search(a);
      case 'select': return catalog.prepare(a, p);
      case 'inspect': return catalog.inspect(a);
      case 'authorize': {
        checkDemoReference({ ...a.reference });
        if (!p.enabled) throw 'disabled';
        if (p.needs_configuration?.length) throw 'configuration_required';
        if (!p.package.manifest.commands.some(c =>
          c.id === a.command && c.location === 'app.' + a.reference.kind + '.actions')) throw 'denied';
        const chat = p.package.manifest.requires.includes('ai.chat');
        const provider = chat ? providerFor(p) : undefined;
        if (chat && !provider) throw 'provider_required';
        const permit = next();
        permits.set(permit, structuredClone(a));
        return { permit, delivery: deliveryOf(p, provider), chat_provider: structuredClone(provider), granted: p.grants.some(g => g.command === a.command), account: 'Demo',
          plugin: structuredClone(p), command: a.command, repo: a.reference.appId } satisfies Prompt;
      }
      case 'run': {
        const req = permits.get(a.permit);
        if (!req) {
          const result = catalog.run(a);
          ready();
          return result;
        }
        permits.delete(a.permit);
        if (a.access !== 'once') p.grants.push({ command: req.command, kind: req.reference.kind, account: 'Demo', duration: a.access });
        ready();
        const type = p.package.manifest.commands.find(c => c.id === req.command)?.result ?? 'text';
        const heading = 'Demo · ' + req.reference.appId;
        return { type, content: type === 'markdown' ? `## ${heading}\n\n- **Demo**\n- \`${req.command}\`\n` : heading };
      }
      case 'cancel':
        catalog.cancel(undefined, a.request);
        for (const [token, req] of permits) if (req.request === a.request) permits.delete(token);
        return null;
      default: throw 'unsupported';
    }
    catalog.cancel(id);
    for (const [token, req] of permits) if (req.id === id) permits.delete(token);
    if (p && state.plugins[id] === p) { p.grants = []; p.generation = next(); }
    for (const [key, previous] of routes) {
      const consumer = state.plugins[key];
      if (!consumer || providerFor(consumer)?.generation === previous) continue;
      consumer.grants = [];
      for (const [token, req] of permits) if (req.id === key) permits.delete(token);
    }
    changed();
    const installed = state.plugins[id];
    if ((a.action === 'install' || a.action === 'enable') && installed?.enabled && installed.needs_configuration?.length) {
      return { id, generation: installed.generation, revision: state.revision };
    }
    return null;
  }
  function logout() {
    permits.clear();
    catalog.cancel();
    for (const id of Object.keys(state.plugins)) dispatch({ action: 'revoke', id });
  }
  function openMarket(publications: Snapshot['market']['publications']) {
    Object.assign(state.market, { state: 'verified', sequence: 1, verified_at: 1767225600, publications });
    changed();
  }
  const confirm = () => preview && dispatch({ action: 'install', token: preview.token, enable: true });
  return { choose, dispatch, logout, openMarket, confirm };
}

/** `?plugins=` picks the state the static Demo opens with. */
export type DemoState = 'first' | 'enabled' | 'market';

export function createDemoState(state: DemoState) {
  const samples = state === 'market' ? marketSamples : [];
  const demo = createPluginDemo(undefined, [...demoOffers, ...samples]);
  if (state === 'first') return demo;
  if (samples.length) demo.openMarket(Object.fromEntries(samples.map(({ package: { manifest: m } }) =>
    [m.id, { official: false, notes: m.purpose, app: '>=0.4.2', target: 'windows-x86_64', bytes: 4096 }])));
  const settings = { endpoint: 'https://api.example.com/v1', model: 'demo/chat' };
  for (const id of ['dev.yezi.translate', 'dev.yezi.digest', 'dev.yezi.openai']) demo.dispatch({ action: 'enable', id, enabled: true });
  const { generation } = (demo.dispatch({ action: 'snapshot' }) as Snapshot).plugins['dev.yezi.openai'];
  demo.dispatch({ action: 'configure_endpoint', id: 'dev.yezi.openai', generation, settings });
  if (samples.length) {
    const { id } = samples[0].package.manifest;
    demo.dispatch({ action: 'download', id, digest: samples[0].package.digest, request: 'demo-seed' });
    demo.confirm();
  }
  return demo;
}

const requested = typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('plugins');
export const demoPlugins = createDemoState(requested === 'enabled' || requested === 'market' ? requested : 'first');

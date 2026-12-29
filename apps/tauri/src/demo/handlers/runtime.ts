import { PROJECT_CONFIG } from '../../config/projectConfig';
import type { Action, Package, Preview, Prompt, Snapshot } from '../../services/api/plugins';
import { emitDemoEvent } from '../demoState';

export function checkDemoReference(ref: Record<string, unknown>) {
  if (typeof ref.appId !== 'string' || !ref.appId || typeof ref.digest !== 'string' ||
    !/^[0-9a-f]{64}$/.test(ref.digest) || typeof ref.language !== 'string' ||
    Object.keys(ref).some(key => !['appId', 'kind', 'language', 'digest', 'releaseId', 'tag'].includes(key)) ||
    (ref.kind !== 'readme' && ref.kind !== 'changelog') ||
    (ref.kind === 'changelog' && (!ref.releaseId || !ref.tag || ref.language)) ||
    (ref.kind === 'readme' && (ref.releaseId || ref.tag))) throw 'missing_evidence';
}

// In-memory fixtures only. No access to local packages, Bun or application text.
export function createPluginDemo(fixture?: Package) {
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
  const runtimeBuild = PROJECT_CONFIG.plugins.targets['windows-x86_64'];
  const state: Snapshot = {
    storage_error: false, revision: 0, plugins: {}, bundled: [], diagnostics: [], development: false,
    runtime: { state: 'missing', version: runtimeBuild.version, target: 'Demo', bytes: runtimeBuild.bytes, downloaded: 0, disk: 0 },
  };
  const permits = new Map<string, Extract<Action, { action: 'authorize' }>>();
  let preview: Preview | null = null;
  const defaults = () => Object.fromEntries(sample.manifest.settings.filter(s =>
    s.kind !== 'dynamic' || s.default).map(s => [s.id, s.default]));
  let retained = defaults();
  const missing = (settings: Record<string, string>) =>
    sample.manifest.settings.filter(s => s.required && !settings[s.id]?.trim()).map(s => s.id);
  function ready() {
    state.runtime.state = 'ready';
    state.runtime.disk = runtimeBuild.size;
    return changed();
  }
  function changed() {
    emitDemoEvent('yezi://plugins-changed', ++state.revision);
    return null;
  }
  function choose() {
    const current = state.plugins[id];
    const pkg = structuredClone(sample);
    if (current) pkg.manifest.version = '1.0.' + next();
    preview = { token: next(), id, package: pkg, current, settings: { ...(current?.settings ?? retained) } };
    return structuredClone(preview);
  }
  function dispatch(a: Action) {
    const p = state.plugins[id];
    if ('id' in a && (a.id !== id || !p)) throw 'identity';
    switch (a.action) {
      case 'snapshot': return structuredClone(state);
      case 'install':
        if (!preview || preview.token !== a.token) throw 'expired';
        state.plugins[id] = { generation: next(), grants: [], enabled: p?.enabled ?? a.enable,
          previous: p?.package, settings: preview.settings, needs_configuration: missing(preview.settings), package: preview.package };
        preview = null;
        break;
      case 'enable': p.enabled = a.enabled; break;
      case 'remove':
        retained = a.purge ? defaults() : p.settings;
        delete state.plugins[id];
        preview = null;
        break;
      case 'rollback':
        if (!p.previous) throw 'expired';
        p.package = p.previous;
        p.previous = null;
        break;
      case 'revoke': break;
      case 'configure':
        if (sample.manifest.api === 1 && !['Text', 'Markdown'].includes(a.settings.format)) throw 'invalid_setting';
        p.settings = { ...a.settings };
        p.needs_configuration = missing(p.settings);
        break;
      case 'clean': state.runtime.state = 'missing'; state.runtime.disk = 0; return changed();
      case 'repair': return ready();
      case 'options':
        if (!p.enabled || !sample.manifest.settings.some(s => s.id === a.key && s.kind === 'dynamic')) throw 'disabled';
        ready();
        return sample.manifest.api === 2 ? [{ value: 'demo/A', label: 'Demo' }, { value: 'demo/B', label: 'Demo' }]
          : ['Text', 'Markdown'];
      case 'authorize': {
        checkDemoReference({ ...a.reference });
        if (!p.enabled) throw 'disabled';
        if (p.needs_configuration?.length) throw 'configuration_required';
        if (!p.package.manifest.commands.some(c =>
          c.id === a.command && c.location === 'app.' + a.reference.kind + '.actions')) throw 'denied';
        const permit = next();
        permits.set(permit, structuredClone(a));
        return { permit, granted: p.grants.some(g => g.command === a.command), account: 'Demo',
          plugin: structuredClone(p), command: a.command, repo: a.reference.appId } satisfies Prompt;
      }
      case 'run': {
        const req = permits.get(a.permit);
        if (!req) throw 'expired';
        permits.delete(a.permit);
        if (a.access !== 'once') p.grants.push({ command: req.command, kind: req.reference.kind, account: 'Demo', duration: a.access });
        ready();
        return { type: 'text', content: 'Demo · ' + req.reference.appId };
      }
      case 'cancel':
        for (const [token, req] of permits) if (req.request === a.request) permits.delete(token);
        return null;
      default: throw 'unsupported';
    }
    permits.clear();
    if (p) { p.grants = []; p.generation = next(); }
    return changed();
  }
  function logout() {
    permits.clear();
    if (state.plugins[id]) dispatch({ action: 'revoke', id });
  }
  return { choose, dispatch, logout };
}

export const demoPlugins = createPluginDemo();

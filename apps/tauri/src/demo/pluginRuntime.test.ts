import { createPluginDemo, demoOffers } from './handlers/runtime';
import { handleGetCachedUpdates } from './handlers/installer';
import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { installDemoMock } from './tauri-mock';
import type { Action, Preview, Prompt, Snapshot } from '../services/api/plugins';

it('runs the plugin demo exclusively in memory and signals only snapshot revisions', async () => {
  installDemoMock();
  const fetch = vi.fn();
  vi.stubGlobal('fetch', fetch);
  const revisions: number[] = [];
  const stop = await listen<number>('yezi://plugins-changed', ({ payload }) => { revisions.push(payload); });
  const dispatch = <T,>(payload: Action) => invoke<T>('plugin_action', { payload });
  const snapshot = () => dispatch<Snapshot>({ action: 'snapshot' });
  const choose = () => invoke<Preview>('plugin_preview', { development: false });
  try {
    const initial = await snapshot();
    expect(initial.runtime.state).toBe('missing');
    expect(initial.discovery).toHaveLength(4);
    expect(initial.discovery.every(o => o.package.manifest.api === 2 && o.action === 'install')).toBe(true);
    expect(initial.development).toBe(false);
    expect(await invoke('plugin_preview', { development: true })).toBe(null);
    const { id, token } = await choose();
    expect((await snapshot()).plugins).toEqual({});
    await dispatch({ action: 'install', token, enable: false });
    await expect(dispatch({ action: 'install', token, enable: true })).rejects.toBe('expired');
    const options = { action: 'options', id, key: 'format', request: 'o1', locale: 'en-US' } as const;
    await expect(dispatch(options)).rejects.toBe('disabled');
    await dispatch({ action: 'enable', id, enabled: true });
    expect((await snapshot()).runtime.state).toBe('missing');
    expect(await dispatch(options)).toEqual(['Text', 'Markdown']);
    const reference = { appId: 'owner/repo', kind: 'readme', language: '', digest: '0'.repeat(64) } as const;
    await expect(invoke('plugin_reference', { reference: { ...reference, app_id: 'owner/repo' } })).rejects.toBe('missing_evidence');
    await expect(invoke('plugin_reference', { reference: { ...reference, text: 'body' } })).rejects.toBe('missing_evidence');
    await invoke('plugin_reference', { reference });
    const authorize = (request: string) => dispatch<Prompt>({ action: 'authorize', request,
      reference, command: 'view', id, locale: 'zh-CN' });
    const run = (permit: string) => dispatch({ action: 'run', permit, access: 'always' });
    const p = await authorize('cancel-me');
    await dispatch({ action: 'cancel', request: 'cancel-me' });
    await expect(run(p.permit)).rejects.toBe('expired');
    const { permit } = await authorize('run-me');
    expect(await run(permit)).toEqual({ type: 'text', content: 'Demo · owner/repo' });
    await expect(run(permit)).rejects.toBe('expired');
    expect((await authorize('check-grant')).granted).toBe(true);
    await invoke('oauth_logout');
    expect((await authorize('after-logout')).granted).toBe(false);
    await dispatch({ action: 'configure', id, settings: { format: 'Markdown' } });
    const upgrade = await choose();
    await dispatch({ action: 'install', token: upgrade.token, enable: false });
    expect((await snapshot()).plugins[id].enabled).toBe(true);
    await dispatch({ action: 'rollback', id });
    expect((await snapshot()).plugins[id].package.manifest.version).toBe('1.0.0');
    await dispatch({ action: 'remove', id, purge: false });
    await dispatch({ action: 'install', token: (await choose()).token, enable: true });
    expect((await snapshot()).plugins[id].settings.format).toBe('Markdown');
    await dispatch({ action: 'clean' });
    expect((await snapshot()).runtime.state).toBe('missing');
    await dispatch({ action: 'repair', request: 'r1' });
    expect((await snapshot()).runtime.state).toBe('ready');
    await dispatch({ action: 'remove', id, purge: true });
    expect(revisions).toEqual(Array.from({ length: (await snapshot()).revision }, (_, i) => i + 1));
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    stop();
    vi.unstubAllGlobals();
  }
});

it('models required v2 options without selecting a route or sending any text', () => {
  const pkg = createPluginDemo().choose().package;
  pkg.manifest.api = 2;
  pkg.manifest.settings = [{ id: 'route', title: 'Route', required: true, kind: 'dynamic', default: '', options: [] }];
  const demo = createPluginDemo(pkg);
  const { id, token } = demo.choose();
  demo.dispatch({ action: 'install', token, enable: true });
  const source = { appId: 'org/project', digest: 'a'.repeat(64), kind: 'readme', language: '' } as const;
  const auth = () => demo.dispatch({ action: 'authorize', id, request: 'run', command: 'view', locale: 'en', reference: source });
  expect(auth).toThrow('configuration_required');
  const values = demo.dispatch({ action: 'options', id, key: 'route', request: 'o', locale: 'en' });
  expect(values).toContainEqual({ label: 'Demo', value: 'demo/A' });
  expect(auth).toThrow('configuration_required');
  demo.dispatch({ action: 'configure', id, settings: { route: 'demo/A' } });
  expect(auth()).toMatchObject({ granted: false });
});

it('keeps default-provider consent across unrelated changes and drops it on a switch', () => {
  const demo = createPluginDemo(undefined, demoOffers);
  const install = (name: string) => {
    const { token } = demo.dispatch({ action: 'bundled', name }) as Preview;
    demo.dispatch({ action: 'install', token, enable: true });
  };
  const id = 'dev.yezi.translate';
  const first = 'dev.yezi.magpie';
  const second = 'dev.yezi.openai';
  install(id);
  install(first);
  demo.dispatch({ action: 'configure', id: first, settings: { model: 'a', 'ai.default': 'true' } });
  const prepare = () => demo.dispatch({ action: 'authorize', id, request: 'req', command: 'translate-readme',
    locale: 'en', reference: { appId: 'demo/project', digest: 'a'.repeat(64), kind: 'readme', language: '' } }) as Prompt;
  const { permit } = prepare();
  install(second);
  demo.dispatch({ action: 'run', permit, access: 'always' });
  demo.dispatch({ action: 'enable', id: second, enabled: false });
  expect(prepare().granted).toBe(true);
  demo.dispatch({ action: 'enable', id: second, enabled: true });
  const generation = (demo.dispatch({ action: 'snapshot' }) as Snapshot).plugins[second].generation;
  demo.dispatch({ action: 'configure_endpoint', id: second, generation,
    settings: { endpoint: 'http://127.0.0.1/v1', model: 'b', 'ai.default': 'true' } });
  expect(prepare()).toMatchObject({ granted: false, chat_provider: { settings: { model: 'b' } } });
});

it('offers both changelog commands on a cached Demo update without weakening release checks', () => {
  const row = handleGetCachedUpdates()[0];
  expect(row.changelog).toBeTruthy();
  const reference = { appId: row.app_id, kind: 'changelog', language: '', digest: 'c'.repeat(64),
    releaseId: row.release_target?.id, tag: row.release_target?.tag } as const;
  const demo = createPluginDemo(undefined, demoOffers);
  const provider = demoOffers.find(o => o.package.manifest.provides?.includes('ai.chat'))!.package.manifest.id;
  const preview = demo.dispatch({ action: 'bundled', name: provider }) as Preview;
  demo.dispatch({ action: 'install', token: preview.token, enable: true });
  demo.dispatch({ action: 'configure', id: provider, settings: { model: 'demo/A' } });
  for (const { package: pkg } of demoOffers.filter(o => o.package.manifest.requires.includes('ai.chat'))) {
    const id = pkg.manifest.id;
    const command = pkg.manifest.commands.find(c => c.location === 'app.changelog.actions')!.id;
    const offer = demo.dispatch({ action: 'bundled', name: id }) as Preview;
    demo.dispatch({ action: 'install', token: offer.token, enable: true });
    expect(offer.settings).not.toHaveProperty('model');
    const prepare = { action: 'authorize', id, command, reference, request: id, locale: 'zh-CN' } as const;
    expect(() => demo.dispatch({ ...prepare, reference: { ...reference, releaseId: undefined } })).toThrow('missing_evidence');
    const { permit, chat_provider } = demo.dispatch(prepare) as Prompt;
    expect(chat_provider?.settings.model).toBe('demo/A');
    expect(demo.dispatch({ action: 'run', permit, access: 'once' })).toMatchObject({ content: expect.stringContaining('Demo · ' + row.app_id) });
  }
  expect(reference.tag).toBe(row.latest_version);
});

it('simulates a local comparison or license report without granting repeat access or loading a package', async () => {
  const { summaries } = await import('./fixtures');
  const demo = createPluginDemo(undefined, demoOffers);
  const lookup = () => demo.dispatch({ action: 'snapshot' }) as Snapshot;
  const current = summaries[0].id;
  const page = demo.dispatch({ action: 'catalog', current, query: '', page: 0 }) as import('../services/api/plugins').CatalogPage;
  expect(page.current.id).toBe(current);
  expect(page.has_more).toBe(true);
  expect(lookup().runtime.state).toBe('missing');
  for (const sample of ['compare', 'licenses']) {
    const p = demo.choose(sample);
    const { id, token } = p;
    const command = p.package.manifest.commands[0].id;
    demo.dispatch({ action: 'install', enable: true, token });
    const items = [current, page.items[0].id];
    const prepare = () => demo.dispatch({ action: 'select', current, items, request: sample, command, locale: 'en-US', id }) as Prompt;
    const preview = prepare();
    const placeholder = summaries.find(s => s.id !== current && s.license === 'NOASSERTION')!;
    const check = demo.dispatch({ action: 'select', current, items: [current, placeholder.id], request: 'unknown', command, locale: 'en-US', id }) as Prompt;
    expect(check.selection![1].values.license).toBeNull();
    demo.dispatch({ action: 'cancel', request: 'unknown' });
    expect(Object.keys(preview.selection![0].values).length).toBe(sample === 'compare' ? 3 : 1);
    expect(() => demo.dispatch({ action: 'run', permit: preview.permit, access: 'always' })).toThrow('denied');
    const { permit, selection, granted } = prepare();
    expect(granted).toBe(false);
    const output = demo.dispatch({ action: 'run', permit, access: 'once' }) as import('../services/api/plugins').CatalogOutput;
    expect(output.type).toBe(sample === 'compare' ? 'table' : 'text');
    const inspect = () => demo.dispatch({ action: 'inspect', receipt: output.receipt, reference: selection![1].reference, request: sample });
    expect(inspect()).toMatchObject({ id: items[1] });
    demo.dispatch({ action: 'cancel', request: sample });
    expect(inspect).toThrow('expired');
  }
  expect(lookup().discovery).toHaveLength(4);
});

import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import i18n from '../../i18n';
import type { InstalledApp, UpdateItem } from '../../types';
import { HeroBanner } from '../../views/FeaturedView/HeroBanner';
import { InstalledView } from '../../views/InstalledView';
import { makeApp } from '../../views/test-utils/filterFixture';
import { useInstallState } from './useInstallState';
import { useUpdatesState } from './useUpdatesState';
import release from '../../../../../tests/fixtures/selection_entry_release.json';

const wire = vi.hoisted(() => vi.fn());
vi.mock('../../services/api/client', async () => ({
  ...await vi.importActual<typeof import('../../services/api/client')>('../../services/api/client'),
  isTauri: true,
  tauriInvoke: wire,
}));
vi.mock('../../services/api', async () => {
  const actual = await vi.importActual<typeof import('../../services/api')>('../../services/api');
  return {...actual, tauriApi: new Proxy(actual.tauriApi, {get(target, key) {
    if (typeof key === 'string' && key.startsWith('on')) return async () => () => {};
    return Reflect.get(target, key);
  }})};
});

afterEach(cleanup);

it('emits the shared Release intent at the real Tauri command from the card, list and batch', async () => {
  await i18n.changeLanguage('zh-CN');
  const appId=release.app_id;
  const old:InstalledApp={app_id:appId,app_name:'Studio',version:'1.0',installed_at:1,
    install_method:'portable_zip',install_path:'/tmp/fixture',asset_name:'studio-1.0-linux-x64.zip',asset_sha256:'old'};
  const update:UpdateItem={app_id:appId,app_name:'Studio',current_version:old.version,latest_version:release.tag,changelog:'fixture'};
  wire.mockImplementation(async (cmd:string) => {
    if (cmd==='preview_file_consent') return null;
    if (cmd==='install_app') return {...old,version:release.tag};
    return [];
  });
  const setInstalledApps=()=>{};
  const setup={ showToast:()=>{}, t: i18n.t.bind(i18n) };
  function Page({home}:{home:boolean}) {
    const install=useInstallState({currentView:home?'home':'installed',apps:[],onAppRemoved:()=>{},...setup});
    const updates=useUpdatesState({catalogLists:{setApps:()=>{},setFullCatalogApps:()=>{}},
      currentView:'installed',searchQuery:'',setInstalledApps,
      installExecutor:{applyUpdate:install.handleUpdateApp,batchApplyUpdate:install.handleBatchUpdateApp},...setup});
    return home
      ? <HeroBanner app={makeApp({id:appId,name:'Studio',platforms:['windows','linux','macos']})}
          eyebrow="Fixture" install={{isInstalled:false,isManaged:false}}
          actions={{onOpenDetail:()=>{},onQuickInstall:install.handleQuickInstall}} />
      : <InstalledView installedApps={[old]} updates={[update]} updateRules={[]}
          onApplyUpdate={updates.handleApplyUpdate} onBatchUpdateAll={updates.handleBatchUpdateAll}
          onLaunch={()=>{}} onPreviewUninstall={()=>{}} onOpenRules={()=>{}} onScanSystemApps={()=>{}} />;
  }
  const view=render(<Page home />);
  async function assertIntent(entry:keyof typeof release.intents,label:RegExp) {
    wire.mockClear();
    await act(async ()=>fireEvent.click(screen.getByRole('button',{name:label})));
    const intent=release.intents[entry];
    await waitFor(()=>expect(wire.mock.calls.filter(([cmd])=>cmd==='install_app'),entry).toEqual([
      ['install_app',expect.objectContaining({appId,assetName:intent.asset,mode:intent.mode})],
    ]));
  }
  await assertIntent('home',/^(安装|获取)( Studio)?$/);
  view.rerender(<Page home={false} />);
  await assertIntent('list',/^更新$/);
  fireEvent.click(screen.getByRole('button',{name:'全部更新'}));
  expect(wire.mock.calls.filter(([cmd])=>cmd==='install_app')).toHaveLength(1);
  await assertIntent('batch',/^开始更新$/);
  expect(wire.mock.calls).toContainEqual(['install_app', expect.objectContaining({expectedVersion:release.tag})]);
});

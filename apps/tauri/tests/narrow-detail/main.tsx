// Standalone test entry only. The normal application and demo do not import this file.
import React from 'react';
import { createRoot } from 'react-dom/client';
import { installDemoMock } from '../../src/demo/tauri-mock';
import { appZoomFactor, fontScaleFor } from '../../src/utils/density';
import type { AppDetailViewModel, DownloadTaskItem } from '../../src/types';
import '../../src/styles/fluent.css';

installDemoMock();
const { AppDetailModal } = await import('../../src/components/AppDetailModal');
const { default: i18n } = await import('../../src/i18n');
await i18n.changeLanguage('en-US');
const host = document.documentElement;
host.setAttribute('data-font-size', '16');
host.style.setProperty('--font-scale', fontScaleFor('16'));
host.style.setProperty('--app-zoom', String(appZoomFactor('125')));
const diagnostic = 'Missing dependencies: ' + Array.from({ length: 16 }, (_, index) => 'libfixture-' + index).join(', ')
  + ' at /opt/fixture/' + 'w'.repeat(280);
const app: AppDetailViewModel = {
  id: 'fixture/tool', name: 'Fixture', owner: 'fixture', repo: 'tool', category: 'dev',
  category_name: 'Development', icon: '', icon_bg: '#333333', description: 'Local fixture',
  stars: 0, forks: 0, license: 'MIT', latest_version: '1', changelog: '', is_verified: false,
  readme_markdown: '', forge: 'github', forge_host: 'github.com', homepage: null,
  platforms: ['linux'], isLoading: false, is_stale: true,
  releases: [{ name: 'fixture-linux-x64.AppImage', download_url: 'https://invalid.example/fixture.AppImage',
    size_bytes: 256, os: 'linux', arch: 'x64', kind: 'appimage' }],
};
const task: DownloadTaskItem = {
  appId: app.id, rawAppId: app.id, appName: app.name, assetName: app.releases[0].name,
  startedAt: 1, downloadedBytes: 256, totalBytes: 256, speedBytesPerSec: 0, status: 'error',
  mode: 'install', message: diagnostic,
};
function Fixture() {
  const [open, setOpen] = React.useState(false);
  return <div className="app-window">
    <button type="button" onClick={() => setOpen(true)}>Open fixture</button>
    {open && <AppDetailModal app={app} activeDownloadTask={task} isInstalled={false} platformLoading={false}
      onClose={() => setOpen(false)} onInstall={async () => {}} onLaunch={() => {}} />}
  </div>;
}
createRoot(document.getElementById('root')!).render(<Fixture />);

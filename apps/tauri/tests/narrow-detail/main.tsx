// Standalone test entry only. The normal application and demo do not import this file.
import React from 'react';
import { createRoot } from 'react-dom/client';
import { installDemoMock } from '../../src/demo/tauri-mock';
import { appZoomFactor, fontScaleFor } from '../../src/utils/density';
import type { AppDetailViewModel, DownloadTaskItem } from '../../src/types';
import '../../src/styles/fluent.css';

const native = new URLSearchParams(location.search).has('native');
if (!native) installDemoMock();
const { AppDetailModal } = await import('../../src/components/AppDetailModal');
const { initializeI18n } = await import('../../src/i18n');
await initializeI18n('en-US');
const host = document.documentElement;
host.setAttribute('data-font-size', '16');
host.style.setProperty('--font-scale', fontScaleFor('16'));
host.style.setProperty('--app-zoom', String(appZoomFactor('125')));
const diagnostic = 'Missing dependencies: ' + Array.from({ length: 16 }, (_, index) => 'libfixture-' + index).join(', ')
  + ' at /opt/fixture/' + 'w'.repeat(280);
const readme = native
  ? await (await import('@tauri-apps/api/core')).invoke<string>('smoke_markdown')
  : `<div align="center">
\t<sup>Thanks</sup><br>

| <a href="https://example.invalid/sponsor"><img width=64 alt="Logo" src="data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs="><br><b>Project</b><br><sup>Info</sup></a> |
| --- |

| Left | Right |
| :--- | ---: |

</div>

| Outside |
| --- |

## Setup

[Guide](#guide)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">
  <img alt="Demo" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==" srcset="data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs= 1x">
</picture>

~~~js
const name = "fixture";
~~~

## Guide

- [x] Ready :rocket:

Details[^example]

[^example]: Example note.
`;
const app: AppDetailViewModel = {
  id: 'fixture/tool', name: 'Fixture', owner: 'fixture', repo: 'tool', category: 'dev',
  category_name: 'Development', icon: '', icon_bg: '#333333', description: 'Local fixture',
  stars: 0, forks: 0, license: 'MIT', latest_version: '1', changelog: '', is_verified: false,
  readme_markdown: readme, readme_variants: [{ lang: 'en-US', path: 'README.md', markdown: readme }],
  forge: 'github', forge_host: 'github.com', homepage: null,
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

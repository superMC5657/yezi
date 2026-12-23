import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import i18n from '../i18n';
import { OAuthAccountCard } from './OAuthAccountCard';
import { DataBackupRow } from './DataBackupRow';
import { ClientUpdateRow } from './ClientUpdateRow';

vi.mock('../services/api', () => ({
  tauriApi: {
    getOAuthUser: async () => null,
    oauthDeviceStart: async () => ({
      device_code: 'dev-123',
      user_code: 'CODE-456',
      verification_uri: 'https://github.com/login/device',
      expires_in: 900,
      interval: 5,
    }),
    oauthDevicePoll: async () => ({ status: 'pending' }),
    oauthLogout: async () => undefined,
    getFavorites: async () => [],
    getWatchedApps: async () => [],
    getSettings: async () => ({}),
    importUserData: async () => ({
      favorites_added: 0,
      watched_added: 0,
      settings_applied: true,
    }),
  },
}));

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(async () => {
  cleanup();
  await i18n.changeLanguage('zh-CN');
});

describe('Settings subcomponents i18n verification', () => {
  it('renders OAuthAccountCard in zh-CN and en-US', async () => {
    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(<OAuthAccountCard />);
    expect(screen.getByText('GitHub 账号')).toBeTruthy();
    expect(await screen.findByText('登录')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    render(<OAuthAccountCard />);
    expect(screen.getByText('GitHub Account')).toBeTruthy();
    expect(await screen.findByText('Sign In')).toBeTruthy();
  });

  it('renders DataBackupRow in zh-CN and en-US', async () => {
    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(<DataBackupRow />);
    for (const title of ['用户数据', '应用列表', '诊断日志']) expect(screen.getByText(title)).toBeTruthy();
    for (const name of ['导入用户数据', '导出用户数据', '导出应用列表', '打开目录', '导出日志']) {
      expect(screen.getByRole('button', { name })).toBeTruthy();
    }
    unmount();

    await i18n.changeLanguage('en-US');
    render(<DataBackupRow />);
    for (const title of ['User Data', 'App List', 'Diagnostic Logs']) expect(screen.getByText(title)).toBeTruthy();
    for (const name of ['Import User Data', 'Export User Data', 'Export Apps', 'Open Folder', 'Export Logs']) {
      expect(screen.getByRole('button', { name })).toBeTruthy();
    }
  });

  it('renders ClientUpdateRow in zh-CN and en-US', async () => {
    await i18n.changeLanguage('zh-CN');
    const { unmount } = render(<ClientUpdateRow />);
    expect(screen.getByText('客户端更新')).toBeTruthy();
    expect(screen.getByText('检查更新')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    render(<ClientUpdateRow />);
    expect(screen.getByText('Client Update')).toBeTruthy();
    expect(screen.getByText('Check for Updates')).toBeTruthy();
  });
});

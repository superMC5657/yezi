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
    const { container, unmount } = render(<OAuthAccountCard />);
    expect(screen.getByText('GitHub 账号')).toBeTruthy();
    expect(container.querySelector('.settings-row-desc')).toBeNull();
    expect(await screen.findByText('登录')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    const enRender = render(<OAuthAccountCard />);
    expect(screen.getByText('GitHub Account')).toBeTruthy();
    expect(enRender.container.querySelector('.settings-row-desc')).toBeNull();
    expect(await screen.findByText('Sign In')).toBeTruthy();
  });

  it('renders DataBackupRow in zh-CN and en-US', async () => {
    await i18n.changeLanguage('zh-CN');
    const { container, unmount } = render(<DataBackupRow />);
    expect(screen.getByText('导出与备份')).toBeTruthy();
    expect(container.querySelector('.settings-row-desc')).toBeNull();
    expect(screen.getByText('导出应用列表')).toBeTruthy();
    expect(screen.getByText('导出用户数据')).toBeTruthy();
    expect(screen.getByText('导入用户数据')).toBeTruthy();
    expect(screen.getByText('导出日志')).toBeTruthy();
    expect(screen.getByText('打开目录')).toBeTruthy();
    unmount();

    await i18n.changeLanguage('en-US');
    render(<DataBackupRow />);
    expect(screen.getByText('Export & Backup')).toBeTruthy();
    expect(screen.getByText('Export Apps')).toBeTruthy();
    expect(screen.getByText('Export User Data')).toBeTruthy();
    expect(screen.getByText('Import User Data')).toBeTruthy();
    expect(screen.getByText('Export Logs')).toBeTruthy();
    expect(screen.getByText('Open Folder')).toBeTruthy();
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

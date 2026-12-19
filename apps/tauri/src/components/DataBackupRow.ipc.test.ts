import { beforeEach, describe, expect, it, vi } from 'vitest';
import i18n from '../i18n';

const transport = vi.hoisted(() => {
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  return vi.fn();
});
vi.mock('@tauri-apps/api/core', () => ({ invoke: transport }));

import { exportUserDataBackup } from './DataBackupRow';

describe('user backup IPC', () => {
  beforeEach(() => {
    transport.mockReset().mockImplementation(async (cmd: string) => {
      if (cmd === 'export_backup_to') return { path: '/tmp/fixture.json', favorites: 1, watched: 1 };
      if (cmd === 'get_favorites') return ['fixture/a'];
      if (cmd === 'get_watched_apps') return [{ app_id: 'fixture/a' }];
      if (cmd === 'get_settings') return { theme: 'dark' };
      if (cmd === 'list_custom_apps') return [];
      if (cmd === 'export_backup_file') return '/tmp/fixture.json';
      throw Error(cmd);
    });
  });

  it('exports with one invoke and no backup JSON in the request', async () => {
    expect(await exportUserDataBackup(i18n.t.bind(i18n))).toContain('/tmp/fixture.json');
    expect(transport.mock.calls).toEqual([[
      'export_backup_to', { fileName: expect.stringMatching(/^yezi-backup-\d{8}-\d{6}\.json$/) },
    ]]);
  });
});

import { createElement } from 'react';
import { fireEvent, render } from '@testing-library/react';
import fixture from '../../../../tests/fixtures/backup-v1.json';
import { describe, expect, it, vi } from 'vitest';
import {
  DataBackupRow,
  exportUserDataBackup,
  exportDiagnosticLogs,
} from './DataBackupRow';
import { tauriApi } from '../services/api';
import i18n from '../i18n';

describe('DataBackupRow shared export', () => {
  it('uses the path and counts returned with the Core export', async () => {
    const exportFile = vi.spyOn(tauriApi, 'exportBackupTo')
      .mockResolvedValue({ path: '/tmp/yezi-backup.json', installed: 5, favorites: 3, watched: 2 });
    try {
      expect(await exportUserDataBackup(i18n.t.bind(i18n))).toBe(
        i18n.t('backup.export_success', { path: '/tmp/yezi-backup.json', apps: 5, fav: 3, watch: 2 }),
      );
      expect(exportFile).toHaveBeenCalledTimes(1);
    } finally {
      exportFile.mockRestore();
    }
  });

  it.each([null, new Error('destination is not writable')])('renders feedback for a cancelled or failed user export', async (result) => {
    const spy = vi.spyOn(tauriApi, 'exportBackupTo').mockImplementation(async () => {
      if (result instanceof Error) throw result;
      return result;
    });
    const view = render(createElement(DataBackupRow));
    try {
      fireEvent.click(view.getByRole('button', { name: i18n.t('settings.export_user_data') }));
      const notice = await view.findByRole(result ? 'alert' : 'status');
      expect(notice.textContent).toBe(result
        ? i18n.t('backup.export_failed', { error: result.toString() })
        : i18n.t('backup.export_cancelled'));
    } finally {
      view.unmount();
      spy.mockRestore();
    }
  });

  it('export helpers return null quietly when user cancels save dialog', async () => {
    const exportUserSpy = vi.spyOn(tauriApi, 'exportBackupTo').mockResolvedValue(null);
    const exportLogSpy = vi.spyOn(tauriApi, 'exportLogBundle').mockResolvedValue(null);

    try {
      const t = i18n.t.bind(i18n);
      expect(await exportUserDataBackup(t)).toBeNull();
      expect(await exportDiagnosticLogs(t)).toBeNull();
    } finally {
      exportUserSpy.mockRestore();
      exportLogSpy.mockRestore();
    }
  });
});

describe('DataBackupRow shared draft restore', () => {
  it('sends the v1 export to core once and displays its partial result without saving again', async () => {
    const backup = fixture.backup;
    const text = JSON.stringify({
      ...backup,
      custom_apps: [...fixture.backup.custom_apps, ...fixture.invalid_entries, fixture.blocked_entry],
    });
    const restore = vi.spyOn(tauriApi, 'importUserData').mockResolvedValue(fixture.partial_result);
    const save = vi.spyOn(tauriApi, 'saveCustomApp').mockRejectedValue(new Error('duplicate'));
    const draftsChanged = vi.fn();
    const imported = vi.fn();
    window.addEventListener('yezi:custom-apps-changed', draftsChanged);
    window.addEventListener('yezi:data-imported', imported);
    const previous = i18n.language;
    await i18n.changeLanguage('zh-CN');
    const view = render(createElement(DataBackupRow));
    try {
      fireEvent.change(view.container.querySelector('input[type=file]')!, {
        target: { files: [{ text: async () => text }] },
      });
      const notice = await view.findByRole('status');
      expect(notice.classList.contains('is-warning')).toBe(true);
      expect(notice.textContent).toContain('部分导入');
      expect(notice.textContent).toContain('已恢复 1 · 无效跳过 2 · 保存失败 1');
      expect(restore).toHaveBeenCalledTimes(1);
      expect(restore).toHaveBeenCalledWith(text);
      expect(save).not.toHaveBeenCalled();
      expect(draftsChanged).toHaveBeenCalledTimes(1);
      expect(imported).toHaveBeenCalledTimes(1);
    } finally {
      view.unmount();
      window.removeEventListener('yezi:custom-apps-changed', draftsChanged);
      window.removeEventListener('yezi:data-imported', imported);
      restore.mockRestore();
      save.mockRestore();
      await i18n.changeLanguage(previous);
    }
  });
});

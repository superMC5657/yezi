/** 测试窗口外观只在窗口垫有系统材质时与应用主题同步。 */
import { afterEach, describe, expect, it, vi } from 'vitest';

const setTheme = vi.fn(async () => {});
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ setTheme }) }));
vi.mock('./api/client', () => ({ isTauri: true }));

import { syncWindowTheme } from './desktop';

afterEach(() => {
  setTheme.mockReset();
  delete document.documentElement.dataset.windowMaterial;
});

describe('syncWindowTheme', () => {
  it('不透明窗口保持原样', async () => {
    await syncWindowTheme('dark');
    expect(setTheme).not.toHaveBeenCalled();
  });

  it('有材质时指定深浅色，跟随系统时撤销指定', async () => {
    document.documentElement.dataset.windowMaterial = 'mica';
    await syncWindowTheme('dark');
    await syncWindowTheme(null);
    expect(setTheme.mock.calls).toEqual([['dark'], [null]]);
  });

  it('窗口已销毁时不抛错', async () => {
    document.documentElement.dataset.windowMaterial = 'vibrancy';
    setTheme.mockRejectedValueOnce(new Error('window not found'));
    await expect(syncWindowTheme('light')).resolves.toBeUndefined();
  });
});

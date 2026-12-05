import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as clientModule from './client';
import { openUrl } from './settings';

describe('settings.openUrl direct-only contract', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('direct success returns without touching window.open', async () => {
    vi.spyOn(clientModule, 'tauriInvoke').mockResolvedValue(undefined as never);
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue(null);

    await expect(openUrl('https://example.com/prefill?body=1')).resolves.toBeUndefined();
    expect(windowOpenSpy).not.toHaveBeenCalled();
  });

  it('legal https with surrounding spaces and upper scheme still opens direct', async () => {
    const invokeSpy = vi
      .spyOn(clientModule, 'tauriInvoke')
      .mockResolvedValue(undefined as never);
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue(null);

    await expect(openUrl('  HTTPS://example.com/new?body=1  ')).resolves.toBeUndefined();
    expect(invokeSpy).toHaveBeenCalledWith('open_url', { url: 'HTTPS://example.com/new?body=1' });
    expect(windowOpenSpy).not.toHaveBeenCalled();
  });

  it('empty/illegal scheme throws without invoking backend or window.open', async () => {
    const invokeSpy = vi
      .spyOn(clientModule, 'tauriInvoke')
      .mockResolvedValue(undefined as never);
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue({} as unknown as Window);

    await expect(openUrl('   ')).rejects.toThrow('empty url');
    await expect(openUrl('ftp://example.com/x')).rejects.toThrow('unsupported url scheme');
    expect(invokeSpy).not.toHaveBeenCalled();
    expect(windowOpenSpy).not.toHaveBeenCalled();
  });

  it('propagates backend error directly without falling back to window.open', async () => {
    vi.spyOn(clientModule, 'tauriInvoke').mockRejectedValue(new Error('shell open denied'));
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue({} as unknown as Window);

    await expect(openUrl('https://example.com/prefill?body=2')).rejects.toThrow('shell open denied');
    expect(windowOpenSpy).not.toHaveBeenCalled();
  });
});

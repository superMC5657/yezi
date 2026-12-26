import { afterEach, expect, it, vi } from 'vitest';
import { canInvokeTauri, hasTauriBridge, isRealTauriRuntime } from './tauriRuntime';

afterEach(() => { vi.unstubAllGlobals(); });

it('distinguishes a late bridge, mock IPC, and native desktop resources', () => {
  const state = () => [hasTauriBridge(), canInvokeTauri(), isRealTauriRuntime()];
  expect(state()).toEqual([false, false, false]);
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  expect(state()).toEqual([true, false, false]);
  vi.stubGlobal('__TAURI_INTERNALS__', { invoke: vi.fn() });
  vi.stubGlobal('__YEZI_DEMO_MOCK__', true);
  expect(state()).toEqual([true, true, false]);
  vi.stubGlobal('__YEZI_DEMO_MOCK__', false);
  expect(state()).toEqual([true, true, true]);
});

import { tauriApi } from './api';
import { isTauri } from './api/client';
import { createSerializedKeyWriter } from '../lib/serializedKeyWriter';

export function readLegacyPreference(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function writeLocalPreference(key: string, raw: string): void {
  try {
    window.localStorage.setItem(key, raw);
  } catch {
    // Browser privacy mode; the UI keeps its in-memory state.
  }
}

/** The Core row is the durable migration marker; a failed read never becomes "missing". */
export function createUiPreference(
  key: string,
  legacyKey: string,
  readLegacy = () => readLegacyPreference(legacyKey),
) {
  let current: string | null | undefined;
  let ready = false;
  let revision = 0;
  let loading: Promise<void> | undefined;
  const orderedWrite = createSerializedKeyWriter();

  function hydrate(): Promise<void> {
    if (!isTauri || ready || !tauriApi.uiPrefsGet) return Promise.resolve();
    if (loading) return loading;
    const stamp = revision;
    loading = (async () => {
      try {
        let raw = await tauriApi.uiPrefsGet(key);
        if (stamp !== revision || (raw !== null && typeof raw !== 'string')) return;
        if (raw === null) {
          const legacy = readLegacy();
          if (legacy !== null) raw = await tauriApi.uiPrefsSet(key, legacy, true);
          if (stamp !== revision || (raw !== null && typeof raw !== 'string')) return;
        }
        current = raw;
        ready = true;
      } catch {
        // Keep the legacy display fallback and retry on the next mount.
      }
    })().finally(() => { loading = undefined; });
    return loading;
  }

  function write(raw: string): void {
    if (!isTauri) {
      writeLocalPreference(legacyKey, raw);
      return;
    }
    current = raw;
    const stamp = ++revision;
    void orderedWrite(key, async () => {
      const saved = await tauriApi.uiPrefsSet(key, raw);
      if (stamp === revision && typeof saved === 'string') ready = true;
    });
  }

  const read = (): string | null => current !== undefined ? current : readLegacy();
  return { hydrate, write, read, isReady: () => ready, hasSnapshot: () => current !== undefined };
}

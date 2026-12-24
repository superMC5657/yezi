/** The SQLite wire uses the same section keys as GPUI: b and c. */
import { createUiPreference, readLegacyPreference } from '../services/uiPreferences';

export const PENDING_SECTION_PREFS_STORAGE_KEY = 'yezi:pending.sectionPrefs';
export const PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY = 'yezi:pending_section_prefs';

type PendingSectionPrefs = { supplemental: boolean; runtime: boolean };
const DEFAULTS = { supplemental: false, runtime: false };

function parse(raw: string | null): PendingSectionPrefs | null {
  if (raw === null) return null;
  try {
    const row = JSON.parse(raw);
    if (typeof row !== 'object' || row === null || Array.isArray(row)) return null;
    return {
      supplemental: [row.b, row.supplemental, row.optional].find((v) => typeof v === 'boolean') ?? DEFAULTS.supplemental,
      runtime: [row.c, row.runtime].find((v) => typeof v === 'boolean') ?? DEFAULTS.runtime,
    };
  } catch {
    return null;
  }
}

function encode({ supplemental, runtime }: PendingSectionPrefs) {
  return JSON.stringify({ b: supplemental, c: runtime });
}

const pendingPreference = createUiPreference(
  'ui.pending.section_prefs', PENDING_SECTION_PREFS_STORAGE_KEY, () => {
    const legacy = parse(readLegacyPreference(PENDING_SECTION_PREFS_STORAGE_KEY))
      ?? parse(readLegacyPreference(PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY));
    return legacy ? encode(legacy) : null;
  },
);

export const hydratePendingSectionPrefs = pendingPreference.hydrate;
export const pendingSectionPrefsReady = pendingPreference.isReady;

export function getPendingSectionPrefs(): PendingSectionPrefs {
  return parse(pendingPreference.read()) ?? DEFAULTS;
}

export function setPendingSectionPrefs(prefs: PendingSectionPrefs): void {
  pendingPreference.write(encode(prefs));
}

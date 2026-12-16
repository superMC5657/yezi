import { useMemo, useRef, useState } from 'react';
import type { CatalogSync } from '../../app/hooks/useCatalogSync';

function parseSources(value: string): string[] | null {
  try {
    const rows: unknown = JSON.parse(value);
    return Array.isArray(rows) && rows.every((row) => typeof row === 'string' && row.trim())
      ? rows : null;
  } catch {
    return null;
  }
}

interface SourceRow {
  id: number;
  value: string;
}

export function useCatalogEditor(raw: string, sync: CatalogSync) {
  const corrupt = sync.loaded && raw === 'null';
  const saved = useMemo(() => parseSources(raw), [raw]);
  const [expanded, setExpanded] = useState(false);
  const [draft, setDraft] = useState<{ base: string; rows: SourceRow[]; confirming: boolean } | null>(null);
  const nextId = useRef(-1);
  if (draft && draft.base !== raw) setDraft(null);

  const rows = draft?.rows ?? (saved ?? []).map((value, id) => ({ id, value }));
  const values = rows.map(({ value }) =>
    value.trim().replace(/^(https?|file):\/\//i, (scheme) => scheme.toLowerCase()),
  );
  const dirty = saved !== null && (saved.length !== values.length || values.some((value, i) => value !== saved[i]));
  const canCancel = dirty || rows.some((row, i) => row.value !== saved?.[i]);
  const confirming = !!draft?.confirming;
  const pending = !!sync.pending;
  const invalid = values.includes('') ? 'settings.catalog_blank' as const
    : new Set(values).size !== values.length ? 'settings.catalog_duplicate' as const : null;

  const edit = (next: SourceRow[]) => {
    if (pending) return;
    sync.clear();
    setDraft({ base: raw, rows: next, confirming: false });
  };

  const save = () => {
    if (!saved || !sync.loaded || pending || !dirty || invalid) return;
    if (!confirming && rows.some(({ id }, index) => saved[id] !== values[index])) {
      setDraft({ base: raw, rows, confirming: true });
      return;
    }
    setDraft({ base: raw, rows, confirming: false });
    void sync.run(values);
  };

  return {
    expanded, setExpanded, sync, rows, pending, confirming, invalid, dirty, canCancel, save,
    readable: saved !== null && sync.loaded,
    corrupt,
    recover: () => {
      if (corrupt && !pending) void sync.run([]);
    },
    add: () => edit([...rows, { id: nextId.current--, value: '' }]),
    remove: (id: number) => edit(rows.filter((row) => row.id !== id)),
    change: (id: number, value: string) => edit(rows.map((row) => row.id === id ? { id, value } : row)),
    cancel: () => {
      setDraft(null);
      sync.clear();
    },
  };
}

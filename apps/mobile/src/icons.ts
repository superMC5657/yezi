import { useSyncExternalStore } from 'react';
import { catalog } from './catalog';
import { project } from './project';

// The banner and a visible row may request the same icon in the same frame.
const pending = new Map<string, Promise<string | null>>();
const retryAfter = new Map<string, number>();
const ICON_BACKOFF_MS = 30_000;
const MAX_FAILURES = 256;
const BATCH = 48;

const image = (url?: string | null) => url?.startsWith('data:image/') ? url : null;

function shared(key: string, load: () => Promise<string | null>) {
  const existing = pending.get(key);
  if (existing) return existing;
  const request = load().catch(() => null).then(image).finally(() => pending.delete(key));
  pending.set(key, request);
  return request;
}

let waiting: { id: string; done: (url: string | null) => void }[] = [];

function flush() {
  const rows = waiting;
  waiting = [];
  for (let start = 0; start < rows.length; start += BATCH) {
    const batch = rows.slice(start, start + BATCH);
    project.confirmedIcons(batch.map(row => row.id)).catch(() => []).then(urls =>
      batch.forEach((row, index) => row.done(urls[index] ?? null)));
  }
}

/** Icons on this device. Rows that appear together share one request. */
export function storedIcon(source: string, id: string) {
  return shared('stored:' + source, () => new Promise(done => {
    if (!waiting.length) queueMicrotask(flush);
    waiting.push({ id, done });
  }));
}

export function deferIcon(source: string) {
  retryAfter.delete(source);
  retryAfter.set(source, Date.now() + ICON_BACKOFF_MS);
  if (retryAfter.size > MAX_FAILURES) retryAfter.delete(retryAfter.keys().next().value!);
}

/** Checks the source again. Undefined while a recent failure is still backing off. */
export function onlineIcon(source: string, id: string) {
  const key = 'online:' + source;
  if (!pending.has(key) && (retryAfter.get(source) ?? 0) > Date.now()) return;
  return shared(key, () => catalog.icon(id, true)).then(url => {
    if (url) retryAfter.delete(source);
    else deferIcon(source);
    return url;
  });
}

// A new icon source applies to every list that already shows the project. Null means initials.
// Choices only live as long as the catalog and account they were made in.
let scope: string | undefined;
const chosen = new Map<string, string | null>();
const listeners = new Set<() => void>();

export function chooseIcon(at: string, id: string, url: string | null) {
  if (at !== scope) {
    scope = at;
    chosen.clear();
  }
  chosen.set(id, image(url));
  for (const notify of listeners) notify();
}

function subscribe(notify: () => void) {
  listeners.add(notify);
  return () => { listeners.delete(notify); };
}

export function useChosenIcon(at: string, id: string) {
  return useSyncExternalStore(subscribe, () => at === scope ? chosen.get(id) : undefined);
}

export type InvokeArgs = Record<string, unknown>;

export function asRecord(args: unknown): InvokeArgs {
  if (args && typeof args === 'object' && !Array.isArray(args) && !(args instanceof ArrayBuffer)) {
    return args as InvokeArgs;
  }
  return {};
}

export function argStr(a: InvokeArgs, ...keys: string[]): string {
  for (const k of keys) {
    const v = a[k];
    if (typeof v === 'string') return v;
  }
  return '';
}

export function argNum(a: InvokeArgs, ...keys: string[]): number | undefined {
  for (const k of keys) {
    const v = a[k];
    if (typeof v === 'number' && Number.isFinite(v)) return v;
    if (typeof v === 'string' && v.trim() !== '' && Number.isFinite(Number(v))) return Number(v);
  }
  return undefined;
}

export const delay = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

export const DAY_SECS = 86400;

/** 秒级时间戳（与后端 `now_secs` 同口径）。 */
export function nowSecs(): number {
  return Math.floor(Date.now() / 1000);
}

// demo 未知 key 兜底：仅 dev 告警，未知 key 逐个 console.error，不抛错、不改现有取值行为。
export function warnUnknownArgs(
  allowedKeys: readonly string[],
  actualArgs: InvokeArgs,
  handler?: string,
): void {
  if (typeof process !== 'undefined' && process.env?.NODE_ENV === 'production') return;
  const allowed = new Set(allowedKeys);
  for (const key of Object.keys(actualArgs ?? {})) {
    if (!allowed.has(key)) {
      console.error(
        `[demo-args] unknown key "${key}"${handler ? ` for "${handler}"` : ''} — allowed: ${allowedKeys.join(', ')}`,
      );
    }
  }
}

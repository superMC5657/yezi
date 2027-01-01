import { useLayoutEffect, useRef, useState } from 'react';
import { useDocumentEffect } from './useDocumentEffect';
import { appZoomFactor } from '../../tauri/src/utils/density';
import { commands, CMD, tauriInvoke } from './commands';
import { setLanguage } from './i18n';

export const appearanceKeys = ['theme', 'language', 'ui_scale', 'font_size'] as const;
export type AppearanceKey = typeof appearanceKeys[number];
export type Appearance = Record<AppearanceKey, { value: string; options: string[] }>;
type Writes = Partial<Record<AppearanceKey, Promise<void>>>;

function useTheme(theme: string | undefined, nativeTheme: boolean) {
  useDocumentEffect(() => {
    const root = document.documentElement;
    const followSystem = !theme || theme === 'system';
    const scheme = followSystem ? window.matchMedia?.('(prefers-color-scheme: dark)') : undefined;
    let request = 0;
    const paint = (dark: boolean) => {
      root.dataset.theme = dark ? 'dark' : 'light';
      root.style.colorScheme = root.dataset.theme;
    };
    const apply = (event?: Event) => {
      const id = ++request;
      const dark = theme === 'dark' || !!scheme?.matches;
      if (event?.type !== 'yezi://theme-changed') paint(dark);
      if (!theme || !nativeTheme) return;
      const args = theme === 'system' ? { dark, followSystem: true } : { dark };
      void tauriInvoke<boolean>(CMD.applyTheme, 3000, args).then(applied => {
        if (request === id && theme === 'system' && typeof applied === 'boolean') paint(applied);
      }).catch(() => {});
    };
    apply();
    scheme?.addEventListener('change', apply);
    if (nativeTheme && followSystem) window.addEventListener('yezi://theme-changed', apply);
    return () => {
      request++;
      scheme?.removeEventListener('change', apply);
      if (nativeTheme && followSystem) window.removeEventListener('yezi://theme-changed', apply);
    };
  }, [theme, nativeTheme]);
}

export function useAppearance(snapshot?: Appearance, nativeTheme = false) {
  const [display, setDisplay] = useState(snapshot);
  const confirmed = useRef(snapshot);
  const pending = useRef<Writes>({});
  const [errors, setErrors] = useState<Partial<Record<AppearanceKey, boolean>>>({});

  useDocumentEffect(() => {
    const reset = () => {
      pending.current = {};
      setErrors({});
      setDisplay(confirmed.current);
    };
    window.addEventListener('yezi://settings-changed', reset);
    return () => {
      pending.current = {};
      window.removeEventListener('yezi://settings-changed', reset);
    };
  }, []);

  useLayoutEffect(() => {
    if (!snapshot) return;
    const writes = { ...pending.current };
    setDisplay(old => {
      const next = { ...snapshot };
      for (const key of appearanceKeys) {
        if (writes[key] && old) next[key] = old[key];
      }
      return next;
    });
    // A pending edit masks the imported value only until its own receipt.
    confirmed.current = snapshot;
  }, [snapshot]);

  useTheme(display?.theme.value, nativeTheme);
  setLanguage(display?.language.value === 'en-US' ? 'en-US' : 'zh-CN');
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.fontSize = display?.font_size.value ?? '';
    root.style.setProperty('--app-zoom', String(appZoomFactor(display?.ui_scale.value ?? '') ?? 1));
  }, [display?.font_size.value, display?.ui_scale.value]);

  function select(key: AppearanceKey, value: string) {
    if (!display || !display[key].options.includes(value) || display[key].value === value) return;
    const choice = { ...display[key], value };
    setDisplay(old => ({ ...old!, [key]: choice }));
    setErrors(old => ({ ...old, [key]: false }));
    // Serialize each key until its real database receipt. Different keys can settle independently.
    const queue = pending.current;
    const write = (queue[key] ?? Promise.resolve()).then(async () => {
      if (pending.current !== queue) return;
      try {
        await commands.saveAppearance(key, value);
        if (pending.current === queue) confirmed.current = { ...confirmed.current!, [key]: choice };
      } catch {
        if (pending.current[key] !== write) return;
        const previous = confirmed.current![key];
        setDisplay(old => ({ ...old!, [key]: previous }));
        setErrors(old => ({ ...old, [key]: true }));
      } finally {
        if (pending.current[key] === write) delete pending.current[key];
      }
    });
    pending.current[key] = write;
  }

  return { display, select, errors };
}

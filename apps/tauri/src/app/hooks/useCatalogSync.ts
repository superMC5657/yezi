import { useLatestCallback } from './mountCtx';
import { useMemo, useRef, useState } from 'react';
import { useFeedbackState } from '../../components/useFeedbackState';
import i18n from '../../i18n';
import { tauriApi } from '../../services/api';

export type CatalogSync = ReturnType<typeof useCatalogSync>;

function refreshCatalog() {
  window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
  window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
}

// 保存与手动同步共用应用级门禁，离开设置页再返回也不会重复提交。
export function useCatalogSync(loaded: boolean, onSaved: (value: string) => void) {
  const busy = useRef(false);
  const feedbackRevision = useRef(0);
  const importRevision = useRef(0);
  const [pending, setPending] = useState<'saving' | 'syncing' | null>(null);
  const { feedback, show, clear } = useFeedbackState({ successDurationMs: 5000 });

  const run = useLatestCallback(async (sources?: string[]) => {
    if (busy.current || (sources && !loaded)) return;
    busy.current = true;
    clear();
    try {
      if (sources) {
        setPending('saving');
        const value = JSON.stringify(sources);
        const beforeSave = importRevision.current;
        const revision = feedbackRevision.current;
        try {
          if (!(await tauriApi.saveSetting('catalog_source_urls', value))) {
            if (revision === feedbackRevision.current) show(i18n.t('settings.catalog_save_failed'), 'error');
            return;
          }
        } catch {
          if (revision === feedbackRevision.current) show(i18n.t('settings.catalog_save_failed'), 'error');
          return;
        }
        if (beforeSave !== importRevision.current) {
          // 导入和保存回执的到达顺序不代表数据库写入顺序。重读已持久化的额外源。
          try {
            let readRevision: number;
            let actual: string | undefined;
            do {
              readRevision = importRevision.current;
              actual = (await tauriApi.getSettings()).catalog_source_urls;
            } while (readRevision !== importRevision.current);
            if (typeof actual !== 'string') throw new Error('Missing catalog setting');
            onSaved(actual);
            if (actual !== value) {
              refreshCatalog();
              return;
            }
          } catch {
            show(i18n.t('settings.catalog_load_failed'), 'error');
            refreshCatalog();
            return;
          }
        } else {
          onSaved(value);
        }
      }

      setPending('syncing');
      const revision = feedbackRevision.current;
      const prefix = sources ? i18n.t('settings.catalog_saved') : '';
      try {
        const {
          count, failed_sources = 0, all_failed = false, failures = [], graduated = [],
        } = await tauriApi.syncCatalog(true);
        if (revision !== feedbackRevision.current) return;
        const message = import.meta.env.VITE_DEMO
          ? i18n.t('settings.catalog_demo')
          : all_failed
            ? i18n.t('settings.catalog_sync_failed')
            : failed_sources > 0
              ? i18n.t('settings.catalog_partial', { failed: failed_sources, count })
              : i18n.t('settings.catalog_synced', { count });
        const hint = graduated.length
          ? i18n.t('settings.catalog_graduated', { apps: graduated.join(', ') })
          : '';
        const details = failures.map(({ index, reason }) => {
          const source = index === 0
            ? i18n.t('settings.catalog_failure_primary')
            : i18n.t('settings.catalog_failure_row', { index });
          return ` ${source}: ${i18n.t(`settings.catalog_failure_${reason}`)}`;
        }).join(';');
        show(prefix + message + hint + details, all_failed ? 'error' : failed_sources > 0 ? 'warning' : 'success');
      } catch {
        if (revision === feedbackRevision.current) {
          show(prefix + i18n.t('settings.catalog_sync_failed'), 'error');
        }
      } finally {
        // 即使拉取失败，移除源后目录也可能已变更；转正后的自维护草稿同样需要重载。
        refreshCatalog();
      }
    } finally {
      busy.current = false;
      setPending(null);
    }
  });

  const invalidateFeedback = useLatestCallback(() => {
    feedbackRevision.current++;
    clear();
  });

  const noteImport = useLatestCallback(() => { importRevision.current++; });

  return useMemo(
    () => ({ loaded, pending, run, feedback, clear, invalidateFeedback, noteImport }),
    [loaded, pending, run, feedback, clear, invalidateFeedback, noteImport],
  );
}

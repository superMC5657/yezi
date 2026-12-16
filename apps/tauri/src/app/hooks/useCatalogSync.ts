import { useRef, useState } from 'react';
import { useFeedbackState } from '../../components/useFeedbackState';
import i18n from '../../i18n';
import { tauriApi } from '../../services/api';

export type CatalogSync = ReturnType<typeof useCatalogSync>;

// 保存与手动同步共用应用级门禁，离开设置页再返回也不会重复提交。
export function useCatalogSync(loaded: boolean, onSaved: (value: string) => void) {
  const busy = useRef(false);
  const [pending, setPending] = useState<'saving' | 'syncing' | null>(null);
  const { feedback, show, clear } = useFeedbackState({ successDurationMs: 5000 });

  const run = async (sources?: string[]) => {
    if (busy.current || (sources && !loaded)) return;
    busy.current = true;
    clear();
    try {
      if (sources) {
        setPending('saving');
        const value = JSON.stringify(sources);
        try {
          if (!(await tauriApi.saveSetting('catalog_source_urls', value))) {
            show(i18n.t('settings.catalog_save_failed'), 'error');
            return;
          }
        } catch {
          show(i18n.t('settings.catalog_save_failed'), 'error');
          return;
        }
        onSaved(value);
      }

      setPending('syncing');
      const prefix = sources ? i18n.t('settings.catalog_saved') : '';
      try {
        const { count, failed_sources = 0, graduated = [] } = await tauriApi.syncCatalog(true);
        const message = import.meta.env.VITE_DEMO
          ? i18n.t('settings.catalog_demo')
          : failed_sources > 0
            ? i18n.t('settings.catalog_partial', { failed: failed_sources, count })
            : i18n.t('settings.catalog_synced', { count });
        const hint = graduated.length
          ? i18n.t('settings.catalog_graduated', { apps: graduated.join(', ') })
          : '';
        show(prefix + message + hint, failed_sources > 0 ? 'warning' : 'success');
      } catch {
        show(prefix + i18n.t('settings.catalog_sync_failed'), 'error');
      } finally {
        // 即使拉取失败，移除源后目录也可能已变更；转正后的自维护草稿同样需要重载。
        window.dispatchEvent(new CustomEvent('yezi:catalog-synced'));
        window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
      }
    } finally {
      busy.current = false;
      setPending(null);
    }
  };

  return { loaded, pending, run, feedback, clear };
}

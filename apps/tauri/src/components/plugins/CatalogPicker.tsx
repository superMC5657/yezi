import { useEffect, useState } from 'react';
import { Check, ChevronLeft, ChevronRight, LockKeyhole, Plus, Search, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { pluginAction, type CatalogEntry, type CatalogPage, type CommandInput } from '../../services/api/plugins';
import { CountLabel } from '../CountBadge';

export type Scope = Extract<CommandInput, { kind: 'catalog.selection' }>;
type SearchState = { query: string; page: number };

export function CatalogPicker({ current, scope, selected, change, search, navigate, preview, close, busy }: {
  current: string; scope: Scope; selected: CatalogEntry[]; change: (apps: CatalogEntry[]) => void;
  search: SearchState; navigate: (state: SearchState) => void; preview: () => void; close: () => void; busy: boolean;
}) {
  const { t } = useTranslation();
  const [reload, retry] = useState(0);
  const [response, set] = useState<{ search: SearchState; reload: number; data?: CatalogPage }>();
  useEffect(() => {
    let active = true;
    const load = () => void pluginAction<CatalogPage>({ action: 'catalog', current, ...search })
      .then(data => { if (active) set({ search, reload, data }); }, () => { if (active) set({ search, reload }); });
    const timer = window.setTimeout(load, search.query ? 120 : 0);
    return () => { active = false; window.clearTimeout(timer); };
  }, [current, search, reload]);
  const latest = response?.search === search && response.reload === reload;
  const data = latest && response.data;
  const size = 1 + selected.length;
  const remove = (id: string) => change(selected.filter(item => item.id !== id));
  const phrase = scope.min === scope.max ? 'catalog_fixed' : 'catalog_range';
  const pinned = data ? data.current : response?.data?.current;
  return <>
    <div className="modal-body plugin-body plugin-picker">
      <div className="plugin-shelf-heading">
        <CountLabel label={t('plugins.selection')} count={size} />
        <span className="plugin-note">{t(`plugins.${phrase}`, { min: scope.min, max: scope.max })}</span>
      </div>
      <div className="catalog-chosen">
        <span className="catalog-chip" title={t('plugins.catalog_locked') + ' · ' + current}>
          <LockKeyhole size={13} aria-label={t('plugins.catalog_locked')} />{pinned?.name || current}
        </span>
        {selected.map(row => <button type="button" className="catalog-chip" key={row.id} disabled={busy}
          title={row.id} aria-label={t('plugins.catalog_deselect') + ' · ' + row.name} onClick={() => remove(row.id)}>
          {row.name}<X size={14} aria-hidden />
        </button>)}
      </div>
      <label className="catalog-search"><Search size={16} aria-hidden />
        <input type="search" className="settings-input" value={search.query} disabled={busy}
          placeholder={t('plugins.catalog_search')} aria-label={t('plugins.catalog_search')}
          onChange={e => navigate({ page: 0, query: e.target.value })} />
      </label>
      <div className="catalog-options" aria-live="polite" aria-busy={!latest}>
        {!latest ? <span className="plugin-note">{t('plugins.catalog_loading')}</span>
          : !data ? <><span role="alert">{t('plugins.catalog_failed')}</span>
            <button className="btn-fluent btn-secondary btn-compact" onClick={() => retry(reload + 1)}>{t('plugins.retry')}</button></>
          : data.items.length === 0 ? <p className="plugin-note">{t('plugins.catalog_empty')}</p>
          : data.items.map(item => {
            const checked = selected.some(row => row.id === item.id);
            return <button type="button" className="catalog-row" key={item.id} aria-pressed={checked}
              disabled={busy || (!checked && size >= scope.max)}
              aria-label={t(checked ? 'plugins.catalog_deselect' : 'plugins.catalog_select') + ' · ' + item.name + (checked ? ' · ' + item.id : '')}
              onClick={() => checked ? remove(item.id) : change([...selected, item])}>
              <span className="catalog-monogram" aria-hidden>{Array.from(item.name)[0]}</span>
              <span className="catalog-row-label"><strong>{item.name}</strong><small>{item.id}</small></span>
              {checked ? <Check size={17} aria-hidden /> : <Plus size={17} aria-hidden />}
            </button>;
          })}
      </div>
    </div>
    <div className="modal-footer plugin-confirm-footer">
      {(search.page > 0 || data && data.has_more) && <div className="modal-footer-start">
        <button type="button" className="modal-header-btn" aria-label={t('plugins.catalog_previous')}
          disabled={busy || search.page === 0} onClick={() => navigate({ ...search, page: search.page - 1 })}>
          <ChevronLeft size={16} aria-hidden /></button>
        <button type="button" className="modal-header-btn" aria-label={t('plugins.catalog_next')}
          disabled={busy || !data || !data.has_more} onClick={() => navigate({ ...search, page: search.page + 1 })}>
          <ChevronRight size={16} aria-hidden /></button>
      </div>}
      <div className="modal-footer-actions">
        <button className="btn-fluent btn-secondary" onClick={close}>{t('common.cancel')}</button>
        <button className="btn-fluent btn-primary" disabled={busy || size < scope.min || size > scope.max || !data}
          onClick={preview}>{t('plugins.catalog_preview')}</button>
      </div>
    </div>
  </>;
}

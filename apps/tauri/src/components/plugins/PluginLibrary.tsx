import { Plus, Puzzle, Settings2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Action, Offer, Snapshot } from '../../services/api/plugins';
import { CountLabel } from '../CountBadge';
import { SearchBox } from '../SearchBox';
import { SegmentedControl } from '../SegmentedControl';
import { SettingsIconButton } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { Discovery, PluginGlyph } from './Discovery';
import { MarketReason, MarketStatus } from './Market';
import { name, Paused } from './shared';
import { usePluginSearch } from './usePluginSearch';

const btn = 'btn-fluent btn-secondary btn-compact';
export type Shelf = 'discover' | 'installed' | 'updates';

export function PluginLibrary({ snapshot, shelf, query, search, navigate, busy, preview, edit, submit, pick, reload }: {
  snapshot: Snapshot; shelf: Shelf; query: string; search: (q: string) => void; navigate: (tab: Shelf) => void;
  busy: boolean; preview: (offer: Offer) => void; edit: (id: string) => void; submit: (a: Action) => void; pick: () => void; reload: () => void;
}) {
  const { t, i18n } = useTranslation();
  const { result, loading } = usePluginSearch(snapshot, query);
  const total = Object.keys(snapshot.plugins).length;
  const available = snapshot.discovery.some(o => o.action === 'update');
  const updates = result?.discovery.filter(o => o.action === 'update');
  const listing = snapshot.discovery.length > 0 || snapshot.market.state !== 'unconfigured';
  const active = !listing ? 'installed' : shelf === 'updates' && !available ? 'installed' : shelf;
  const entries = Object.entries(result?.plugins ?? {});
  const offers = (active === 'updates' ? updates : result?.discovery) ?? [];
  const hasNotices = active === 'discover' && !!Object.keys(result?.market.notices ?? {}).length;
  const install = <button disabled={busy} className={!listing && !total ? 'btn-fluent btn-primary' : btn} onClick={pick}>
    <Plus aria-hidden />{t('plugins.preview')}</button>;
  return <>
    {listing && <div className="plugin-shelf-heading">
      <SegmentedControl<Shelf> size="compact" ariaLabel={t('plugins.title')} value={active} onChange={navigate} options={[
        { value: 'discover', label: t('plugins.discover') },
        { value: 'installed', label: result
          ? <CountLabel label={t('plugins.installed')} count={entries.length} active={active === 'installed'} />
          : t('plugins.installed') },
        ...available ? [{ value: 'updates' as const, label: updates
          ? <CountLabel label={t('plugins.market_updates')} count={updates.length} active={active === 'updates'} />
          : t('plugins.market_updates') }] : [],
      ]} />
      {install}
    </div>}
    {!listing && total > 0 && <div className="plugin-list-heading"><strong>{t('plugins.installed')}</strong>{install}</div>}
    {(listing || total > 0 || query) && <div className="plugin-search">
      <SearchBox query={query} onChange={search} placeholder={t('plugins.market_search')} clearLabel={t('plugins.market_clear')} />
    </div>}
    <MarketStatus market={snapshot.market} busy={busy} reload={reload} />
    {loading ? <span className="plugin-note" role="status">{t('plugins.busy')}</span>
      : !result ? <span role="alert">{t('plugins.market_search_error')}</span>
      : active !== 'installed' ? <Discovery offers={offers} snapshot={result} updates={active === 'updates'} busy={busy} preview={preview} manage={edit} />
      : <>
        {!entries.length && !query.trim() && <div className="plugin-empty">
          <span className="plugin-glyph"><Puzzle size={28} strokeWidth={1.5} aria-hidden /></span>
          <h4>{t('plugins.empty')}</h4>
          <span>{t('plugins.empty_hint')}</span>
          {listing ? <button className="btn-fluent btn-primary" onClick={() => navigate('discover')}>{t('plugins.discover')}</button> : install}
        </div>}
        {entries.length > 0 && <div>{entries.map(([key, p]) => {
          const label = name(p.package, i18n.language);
          const { reason, blocked } = result.market.installed[key] ?? {};
          const offer = snapshot.discovery.find(o => o.package.manifest.id === key);
          return <div className="plugin-row" key={key}>
            <PluginGlyph icon={offer?.icon} />
            <div className="plugin-identity"><div title={label}>{label}</div>
              <small>{p.package.manifest.publisher && p.package.manifest.publisher + " · "}v{p.package.manifest.version} · {t(`plugins.${p.package.source}`)}</small>
              {p.enabled && !!p.needs_configuration?.length && <span className="plugin-paused">{t('plugins.needs_setup')}</span>}
              {p.enabled && p.provider_missing && <span className="plugin-paused">{t('plugins.provider_missing')}</span>}
              {reason && <MarketReason reason={reason} />}
              {p.paused && !blocked && <Paused reason={p.paused} />}
            </div>
            {offer?.action === 'update' && <button className={btn} disabled={busy}
              onClick={() => preview(offer)}>{t('plugins.update')} · v{offer.package.manifest.version}</button>}
            {p.purge_pending
              ? <button className={btn} disabled={busy} onClick={() => submit({ action: 'remove', id: key, purge: true })}>
                  {t('plugins.retry_purge')}</button>
              : <>
                {blocked ? null : p.paused
                  ? <button className={btn} disabled={busy} onClick={() => submit({ action: 'enable', id: key, enabled: true })}>
                      {t('plugins.resume')}</button>
                  : <ToggleSwitch label={label} checked={p.enabled} disabled={busy}
                      onChange={enabled => submit({ action: 'enable', id: key, enabled })} />}
                <SettingsIconButton disabled={busy} label={t('plugins.settings') + ' · ' + label}
                  onClick={() => edit(key)}><Settings2 aria-hidden /></SettingsIconButton>
              </>}
          </div>;
        })}</div>}
      </>}
    {query.trim() && result && !hasNotices && !(active === 'installed' ? entries.length : offers.length) &&
      <div className="plugin-empty" role="status">{t('plugins.market_empty')}</div>}
  </>;
}

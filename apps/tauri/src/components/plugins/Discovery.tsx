import { Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { MarketNotice, Package, Snapshot } from '../../services/api/plugins';
import { CountLabel } from '../CountBadge';
import { SegmentedControl } from '../SegmentedControl';
import { entryOf, providesChat } from './entry';
import { PluginGlyph } from './Glyph';
import { MarketReason } from './Market';
import { Official } from './Official';
import { commandLabels, name, noticeName, PluginError, summaryOf } from './shared';
import type { Library } from './useLibrary';

const btn = 'btn-fluent btn-secondary btn-compact';
const FILTERS = ['all', 'readme', 'changelog', 'compare', 'ai'] as const;
export type Filter = (typeof FILTERS)[number];

function uses(pkg: Package | undefined, filter: Filter) {
  if (filter === 'all') return true;
  if (!pkg) return false;
  if (filter === 'ai') return providesChat(pkg);
  const location = { readme: 'app.readme.actions', changelog: 'app.changelog.actions', compare: 'app.detail.actions' }[filter];
  return pkg.manifest.commands.some(c => c.location === location);
}

function Requirement({ notice, version }: { notice: MarketNotice; version?: boolean }) {
  const { t } = useTranslation();
  const { reason, requires, target, api, app } = notice;
  const detail = !version || ['unsupported', 'unsupported_api', 'unsupported_capability', 'unreviewed', 'incompatible'].includes(reason);
  return <div className="plugin-card-meta">
    <MarketReason reason={reason} version={version ? notice.version : undefined} />
    {detail && <small>{[target === 'windows-x86_64' ? 'Windows x64' : target, 'API v' + api,
      app && t('plugins.market_client', { range: app }), ...requires].filter(Boolean).join(' · ')}</small>}
  </div>;
}

function Card({ id, snapshot, library, open }: {
  id: string; snapshot: Snapshot; library: Library; open: (id: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const entry = entryOf(snapshot, id);
  const { offer, notice, plugin } = entry;
  const pkg = offer?.package;
  if (!pkg) return notice ? <article className="plugin-card" data-off aria-label={noticeName(notice, i18n.language)}>
    <PluginGlyph />
    <div className="plugin-identity"><strong>{noticeName(notice, i18n.language)}</strong>
      <small>{[notice.publisher, 'v' + notice.version].filter(Boolean).join(' · ')}</small></div>
    <Requirement notice={notice} />
  </article> : null;
  const m = pkg.manifest;
  const label = name(pkg, i18n.language);
  const failure = library.errorOf(id);
  const waiting = library.busy || library.transferring(id);
  const tags = [...new Set(m.commands.map(c => t(commandLabels(c).page)))];
  if (providesChat(pkg)) tags.push(t('plugins.group_ai'));
  if (m.requires.includes('ai.chat')) tags.push(t('plugins.needs_ai'));
  if (m.paid) tags.push(t('plugins.paid'));
  return <article className="plugin-card" aria-label={label}>
    <PluginGlyph icon={offer.icon} tone={offer.tone} />
    <div className="plugin-identity">
      <strong><button type="button" className="plugin-card-open" data-plugin={id} title={label} onClick={() => open(id)}>{label}</button>
        {snapshot.official.includes(id) && <Official />}</strong>
      <small>{[m.publisher, offer.action === 'update' && plugin ? `v${plugin.package.manifest.version} → v${m.version}` : 'v' + m.version].filter(Boolean).join(' · ')}</small>
    </div>
    <div className="plugin-card-action">
      {offer.action === 'installed' ? <span className="plugin-installed"><Check size={13} strokeWidth={2} aria-hidden />{t('plugins.installed')}</span>
        : offer.action === 'conflict' ? !notice && <span className="plugin-paused">{t('plugins.conflict')}</span>
        : <button type="button" className={btn} disabled={waiting} aria-label={t(`plugins.${offer.action}`) + ' · ' + label}
            onClick={() => library.inspect(offer)}>{t(`plugins.${offer.action}`)}</button>}
    </div>
    <p>{summaryOf(entry, i18n.language)}</p>
    <div className="plugin-card-tags">{tags.map(tag => <span className="status-tag" key={tag}>{tag}</span>)}</div>
    {failure ? <div className="plugin-card-meta"><PluginError {...failure} /></div>
      : library.ready(offer) ? <div className="plugin-card-meta">{t('plugins.download_ready')}</div>
      : notice && <Requirement notice={notice} version />}
  </article>;
}

/** Market plugins. `result` is the searched snapshot, which keeps every ID on the tab the core gave it. */
export function Discovery({ result, library, open, filter, setFilter }: {
  result: Snapshot; library: Library; open: (id: string) => void; filter: Filter; setFilter: (filter: Filter) => void;
}) {
  const { t } = useTranslation();
  const ids = result.shelves.discover;
  const matching = (value: Filter) => ids.filter(id => uses(entryOf(result, id).offer?.package, value));
  const labels = { all: t('plugins.filter_all'), readme: t('plugins.readme'), changelog: t('plugins.changelog'),
    compare: t('plugins.filter_compare'), ai: t('plugins.group_ai') };
  const visible = matching(filter);
  return <>
    <SegmentedControl<Filter> size="compact" ariaLabel={t('plugins.filter_label')} value={filter} onChange={setFilter}
      options={FILTERS.map(value => ({ value, label: <CountLabel label={labels[value]} count={matching(value).length} active={filter === value} /> }))} />
    {visible.length ? <div className="card-grid card-grid-wide">{visible.map(id =>
      <Card key={id} id={id} snapshot={result} library={library} open={open} />)}</div>
      : <div className="plugin-empty" role="status">{t('plugins.market_empty')}</div>}
  </>;
}

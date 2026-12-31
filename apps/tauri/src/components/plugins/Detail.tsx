import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronLeft, ChevronUp, RotateCcw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Installed, Package, Snapshot } from '../../services/api/plugins';
import { fieldKey } from '../../lib/pluginFields';
import { SavedNote, useSettingsForm } from './Editor';
import { entryOf, providesChat, type Entry } from './entry';
import { PluginGlyph } from './Glyph';
import { MarketReason } from './Market';
import { Official } from './Official';
import { PluginSwitch, UpdateButton, usePluginStatus } from './PluginRow';
import { commandLabels, Disclosure, name, serviceNames, summaryOf } from './shared';
import type { Library } from './useLibrary';

const ghost = 'btn-fluent btn-ghost btn-compact';

function Section({ title, note, children }: { title: string; note?: ReactNode; children: ReactNode }) {
  return <section className="plugin-section"><h3>{title}{note}</h3>{children}</section>;
}

/** Invented text only. The preview never comes from an app or from running the plugin. */
function Example({ id }: { id: string }) {
  const { t } = useTranslation();
  const points = id === 'dev.yezi.digest';
  if (!points && id !== 'dev.yezi.translate') return null;
  return <div className="plugin-example" role="img" aria-label={t('plugins.example')}>
    <div><small>{t('plugins.example_source')}</small><p>{t('plugins.example_text')}</p></div>
    <div><small>{t(points ? 'plugins.example_points' : 'plugins.example_translated')}</small>
      {points ? <ul><li>{t('plugins.example_point_1')}</li><li>{t('plugins.example_point_2')}</li><li>{t('plugins.example_point_3')}</li></ul>
        : <p>{t('plugins.example_text_translated')}</p>}</div>
  </div>;
}

/** Where to find the plugin's buttons, as one sentence. */
function usePlaces(pkg?: Package) {
  const { t } = useTranslation();
  const places = [...new Set(pkg?.manifest.commands.map(command => {
    const page = commandLabels(command).page.slice('plugins.'.length);
    return t(`plugins.where_${page}` as 'plugins.where_readme');
  }))];
  return places.length ? t('plugins.where_line', { places: places.join(t('plugins.where_and')) }) : '';
}

function useFacts(pkg: Package) {
  const { t, i18n } = useTranslation();
  const m = pkg.manifest;
  const { endpoint, network, services = [], content } = m.permissions;
  const separator = i18n.language.startsWith('en') ? ', ' : '、';
  const chat = m.requires.includes('ai.chat');
  const destinations = [
    chat && t('plugins.dest_ai'), endpoint && t('plugins.dest_endpoint'),
    ...services.map(({ service, host }) => t(m.forwarding ? 'plugins.dest_service_forward' : 'plugins.dest_service',
      { service: service.charAt(0).toUpperCase() + service.slice(1) + ' ' + host })),
    ...network, m.forwarding && !services.length && t('plugins.forward'),
  ].filter(Boolean) as string[];
  const fields = [...new Set(m.commands.flatMap(c => c.input?.kind === 'catalog.selection' ? c.input.fields : []))];
  const reads = [
    content.length > 0 && t('plugins.reads_current', { content: content.map(k => t(`plugins.${k}`)).join(separator) }),
    m.commands.some(c => c.input?.kind === 'catalog.selection') && [t('plugins.reads_apps'),
      [t('plugins.catalog_base'), ...fields.map(f => t(`plugins.${fieldKey(f)}`))].join(separator)].join(i18n.language.startsWith('en') ? ': ' : '：'),
    providesChat(pkg) && t('plugins.reads_chat'),
  ].filter(Boolean) as string[];
  return {
    destinations: destinations.length ? destinations : [t('plugins.dest_none')],
    cost: t(chat || endpoint ? 'plugins.cost_ai' : m.paid ? 'plugins.paid' : 'plugins.cost_none'),
    reads: reads.length ? reads : [t('plugins.none')],
  };
}

/** What the plugin can reach and what the user has already allowed. */
function Access({ entry, pkg, snapshot, library }: { entry: Entry; pkg: Package; snapshot: Snapshot; library: Library }) {
  const { t } = useTranslation();
  const { destinations, cost, reads } = useFacts(pkg);
  const { id, plugin } = entry;
  const publication = entry.offer && snapshot.market.publications[id];
  return <Section title={t('plugins.data_access')}>
    <dl className="plugin-sheet">
      <div><dt>{t('plugins.fact_destination')}</dt><dd>{destinations.map(row => <p key={row}>{row}</p>)}</dd></div>
      <div><dt>{t('plugins.fact_reads')}</dt><dd>{reads.map(row => <p key={row}>{row}</p>)}</dd></div>
      <div><dt>{t('plugins.fact_cost')}</dt><dd>{cost}</dd></div>
      {plugin && !plugin.purge_pending && pkg.manifest.commands.length > 0 && <div><dt>{t('plugins.fact_ask')}</dt>
        <dd>{plugin.grants.length ? plugin.grants.map((g, i) =>
          <p key={i}>{g.account} · {g.command} · {t(`plugins.${g.kind}`)} · {t(`plugins.${g.duration}`)}</p>) : t('plugins.no_grants')}</dd>
        {plugin.grants.length > 0 && <button className="btn-fluent btn-secondary btn-compact" disabled={library.busy}
          onClick={() => library.submit({ action: 'revoke', id })}>{t('plugins.revoke')}</button>}</div>}
      {publication && <div><dt>{t('plugins.market_review')} · v{entry.offer!.package.manifest.version}</dt>
        <dd><p>{publication.notes}</p>
          <p className="plugin-sheet-minor">{[publication.target === 'windows-x86_64' ? 'Windows x64' : publication.target,
            t('plugins.market_client', { range: publication.app })].join(' · ')}</p></dd></div>}
    </dl>
  </Section>;
}

function SettingsSection({ id, selected, snapshot, library }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library;
}) {
  const { t } = useTranslation();
  const form = useSettingsForm({ id, selected, snapshot, library });
  if (!form.rows) return null;
  return <Section title={t('plugins.settings')} note={<SavedNote shown={form.saved} />}>
    <div className="settings-section plugin-editor plugin-body">
      {form.feedback}
      <div className="settings-group">{form.rows}</div>
    </div>
    {form.inspection && <span className="plugin-note">{t('plugins.inspection')}</span>}
  </Section>;
}

/** The end of the page: package details, rollback and removal. A confirmation takes the place of the row. */
function PageEnd({ entry, pkg, snapshot, library, removed }: {
  entry: Entry; pkg: Package; snapshot: Snapshot; library: Library; removed: () => void;
}) {
  const { t } = useTranslation();
  const { id, builtin } = entry;
  const plugin = entry.plugin?.purge_pending ? undefined : entry.plugin;
  const { busy, submit } = library;
  const [expanded, expand] = useState(false);
  // A confirmation is only valid for the installation it was opened on.
  const [asked, ask] = useState<{ what: 'remove' | 'rollback'; generation: string }>();
  const [purge, setPurge] = useState(false);
  const rollbackError = snapshot.market.rollback[id];
  const confirm = asked && asked.generation === plugin?.generation
    && !(asked.what === 'rollback' && (rollbackError || !plugin.previous)) ? asked.what : undefined;
  const removal = t(builtin ? 'plugins.clear_data' : 'plugins.remove');
  if (plugin && confirm) return <Section title={confirm === 'rollback' ? t('plugins.rollback') : removal}>
    {confirm === 'rollback' ? <Disclosure pkg={plugin.previous!} /> : <div className="plugin-confirm">
      <span>{t(builtin ? 'plugins.clear_data_note' : 'plugins.remove_note')}</span>
      {!builtin && <label><input type="checkbox" checked={purge} disabled={busy} onChange={e => setPurge(e.target.checked)} />{t('plugins.purge')}</label>}
    </div>}
    <div className="plugin-actions">
      <button autoFocus className="btn-fluent btn-secondary" disabled={busy} onClick={() => ask(undefined)}>{t('common.cancel')}</button>
      <button className="btn-fluent btn-danger" disabled={busy} onClick={() => confirm === 'rollback'
        ? submit({ action: 'rollback', id }) : submit({ action: 'remove', id, purge: builtin || purge }, removed)}>
        {t(confirm === 'remove' && builtin ? 'plugins.confirm_clear' : 'plugins.confirm')}</button>
    </div>
  </Section>;
  const Chevron = expanded ? ChevronUp : ChevronDown;
  return <section className="plugin-end">
    {plugin && rollbackError && <span className="plugin-paused" role="status">
      {t(rollbackError === 'revoked' ? 'plugins.market_previous_revoked' : 'plugins.market_previous_unavailable')}</span>}
    <div className="plugin-end-row">
      <button type="button" className={ghost} aria-expanded={expanded} onClick={() => expand(!expanded)}>
        {t('plugins.plugin_details')}<Chevron aria-hidden /></button>
      {plugin && <span>
        {plugin.previous && !rollbackError && <button className={ghost} disabled={busy}
          onClick={() => ask({ what: 'rollback', generation: plugin.generation })}>
          <RotateCcw aria-hidden />{t('plugins.rollback')} · v{plugin.previous.manifest.version}</button>}
        <button className={ghost} disabled={busy} onClick={() => ask({ what: 'remove', generation: plugin.generation })}>
          <Trash2 aria-hidden />{removal}</button>
      </span>}
    </div>
    {expanded && <><Disclosure pkg={pkg} technical />
      {serviceNames(pkg) && <p className="plugin-note">{serviceNames(pkg)}</p>}</>}
  </section>;
}

export function PluginDetail({ id, snapshot, library, back, connect }: {
  id: string; snapshot: Snapshot; library: Library; back: () => void; connect: () => void;
}) {
  const { t, i18n } = useTranslation();
  const entry = entryOf(snapshot, id);
  const { plugin, offer, pkg, builtin, notice } = entry;
  const status = usePluginStatus({ entry, snapshot, library });
  const places = usePlaces(pkg);
  const backButton = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { backButton.current?.focus({ preventScroll: true }); }, [id]);
  if (!pkg) return null;
  const label = name(pkg, i18n.language);
  const official = snapshot.official.includes(id);
  const meta = [pkg.manifest.publisher, 'v' + pkg.manifest.version, !official && t(`plugins.${pkg.source}`)].filter(Boolean).join(' · ');
  const needsProvider = plugin?.enabled && plugin.provider_missing;
  const editable = plugin && !plugin.purge_pending;
  return <div className="plugin-detail">
    <button type="button" ref={backButton} className={`${ghost} plugin-back`} onClick={back}>
      <ChevronLeft aria-hidden />{t('plugins.title')}</button>
    <header className="plugin-detail-header" data-off={!!plugin && !plugin.enabled || undefined}>
      <PluginGlyph size="lg" icon={offer?.icon} tone={plugin?.tone ?? offer?.tone} />
      <div className="plugin-identity">
        <h2 title={label}>{label}</h2>
        <p>{official && <><Official /> · </>}{meta}</p>
      </div>
      <div className="plugin-detail-actions">
        <UpdateButton entry={entry} library={library} />
        {!plugin && !builtin && offer?.action === 'install' && <button className="btn-fluent btn-primary"
          disabled={library.busy || library.transferring(id)} onClick={() => library.inspect(offer)}>{t('plugins.install')}</button>}
        <PluginSwitch entry={entry} snapshot={snapshot} library={library} />
      </div>
    </header>
    <p className="plugin-lead">{summaryOf(entry, i18n.language)}</p>
    {(status || needsProvider) && <div className="plugin-banner">
      {status}{needsProvider && <button className="btn-fluent btn-secondary btn-compact" onClick={connect}>{t('plugins.connect')}</button>}</div>}
    {notice && plugin && <MarketReason reason={notice.reason} version={notice.version} />}
    {places && <div className="plugin-section"><Example id={id} /><p className="plugin-note">{places}</p></div>}
    {editable ? <SettingsSection key={`${id}:${plugin.package.digest}`} {...{ id, snapshot, library }} selected={plugin} />
      : builtin && pkg.manifest.settings.length > 0 && !plugin && <Section title={t('plugins.settings')}>
        <span className="plugin-note">{t('plugins.turn_on_hint')}</span></Section>}
    <Access {...{ entry, pkg, snapshot, library }} />
    <PageEnd key={id} {...{ entry, pkg, snapshot, library }} removed={() => { if (!builtin) back(); }} />
  </div>;
}

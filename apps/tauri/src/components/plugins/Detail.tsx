import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ChevronLeft, RotateCcw, Trash2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Installed, Package, Snapshot } from '../../services/api/plugins';
import { fieldKey } from '../../lib/pluginFields';
import { useSettingsForm } from './Editor';
import { entryOf, providesChat, type Entry } from './entry';
import { PluginGlyph } from './Glyph';
import { MarketReason } from './Market';
import { Official } from './Official';
import { PluginSwitch, UpdateButton, usePluginStatus } from './PluginRow';
import { commandLabels, Disclosure, name, serviceNames, summaryOf } from './shared';
import type { Library } from './useLibrary';

const ghost = 'btn-fluent btn-ghost btn-compact';

function Section({ title, children }: { title: string; children: ReactNode }) {
  return <section className="plugin-section"><h3>{title}</h3>{children}</section>;
}

/** Invented text only. The preview never comes from an app or from running the plugin. */
function Example({ id, tone }: { id: string; tone?: number }) {
  const { t } = useTranslation();
  const points = id === 'dev.yezi.digest';
  if (!points && id !== 'dev.yezi.translate') return null;
  return <div className="plugin-example" data-tone={tone} role="img" aria-label={t('plugins.example')}>
    <div><small>{t('plugins.example_source')}</small><p>{t('plugins.example_text')}</p></div>
    <div><small>{t(points ? 'plugins.example_points' : 'plugins.example_translated')}</small>
      {points ? <ul><li>{t('plugins.example_point_1')}</li><li>{t('plugins.example_point_2')}</li><li>{t('plugins.example_point_3')}</li></ul>
        : <p>{t('plugins.example_text_translated')}</p>}</div>
  </div>;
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

function Facts({ entry, pkg, snapshot }: { entry: Entry; pkg: Package; snapshot: Snapshot }) {
  const { t } = useTranslation();
  const [expanded, expand] = useState(false);
  const { destinations, cost, reads } = useFacts(pkg);
  const m = pkg.manifest;
  const publication = entry.offer && snapshot.market.publications[m.id];
  return <dl className="plugin-sheet">
    <div><dt>{t('plugins.fact_destination')}</dt>{destinations.map(row => <dd key={row}>{row}</dd>)}</div>
    <div><dt>{t('plugins.fact_cost')}</dt><dd>{cost}</dd></div>
    <div><dt>{t('plugins.fact_reads')}</dt>{reads.map(row => <dd key={row}>{row}</dd>)}</div>
    <div><dt>{t('plugins.publisher')}</dt><dd>{m.publisher || t('plugins.none')}</dd></div>
    <div><dt>{t('plugins.source')}</dt><dd>{t(`plugins.${pkg.source}`)}</dd></div>
    <div><dt>{t('plugins.fact_version')}</dt><dd>v{m.version}</dd></div>
    {publication && <div><dt>{t('plugins.market_review')} · v{entry.offer!.package.manifest.version}</dt>
      <dd>{publication.notes}</dd>
      <dd className="plugin-sheet-minor">{[publication.target === 'windows-x86_64' ? 'Windows x64' : publication.target,
        t('plugins.market_client', { range: publication.app })].join(' · ')}</dd></div>}
    <div>
      <button type="button" className={ghost} aria-expanded={expanded} onClick={() => expand(!expanded)}>{t('plugins.plugin_details')}</button>
      {expanded && <Disclosure pkg={pkg} technical />}
      {expanded && serviceNames(pkg) && <p className="plugin-sheet-minor">{serviceNames(pkg)}</p>}
    </div>
  </dl>;
}

function SettingsSection({ id, selected, snapshot, library, saved, onSaved }: {
  id: string; selected: Installed; snapshot: Snapshot; library: Library; saved: boolean; onSaved: () => void;
}) {
  const { t } = useTranslation();
  const form = useSettingsForm({ id, selected, snapshot, library, saved: onSaved });
  if (!form.rows) return null;
  return <Section title={t('plugins.settings')}>
    <div className="settings-section plugin-editor plugin-body">
      {form.feedback}
      <div className="settings-group">{form.rows}</div>
    </div>
    {form.inspection && <span className="plugin-note">{t('plugins.inspection')}</span>}
    <div className="plugin-actions">
      <button className="btn-fluent btn-primary" disabled={!form.canSave} onClick={form.save}>{t('common.save')}</button>
      {saved && !form.dirty && <span className="plugin-note" role="status">{t('plugins.saved')}</span>}
    </div>
  </Section>;
}

type Confirm = 'remove' | 'rollback';

/** Rollback, saved access and removal. Built-in plugins are cleared because their package stays with the app. */
function Manage({ entry, plugin, snapshot, library, removed }: {
  entry: Entry; plugin: Installed; snapshot: Snapshot; library: Library; removed: () => void;
}) {
  const { t } = useTranslation();
  const { id, builtin } = entry;
  const { busy, submit } = library;
  const [confirm, ask] = useState<Confirm>();
  const [purge, setPurge] = useState(false);
  const rollbackError = snapshot.market.rollback[id];
  const active = confirm === 'rollback' && (rollbackError || !plugin.previous) ? undefined : confirm;
  const removal = t(builtin ? 'plugins.clear_data' : 'plugins.remove');
  if (active) return <Section title={active === 'rollback' ? t('plugins.rollback') : removal}>
    {active === 'rollback' ? <Disclosure pkg={plugin.previous!} /> : <div className="plugin-confirm">
      <span>{t(builtin ? 'plugins.clear_data_note' : 'plugins.remove_note')}</span>
      {!builtin && <label><input type="checkbox" checked={purge} disabled={busy} onChange={e => setPurge(e.target.checked)} />{t('plugins.purge')}</label>}
    </div>}
    <div className="plugin-actions">
      <button autoFocus className="btn-fluent btn-secondary" disabled={busy} onClick={() => ask(undefined)}>{t('common.cancel')}</button>
      <button className="btn-fluent btn-danger" disabled={busy} onClick={() => active === 'rollback'
        ? submit({ action: 'rollback', id }) : submit({ action: 'remove', id, purge: builtin || purge }, removed)}>
        {t(active === 'remove' && builtin ? 'plugins.confirm_clear' : 'plugins.confirm')}</button>
    </div>
  </Section>;
  return <Section title={t('plugins.manage')}>
    {plugin.package.manifest.commands.length > 0 && <div className="settings-section"><div className="settings-group">
      <div className="settings-row">
        <div className="settings-row-info"><span className="settings-row-title">{t('plugins.access')}</span>
          <span className="settings-row-note">{plugin.grants.length ? <span>{plugin.grants.map((g, i) =>
            <span className="plugin-grant" key={i}>{g.account} · {g.command} · {t(`plugins.${g.kind}`)} · {t(`plugins.${g.duration}`)}</span>)}</span>
            : t('plugins.no_grants')}</span></div>
        {plugin.grants.length > 0 && <div className="settings-row-controls"><button className="btn-fluent btn-secondary btn-compact"
          disabled={busy} onClick={() => submit({ action: 'revoke', id })}>{t('plugins.revoke')}</button></div>}
      </div>
    </div></div>}
    {rollbackError && <span className="plugin-paused" role="status">
      {t(rollbackError === 'revoked' ? 'plugins.market_previous_revoked' : 'plugins.market_previous_unavailable')}</span>}
    <div className="plugin-actions">
      {plugin.previous && !rollbackError && <button className={ghost} disabled={busy} onClick={() => ask('rollback')}>
        <RotateCcw aria-hidden />{t('plugins.rollback')} · v{plugin.previous.manifest.version}</button>}
      <button className={ghost} disabled={busy} onClick={() => ask('remove')}><Trash2 aria-hidden />{removal}</button>
    </div>
  </Section>;
}

export function PluginDetail({ id, snapshot, library, back, connect }: {
  id: string; snapshot: Snapshot; library: Library; back: () => void; connect: () => void;
}) {
  const { t, i18n } = useTranslation();
  const entry = entryOf(snapshot, id);
  const { plugin, offer, pkg, builtin, notice } = entry;
  const status = usePluginStatus({ entry, snapshot, library });
  const [saved, setSaved] = useState('');
  const backButton = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { backButton.current?.focus({ preventScroll: true }); }, [id]);
  if (!pkg) return null;
  const label = name(pkg, i18n.language);
  const tone = plugin?.tone ?? offer?.tone;
  const needsProvider = plugin?.enabled && plugin.provider_missing;
  const editable = plugin && !plugin.purge_pending;
  return <div className="plugin-detail">
    <button type="button" ref={backButton} className={`${ghost} plugin-back`} onClick={back}>
      <ChevronLeft aria-hidden />{t('plugins.title')}</button>
    <header className="plugin-detail-header">
      <PluginGlyph size="lg" icon={offer?.icon} tone={tone} />
      <div className="plugin-identity">
        <h2 title={label}>{label}{snapshot.official.includes(id) && <Official />}</h2>
        <p>{summaryOf(entry, i18n.language)}</p>
      </div>
      <div className="plugin-detail-actions">
        <UpdateButton entry={entry} library={library} />
        {!plugin && !builtin && offer?.action === 'install' && <button className="btn-fluent btn-primary"
          disabled={library.busy || library.transferring(id)} onClick={() => library.inspect(offer)}>{t('plugins.install')}</button>}
        {(plugin || builtin) && <span className="plugin-note">{t(plugin?.enabled ? 'plugins.state_on' : 'plugins.state_off')}</span>}
        <PluginSwitch entry={entry} snapshot={snapshot} library={library} />
      </div>
    </header>
    {(status || needsProvider) && <div className="plugin-banner">
      {status}{needsProvider && <button className="btn-fluent btn-secondary btn-compact" onClick={connect}>{t('plugins.connect')}</button>}</div>}
    {notice && plugin && <MarketReason reason={notice.reason} version={notice.version} />}
    <div className="plugin-columns">
      <div className="plugin-main">
        <Example id={id} tone={tone} />
        {pkg.manifest.commands.length > 0 && <Section title={t('plugins.where')}>
          <div className="settings-section"><div className="settings-group">{pkg.manifest.commands.map(command => {
            const { page } = commandLabels(command);
            return <div className="settings-row" key={command.id}><div className="settings-row-info">
              <span className="settings-row-title">{i18n.language.startsWith('en') && command.title_en || command.title}</span>
            </div><span className="plugin-note">{t(`plugins.where_${page.slice('plugins.'.length)}` as 'plugins.where_readme')}</span></div>;
          })}</div></div>
        </Section>}
        {editable ? <SettingsSection key={plugin.generation} {...{ id, snapshot, library }} selected={plugin}
          saved={saved === id} onSaved={() => setSaved(id)} />
          : builtin && pkg.manifest.settings.length > 0 && !plugin && <Section title={t('plugins.settings')}>
            <span className="plugin-note">{t('plugins.turn_on_hint')}</span></Section>}
        {editable && <Manage key={plugin.generation + ':manage'} {...{ entry, plugin, snapshot, library }}
          removed={() => { setSaved(''); if (!builtin) back(); }} />}
      </div>
      <aside><Facts entry={entry} pkg={pkg} snapshot={snapshot} /></aside>
    </div>
  </div>;
}

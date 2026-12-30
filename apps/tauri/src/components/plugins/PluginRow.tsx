import { Settings2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Snapshot } from '../../services/api/plugins';
import { SettingsIconButton } from '../SettingsRow';
import { ToggleSwitch } from '../ToggleSwitch';
import { PluginGlyph } from './Glyph';
import { MarketReason } from './Market';
import { entryOf, type Entry } from './entry';
import { commandLabels, name, noticeName, Paused, PluginError, summaryOf } from './shared';
import type { Library } from './useLibrary';

const btn = 'btn-fluent btn-secondary btn-compact';

/** The switch, or what has to happen before the plugin can be switched on again. */
export function PluginSwitch({ entry, snapshot, library }: { entry: Entry; snapshot: Snapshot; library: Library }) {
  const { t, i18n } = useTranslation();
  const { id, plugin, offer, builtin, pkg } = entry;
  const { busy, submit } = library;
  if (!pkg) return null;
  if (plugin?.purge_pending) return <button className={btn} disabled={busy}
    onClick={() => submit({ action: 'remove', id, purge: true })}>{t('plugins.retry_purge')}</button>;
  if (snapshot.market.installed[id]?.blocked) return null;
  if (plugin?.paused) return <button className={btn} disabled={busy}
    onClick={() => submit({ action: 'enable', id, enabled: true })}>{t('plugins.resume')}</button>;
  if (!plugin && !(builtin && offer?.action === 'install')) return null;
  return <ToggleSwitch label={name(pkg, i18n.language)} checked={!!plugin?.enabled} disabled={busy}
    onChange={enabled => submit({ action: 'enable', id, enabled })} />;
}

export function usePluginStatus({ entry, snapshot, library }: { entry: Entry; snapshot: Snapshot; library: Library }) {
  const { t } = useTranslation();
  const { id, plugin, offer, notice } = entry;
  const failure = library.errorOf(id);
  const restriction = snapshot.market.installed[id];
  if (failure) return <PluginError {...failure} />;
  if (restriction) return <MarketReason reason={restriction.reason} />;
  if (plugin?.paused) return <Paused reason={plugin.paused} />;
  if (plugin?.enabled && plugin.needs_configuration?.length) return <span className="plugin-paused">{t('plugins.needs_setup')}</span>;
  if (plugin?.enabled && plugin.provider_missing) return <span className="plugin-paused">{t('plugins.provider_missing')}</span>;
  if (library.ready(offer)) return <span>{t('plugins.download_ready')}</span>;
  if (notice && !plugin) return <MarketReason reason={notice.reason} />;
  if (offer?.action === 'conflict') return <span className="plugin-paused">{t('plugins.conflict')}</span>;
  return null;
}

export function UpdateButton({ entry, library }: { entry: Entry; library: Library }) {
  const { t, i18n } = useTranslation();
  const { offer, plugin, id } = entry;
  if (!offer || offer.action !== 'update' || !plugin) return null;
  return <button className={btn} disabled={library.busy || library.transferring(id)}
    aria-label={t('plugins.update') + ' · ' + name(offer.package, i18n.language)}
    onClick={() => library.inspect(offer)}>{t('plugins.update')}</button>;
}

export function PluginRow({ id, snapshot, library, open, connect }: {
  id: string; snapshot: Snapshot; library: Library; open: (id: string) => void; connect?: () => void;
}) {
  const { t, i18n } = useTranslation();
  const entry = entryOf(snapshot, id);
  const { plugin, offer, notice, pkg, builtin } = entry;
  const label = pkg ? name(pkg, i18n.language) : notice ? noticeName(notice, i18n.language) : id;
  const status = usePluginStatus({ entry, snapshot, library });
  const version = offer?.action === 'update' && plugin
    ? `v${plugin.package.manifest.version} → v${offer.package.manifest.version}` : '';
  const places = pkg && [...new Set(pkg.manifest.commands.map(c => t(commandLabels(c).page)))].join(i18n.language.startsWith('en') ? ', ' : '、');
  const line = version || (builtin ? summaryOf(entry, i18n.language)
    : pkg && [pkg.manifest.publisher, 'v' + pkg.manifest.version, places || t(`plugins.${pkg.source}`)].filter(Boolean).join(' · '));
  return <div className="plugin-row" data-off={!plugin?.enabled || undefined}>
    <button type="button" className="plugin-row-open" data-plugin={id} disabled={!pkg}
      aria-label={t('plugins.open_detail', { name: label })} onClick={() => open(id)}>
      <PluginGlyph icon={offer?.icon} tone={plugin?.tone ?? offer?.tone} />
      <span className="plugin-identity">
        <strong title={label}>{label}</strong>
        {!status && line && <small title={line}>{line}</small>}
      </span>
    </button>
    {status && <div className="plugin-row-status">{status}</div>}
    {plugin?.settings['ai.default'] === 'true' && <span className="status-tag">{t('plugins.default_tag')}</span>}
    {connect && plugin?.enabled && plugin.provider_missing && !plugin.needs_configuration?.length &&
      <button className={btn} onClick={connect}>{t('plugins.connect')}</button>}
    <UpdateButton entry={entry} library={library} />
    {plugin && !plugin.purge_pending && <SettingsIconButton label={t('plugins.settings') + ' · ' + label}
      onClick={() => open(id)}><Settings2 aria-hidden /></SettingsIconButton>}
    <PluginSwitch entry={entry} snapshot={snapshot} library={library} />
  </div>;
}

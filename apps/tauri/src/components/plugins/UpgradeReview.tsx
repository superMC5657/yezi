import { useTranslation } from 'react-i18next';
import { fieldKey } from '../../lib/pluginFields';
import type { Change, Package, Preview } from '../../services/api/plugins';
import { commandLabels, Disclosure, name, serviceNames, title, TrustNotice } from './shared';

export function InstallReview({ preview }: { preview: Preview }) {
  const { t, i18n } = useTranslation();
  const { current, package: pkg, changes = [] } = preview;
  const warnFirst = !!current || pkg.source === 'market';
  const separator = i18n.language.startsWith('en') ? ', ' : '、';
  function describe(p: Package, change: Change) {
    const m = p.manifest;
    const none = t('plugins.none');
    switch (change) {
      case 'source': return t(`plugins.${p.source}`);
      case 'api': return 'v' + m.api;
      case 'chat': return m.provides?.includes('ai.chat') ? t('plugins.chat_provider')
        : m.requires.includes('ai.chat') ? t('plugins.chat_transfer') : none;
      case 'commands': return m.commands.map(c => {
        const { page, result } = commandLabels(c);
        return t(page) + ' · ' + t(result);
      }).join(separator);
      case 'content': return m.permissions.content.map(k => t(`plugins.${k}`)).join(separator) || none;
      case 'selection_range':
      case 'selection_fields': return m.commands.flatMap(c => {
        if (c.input?.kind !== 'catalog.selection') return [];
        const { min, max, fields } = c.input;
        const value = change === 'selection_range' ? min === max ? String(min) : `${min}–${max}`
          : fields.map(f => t(`plugins.${fieldKey(f)}`)).join(separator) || t('plugins.catalog_base');
        return m.commands.length === 1 ? value : title(c, i18n.language) + ' · ' + value;
      }).join(' / ') || none;
      case 'network': return serviceNames(p) || none;
      case 'forwarding': return m.forwarding ? t('plugins.forward') : none;
      case 'paid': return m.paid ? t('plugins.paid') : none;
      case 'purpose': return i18n.language.startsWith('en') && m.purpose_en || m.purpose || none;
      case 'settings': return m.settings.map(s => title(s, i18n.language)).join(separator) || none;
    }
  }
  return <>
    {current && <section className="plugin-changes" aria-label={t('plugins.permission_change')}>
      <div className="plugin-package-label">
        <strong>{name(pkg, i18n.language)}</strong>
        <span>v{current.package.manifest.version} → v{pkg.manifest.version}</span>
      </div>
      {!!changes.length && <dl className="plugin-facts">
        {changes.map(key => <div key={key} className="plugin-change">
          <dt>{t(`plugins.change_${key}`)}</dt>
          <dd><span>{describe(current.package, key)} → </span>{describe(pkg, key)}</dd>
        </div>)}
      </dl>}
      <span className="plugin-note">{t('plugins.grant_again')}</span>
    </section>}
    {warnFirst && <TrustNotice />}
    {current && <strong>{t('plugins.selected')}</strong>}
    <Disclosure pkg={pkg} settings={preview.settings} />
    {!current && pkg.source === 'market' && <span className="plugin-note">{t('plugins.market_no_grant')}</span>}
    {!warnFirst && <TrustNotice />}
    {current && <><strong>{t('plugins.current')}</strong>
      <Disclosure pkg={current.package} settings={current.settings} /></>}
  </>;
}

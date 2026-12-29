import { BadgeCheck, Check, ChevronRight, Download, Languages, List, Package, RefreshCw, Plug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { Offer } from '../../services/api/plugins';
import { name } from './shared';

export function PluginGlyph({ icon = 'package', hero = false }: { icon?: Offer['icon']; hero?: boolean }) {
  const Glyph = { languages: Languages, list: List, package: Package }[icon] || Package;
  return <span className={'plugin-glyph' + (hero ? ' plugin-hero' : '')}>
    <Glyph size={hero ? 23 : 19} strokeWidth={1.6} aria-hidden />
  </span>;
}

export function Discovery({ offers, busy, preview, manage }: {
  offers: Offer[]; busy: boolean; preview: (id: string) => void; manage: (id: string) => void;
}) {
  const { t, i18n } = useTranslation();
  return <div className="plugin-discovery">
    {offers.map(offer => {
      const { package: pkg, action } = offer;
      const m = pkg.manifest;
      const title = name(pkg, i18n.language);
      const summary = i18n.language.startsWith('en') && offer.summary_en || offer.summary;
      const services = m.permissions.services?.map(s => s.service.charAt(0).toUpperCase() + s.service.slice(1)).join(', ');
      const notes = [
        services && t('plugins.uses_service', { service: services }), ...m.permissions.network,
        m.forwarding && m.paid ? t('plugins.cost_notice') : m.forwarding ? t('plugins.forward') : m.paid ? t('plugins.paid') : '',
      ].filter(Boolean);
      return <article className="plugin-offer" key={m.id} aria-label={title}>
        <div className="plugin-offer-main">
          <PluginGlyph icon={offer.icon} hero />
          <div className="plugin-offer-info">
            <div className="plugin-offer-title">
              <strong title={title}>{title}</strong>
              {pkg.source === 'bundled' && <span className="plugin-official">
                <BadgeCheck size={14} strokeWidth={1.7} aria-hidden />{t('plugins.official')}</span>}
              <span className="plugin-version">v{m.version}</span>
            </div>
            <p>{summary}</p>
          </div>
          {action === 'installed' ?
            <button type="button" className="btn-fluent btn-ghost plugin-offer-action" disabled={busy}
              aria-label={t('plugins.manage') + ' · ' + title} onClick={() => manage(m.id)}>
              <Check aria-hidden />{t('plugins.installed')}<ChevronRight aria-hidden />
            </button>
            : action === 'conflict' ? <span className="plugin-paused">{t('plugins.conflict')}</span>
              : <button type="button" className="btn-fluent btn-secondary plugin-offer-action"
                disabled={busy} aria-label={t(`plugins.${action}`) + ' · ' + title} onClick={() => preview(m.id)}>
                {action === 'install' ? <Download aria-hidden /> : <RefreshCw aria-hidden />}{t(`plugins.${action}`)}
              </button>}
        </div>
        {!!notes.length && <div className="plugin-offer-note"><Plug size={14} strokeWidth={1.6} aria-hidden />
          {notes.join('  ·  ')}</div>}
      </article>;
    })}
  </div>;
}

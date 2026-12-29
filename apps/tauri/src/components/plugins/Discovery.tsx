import { BadgeCheck, Check, ChevronRight, Download, Languages, List, Package, RefreshCw, Plug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { MarketReason } from './Market';
import type { MarketNotice, Offer, Snapshot } from '../../services/api/plugins';
import { name } from './shared';

export function PluginGlyph({ icon = 'package', hero = false }: { icon?: Offer['icon']; hero?: boolean }) {
  const Glyph = { languages: Languages, list: List, package: Package }[icon] || Package;
  return <span className={'plugin-glyph' + (hero ? ' plugin-hero' : '')}>
    <Glyph size={hero ? 23 : 19} strokeWidth={1.6} aria-hidden />
  </span>;
}

function Compatibility({ publisher, api, target, app }: {
  publisher?: string; api: number; target?: string | null; app?: string | null;
}) {
  const { t } = useTranslation();
  return <div className="plugin-release-info">
    {[publisher, target === 'windows-x86_64' ? 'Windows x64' : target,
      'API v' + api, app && t('plugins.market_client', { range: app })].filter(Boolean).join(' · ')}
  </div>;
}

function Requirement({ notice, alternate }: { notice: MarketNotice; alternate?: boolean }) {
  const { reason, version, requires } = notice;
  const detail = !alternate || ['unsupported', 'unsupported_api', 'unsupported_capability', 'unreviewed', 'incompatible'].includes(reason);
  return <div>
    <MarketReason reason={reason} version={alternate ? version : undefined} />
    {detail && <Compatibility {...notice} publisher={alternate ? undefined : notice.publisher} />}
    {detail && requires.length > 0 && <div className="plugin-release-info">{requires.join(' · ')}</div>}
  </div>;
}

export function Discovery({ offers, busy, preview, manage, snapshot, updates }: {
  snapshot: Snapshot; updates: boolean;
  offers: Offer[]; busy: boolean; preview: (offer: Offer) => void; manage: (id: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const { market } = snapshot;
  const ids = new Set(offers.map(o => o.package.manifest.id));
  const unavailable = updates ? [] : Object.entries(market.notices).filter(([id]) => !ids.has(id));
  return <div className="plugin-discovery">
    {offers.map(offer => {
      const { package: pkg, action } = offer;
      const m = pkg.manifest;
      const publication = market.publications[m.id];
      const warning = market.notices[m.id];
      const official = pkg.source === 'bundled' || publication?.official;
      const old = snapshot.plugins[m.id]?.package.manifest.version;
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
              {official && <span className="plugin-official">
                <BadgeCheck size={14} strokeWidth={1.7} aria-hidden />{t('plugins.official')}</span>}
              <span className="plugin-version">{action === 'update' && old && <>v{old} → </>}v{m.version}</span>
            </div>
            <p>{summary}</p>
            {publication && <Compatibility {...publication} api={m.api} publisher={m.publisher} />}
          </div>
          {action === 'installed' ?
            <button type="button" className="btn-fluent btn-ghost plugin-offer-action" disabled={busy}
              aria-label={t('plugins.manage') + ' · ' + title} onClick={() => manage(m.id)}>
              <Check aria-hidden />{t('plugins.installed')}<ChevronRight aria-hidden />
            </button>
            : action === 'conflict' ? !warning && <span className="plugin-paused">{t('plugins.conflict')}</span>
              : <button type="button" className="btn-fluent btn-secondary plugin-offer-action"
                disabled={busy} aria-label={t(`plugins.${action}`) + ' · ' + title} onClick={() => preview(offer)}>
                {action === 'install' ? <Download aria-hidden /> : <RefreshCw aria-hidden />}{t(`plugins.${action}`)}
              </button>}
        </div>
        {publication && <div className="plugin-offer-note">
          <span>{t('plugins.market_review')}</span><span>{publication.notes}</span>
        </div>}
        {warning && <Requirement notice={warning} alternate />}
        {!!notes.length && <div className="plugin-offer-note"><Plug size={14} strokeWidth={1.6} aria-hidden />
          <span>{notes.join('  ·  ')}</span>
          {!publication && <span className="plugin-release-meta">{m.publisher} · API v{m.api}</span>}</div>}
      </article>;
    })}
    {unavailable.map(([id, blocked]) => {
      const label = (i18n.language.startsWith('en') && blocked.name_en) || blocked.name;
      return <article className="plugin-offer plugin-unavailable" key={id} aria-label={label}>
        <div className="plugin-offer-main">
          <PluginGlyph hero />
          <div className="plugin-offer-info">
            <div className="plugin-offer-title"><strong>{label}</strong><span className="plugin-version">v{blocked.version}</span></div>
            <Requirement notice={blocked} />
          </div>
        </div>
      </article>;
    })}
  </div>;
}

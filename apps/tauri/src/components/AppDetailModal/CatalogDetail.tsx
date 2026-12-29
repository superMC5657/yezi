import { Box } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CatalogDetail } from '../../services/api/plugins';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';

// Keep this child local. Opening the regular detail route refreshes the repo and records a visit.
export function LocalCatalogDetail({ item, back }: { item: CatalogDetail; back: () => void }) {
  const { t, i18n } = useTranslation();
  const unknown = t('plugins.no_data');
  return <ModalShell layer="top" size="md" ariaLabel={item.name} onClose={back}>
    <ModalHeader title={item.name} subtitle={item.id}
      icon={<span className="plugin-glyph plugin-hero"><Box size={22} strokeWidth={1.5} aria-hidden /></span>}
      closeLabel={t('plugins.close')} onClose={back} />
    <div className="modal-body plugin-body">
      <p className="plugin-purpose">{i18n.language.startsWith('en') && item.description_en || item.description}</p>
      <div className="plugin-disclosure"><dl className="plugin-facts">
        <dt>{t('plugins.license')}</dt><dd>{item.license ?? unknown}</dd>
        <dt>{t('plugins.latest_version')}</dt><dd>{item.latest_version ?? unknown}</dd>
        <dt>{t('plugins.platforms')}</dt><dd>{item.platforms?.join(', ') ?? unknown}</dd>
        <dt>{t('plugins.catalog_release')}</dt><dd>{item.release_repo}</dd>
      </dl></div>
      <small className="plugin-note">{t('plugins.catalog_local')}</small>
    </div>
    <div className="modal-footer"><div className="modal-footer-actions">
      <button className="btn-fluent btn-primary" onClick={back}>{t('plugins.catalog_return')}</button>
    </div></div>
  </ModalShell>;
}

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { InstallReview } from './UpgradeReview';
import { PluginError } from './shared';
import type { Library } from './useLibrary';

/** Confirms a ZIP, a market version or an update of any source before its code is trusted. */
export function ReviewDialog({ library }: { library: Library }) {
  return library.review ? <Review key={library.review.preview.token} library={library} review={library.review} /> : null;
}

function Review({ library, review }: { library: Library; review: NonNullable<Library['review']> }) {
  const { t } = useTranslation();
  const [enable, setEnable] = useState(false);
  const { preview, request } = review;
  const { busy, job, dismiss, snapshot } = library;
  const withdrawn = !!request && !busy && !snapshot?.market.reviews.includes(request);
  const heading = t(preview.current ? 'plugins.review_update' : 'plugins.install_title');
  return <ModalShell layer="top" size="md" fillHeight={!!preview.current} onClose={busy ? () => {} : dismiss} ariaLabel={heading}>
    <ModalHeader title={heading} closeLabel={t('plugins.close')} onClose={dismiss} closeDisabled={busy} />
    <div className="modal-body plugin-body" aria-busy={busy}>
      {job.error && <PluginError error={job.error} market={job.market} />}
      <InstallReview preview={preview} />
    </div>
    <div className="modal-footer plugin-confirm-footer">
      {withdrawn ? <>
        <span className="plugin-note modal-footer-start" role="status">{t('plugins.expired')}</span>
        <button className="btn-fluent btn-secondary" onClick={dismiss}>{t('plugins.back')}</button>
      </> : <>
        {!preview.current && <label className="modal-footer-start">
          <input type="checkbox" checked={enable} disabled={busy}
            onChange={e => setEnable(e.target.checked)} />{t('plugins.enable_install')}</label>}
        <div className="modal-footer-actions">
          {!busy && <button className="btn-fluent btn-secondary" onClick={dismiss}>{t('common.cancel')}</button>}
          <button className="btn-fluent btn-primary" disabled={busy}
            onClick={() => library.submit({ action: 'install', token: preview.token, enable })}>
            {t(preview.current ? 'plugins.trust_update' : 'plugins.trust')}</button>
        </div>
      </>}
    </div>
  </ModalShell>;
}

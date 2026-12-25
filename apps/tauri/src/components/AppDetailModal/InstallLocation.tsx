import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { FolderOpen } from 'lucide-react';
import { tauriApi } from '../../services/api';
import type { InstallDirPreview, InstallPlacement, ReleaseAsset } from '../../types';
import { InlineNotice } from '../InlineNotice';
import { ModalHeader } from '../ModalHeader';
import { ModalShell } from '../ModalShell';
import { SettingsIconButton } from '../SettingsRow';

interface Props {
  appId: string;
  asset: Pick<ReleaseAsset, 'name' | 'kind' | 'os'>;
  close: () => void;
  /** `dir` 只在这一次改过目录时给出，否则由后端取设置里的目录。 */
  install: (dir: string | undefined, placement: InstallPlacement | undefined, expectedInstallDir: string) => void;
}

/** 一种放法当前会落到哪里。 */
interface Destination {
  /** 这一次改选的目录 */
  chosen?: string;
  /** 后端算出的最终目录 */
  target?: InstallDirPreview | null;
  error?: string;
}

const PLACEMENTS: readonly InstallPlacement[] = ['portable', 'shared'];

export function InstallLocation({ appId, asset: { name, kind, os }, close, install }: Props) {
  const titleId = useId();
  const { t } = useTranslation();
  const [placement, setPlacement] = useState<InstallPlacement>('portable');
  const [places, setPlaces] = useState<Record<InstallPlacement, Destination>>({ portable: {}, shared: {} });
  const [choosing, setChoosing] = useState(false);
  const revisions = useRef<Record<InstallPlacement, number>>({ portable: 0, shared: 0 });

  const preview = useCallback(async (option: InstallPlacement, chosen?: string) => {
    const revision = ++revisions.current[option];
    // 只采纳最近一次预览的结果
    const apply = (place: Destination) => {
      if (revision === revisions.current[option]) setPlaces((prev) => ({ ...prev, [option]: place }));
    };
    apply({ chosen });
    try {
      apply({ chosen, target: await tauriApi.previewInstallDir(appId, option, chosen, { name, kind, os }) });
    } catch (e) {
      apply({ chosen, error: e instanceof Error ? e.message : String(e) });
    }
  }, [appId, name, kind, os]);

  useEffect(() => {
    const current = revisions.current;
    PLACEMENTS.forEach((option) => void preview(option));
    return () => PLACEMENTS.forEach((option) => { current[option] += 1; });
  }, [preview]);

  const changeDir = async (option: InstallPlacement) => {
    if (choosing) return;
    setPlacement(option);
    setChoosing(true);
    try {
      const dir = await tauriApi.selectFolder();
      if (dir) void preview(option, dir);
    } catch (e) {
      setPlaces((prev) => ({ ...prev, [option]: { ...prev[option], error: String(e) } }));
    } finally {
      setChoosing(false);
    }
  };

  const { chosen, error, target } = places[placement];
  const bundle = places.shared.target === null;
  const showShared = !bundle && (os !== 'macos' || !!(places.shared.target || places.shared.error || places.shared.chosen));
  return <ModalShell size="sm" layer="confirm" onClose={close} ariaLabelledBy={titleId}>
    <ModalHeader titleId={titleId} title={t('uninstall_review.options')}
      closeLabel={t('install_confirm.close')} onClose={close} />
    <div className="modal-body">
      <div className="install-location-options" role="radiogroup" aria-labelledby={titleId}>
        {PLACEMENTS.map((option) => {
          if (option === 'shared' && !showShared) return null;
          const { chosen: dir, target } = places[option];
          return <div key={option} className="install-location-option">
            <label title={target?.path ?? dir}>
              <input type="radio" name={titleId} disabled={choosing} checked={placement === option}
                onChange={() => setPlacement(option)} />
              <span className="install-location-title">{t(bundle ? 'uninstall_review.app_folder' : `uninstall_review.${option}`)}</span>
              <span className="install-location-path"><bdi dir="ltr">{target?.short ?? dir}</bdi></span>
            </label>
            <SettingsIconButton label={t(bundle ? 'settings.select_app_dir' : `settings.select_${option}_dir`)} disabled={choosing}
              onClick={() => void changeDir(option)}>
              <FolderOpen strokeWidth={1.5} />
            </SettingsIconButton>
          </div>;
        })}
      </div>
      {error && <InlineNotice role="alert" tone="error">{error}</InlineNotice>}
    </div>
    <div className="modal-footer">
      <button type="button" className="btn-fluent btn-secondary" onClick={close}>{t('install_confirm.cancel')}</button>
      <button type="button" className="btn-fluent btn-primary" disabled={choosing || !target || !!error}
        onClick={() => target && install(chosen, placement === 'shared' ? placement : undefined, target.path)}>
        {t('uninstall_review.confirm_install')}
      </button>
    </div>
  </ModalShell>;
}

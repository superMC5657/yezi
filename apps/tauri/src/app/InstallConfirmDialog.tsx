import React, { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { ModalShell } from '../components/ModalShell';
import { ModalHeader } from '../components/ModalHeader';

interface InstallConfirmDialogProps {
  intro: string;
  appName: string;
  repoLine: string;
  source: string;
  assetFileName?: string;
  sha256?: string | null;
  onCancel: () => void;
  onConfirm: () => void;
}

/** 安装确认弹窗：展示来源、仓库与校验信息并要求显式确认。 */
export const InstallConfirmDialog: React.FC<InstallConfirmDialogProps> = ({
  intro,
  appName,
  repoLine,
  source,
  assetFileName,
  sha256,
  onCancel,
  onConfirm,
}) => {
  const { t } = useTranslation();
  const titleId = useId();

  // 置顶于详情弹窗之上：Esc 只取消本层，详情弹窗仍留在底下。
  return (
    <ModalShell
      layer="confirm"
      size="sm"
      onClose={onCancel}
      ariaLabelledBy={titleId}
    >
      <ModalHeader
        titleId={titleId}
        title={t('install_confirm.title')}
        onClose={onCancel}
        closeLabel={t('install_confirm.close')}
      />
      <div className="modal-body">
        <p className="modal-lead">{intro}</p>
        <dl className="modal-kv">
          <dt>{t('install_confirm.app_label')}</dt>
          <dd>{appName}</dd>
          <dt>{t('install_confirm.repo_label')}</dt>
          <dd>{repoLine}</dd>
          <dt>{t('install_confirm.source_label')}</dt>
          <dd>{source}</dd>
          {assetFileName && (
            <>
              <dt>{t('install_confirm.asset_label')}</dt>
              <dd className="text-mono"><bdi>{assetFileName}</bdi></dd>
            </>
          )}
          {sha256 && (
            <>
              <dt>{t('install_confirm.sha256_label')}</dt>
              <dd className="text-mono">{sha256}</dd>
            </>
          )}
        </dl>
      </div>
      <div className="modal-footer">
        <button type="button" className="btn-fluent btn-secondary" onClick={onCancel}>
          {t('install_confirm.cancel')}
        </button>
        <button type="button" className="btn-fluent btn-primary" onClick={onConfirm}>
          {t('install_confirm.confirm')}
        </button>
      </div>
    </ModalShell>
  );
};

import '../styles/components-share-badge.css';
import React, { useEffect, useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../i18n';
import { ModalShell, type ModalLayer } from './ModalShell';
import { ModalHeader } from './ModalHeader';
import { SegmentedControl } from './SegmentedControl';
import { CopyIcon } from './CopyIcon';
import { InlineNotice } from './InlineNotice';
import { useCopy } from './useCopy';
import { resolveCachedAssetUri } from '../services/assetCache';
import { isRealTauriRuntime } from '../services/tauriRuntime';
import {
  buildShareBadgeArtifacts,
  type ShareBadgeKind,
  type ShareBadgeLinkTarget,
  type ShareBadgeStyle,
} from '../utils/shareBadge';

interface ShareBadgeModalProps {
  id: string;
  name: string;
  kind: ShareBadgeKind;
  layer?: ModalLayer;
  onClose: () => void;
}

type SnippetKey = 'deeplink' | 'markdown' | 'html';

export const ShareBadgeModal: React.FC<ShareBadgeModalProps> = ({
  id,
  name,
  kind,
  layer = 'base',
  onClose,
}) => {
  const { t } = useTranslation();
  const titleId = useId();
  const [style, setStyle] = useState<ShareBadgeStyle>('dark');
  const [linkTarget, setLinkTarget] = useState<ShareBadgeLinkTarget>('landing');
  const { copiedKey, copy } = useCopy<SnippetKey>();
  const [copyFailed, setCopyFailed] = useState(false);
  // 真实 Tauri 下经后端代理拉取 shields.io 预览图（禁止 WebView 直连）；未就绪或失败时显示本地仿制徽章。
  const [failedBadgeSrc, setFailedBadgeSrc] = useState<string | null>(null);
  const [resolvedBadge, setResolvedBadge] = useState<{ url: string; uri: string }>({
    url: '',
    uri: '',
  });
  const realTauri = isRealTauriRuntime();

  const artifacts = useMemo(
    () => buildShareBadgeArtifacts({ id, name, kind, style, linkTarget }),
    [id, name, kind, style, linkTarget],
  );
  const badgeUrl = artifacts.shieldsBadgeUrl;

  useEffect(() => {
    if (!realTauri || !badgeUrl) return;
    let cancelled = false;
    void resolveCachedAssetUri(badgeUrl).then((uri) => {
      if (!cancelled) setResolvedBadge({ url: badgeUrl, uri });
    });
    return () => {
      cancelled = true;
    };
  }, [realTauri, badgeUrl]);

  const previewImgSrc = !realTauri
    ? badgeUrl
    : resolvedBadge.url === badgeUrl
      ? resolvedBadge.uri
      : '';
  const badgeImgFailed = !previewImgSrc || failedBadgeSrc === previewImgSrc;

  const styleOptions = [
    { value: 'dark' as const, label: t('share_badge.style_dark') },
    { value: 'light' as const, label: t('share_badge.style_light') },
  ];

  const linkTargetOptions = [
    { value: 'landing' as const, label: t('share_badge.link_target_landing') },
    { value: 'deeplink' as const, label: t('share_badge.link_target_deeplink') },
  ];

  const handleCopy = async (snippetKey: SnippetKey, value: string) => {
    setCopyFailed(!(await copy(snippetKey, value)));
  };

  const snippets: Array<{
    key: SnippetKey;
    label: string;
    hint: string;
    value: string;
  }> = [
    {
      key: 'deeplink',
      label: t('share_badge.deeplink_label'),
      hint: t('share_badge.deeplink_hint'),
      value: artifacts.deepLinkUrl,
    },
    {
      key: 'markdown',
      label: t('share_badge.markdown_label'),
      hint: t('share_badge.markdown_hint'),
      value: artifacts.markdownSnippet,
    },
    {
      key: 'html',
      label: t('share_badge.html_label'),
      hint: t('share_badge.html_hint'),
      value: artifacts.htmlSnippet,
    },
  ];

  const displayTitle = name.trim() || id;

  return (
    <ModalShell
      layer={layer}
      onClose={onClose}
      size="md"
      panelClassName="share-badge-modal"
      ariaLabelledBy={titleId}
    >
      <ModalHeader
        titleId={titleId}
        title={t('share_badge.title')}
        subtitle={t('share_badge.subtitle')}
        onClose={onClose}
        closeLabel={t('share_badge.close')}
      />

      <div className="modal-body">
        <div className="share-badge-style-row">
          <span className="share-badge-style-label">{t('share_badge.style_label')}</span>
          <SegmentedControl<ShareBadgeStyle>
            value={style}
            onChange={setStyle}
            options={styleOptions}
            size="compact"
            ariaLabel={t('share_badge.style_label')}
          />
        </div>

        <div className="share-badge-style-row">
          <span className="share-badge-style-label">{t('share_badge.link_target_label')}</span>
          <SegmentedControl<ShareBadgeLinkTarget>
            value={linkTarget}
            onChange={setLinkTarget}
            options={linkTargetOptions}
            size="compact"
            ariaLabel={t('share_badge.link_target_label')}
          />
        </div>

        <div
          className={`share-badge-preview-box ${
            style === 'light' ? 'is-dark-surface' : 'is-light-surface'
          }`}
          aria-label={t('share_badge.preview_label')}
        >
          {badgeImgFailed ? (
            <span className="share-badge-pill" data-testid="share-badge-preview-pill" data-style={style}>
              <span className="share-badge-pill-label">YeZi</span>
              <span className={`share-badge-pill-value is-${style}`}>{id}</span>
            </span>
          ) : (
            <img
              className="share-badge-preview-img"
              data-testid="share-badge-preview-img"
              src={previewImgSrc}
              alt={t('share_badge.preview_alt', { name: displayTitle })}
              loading="lazy"
              onError={() => setFailedBadgeSrc(previewImgSrc)}
            />
          )}
        </div>

        {snippets.map((snippet) => {
          const isCopied = copiedKey === snippet.key;
          return (
            <div key={snippet.key} className="share-badge-snippet">
              <div className="share-badge-snippet-head">
                <span className="share-badge-snippet-title">{snippet.label}</span>
                <button
                  type="button"
                  className="btn-fluent btn-secondary btn-sm"
                  data-testid={`share-copy-${snippet.key}`}
                  aria-label={isCopied ? t('common.copied') : undefined}
                  onClick={() => void handleCopy(snippet.key, snippet.value)}
                >
                  <CopyIcon copied={isCopied} size={12} />
                  <span>{t('share_badge.copy')}</span>
                </button>
              </div>
              <p className="share-badge-snippet-hint">{snippet.hint}</p>
              <code className="share-badge-code" data-testid={`share-code-${snippet.key}`}>
                {snippet.value}
              </code>
            </div>
          );
        })}
      </div>

      <div className="modal-footer">
        {copyFailed && (
          <InlineNotice tone="error" size="xs" className="share-badge-feedback" role="alert">
            {t('common.copy_failed')}
          </InlineNotice>
        )}
        <button type="button" className="btn-fluent btn-secondary" onClick={onClose}>
          {t('share_badge.close')}
        </button>
      </div>
    </ModalShell>
  );
};

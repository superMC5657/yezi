import React, { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import '../../i18n';
import { PluginCommands } from '../../components/plugins/Commands';
import { marked } from 'marked';
import type { UpdateItem } from '../../types';
import { sanitizeHtml } from '../../utils/sanitize';
import { useResolvedMarkdownImages } from '../../services/assetCache';

interface ChangelogDrawerProps {
  update: UpdateItem;
}

/** 已装行下方展开的更新日志：净化后的 Markdown，版本差已写在行内；无日志时给出一句提示。 */
export const ChangelogDrawer: React.FC<ChangelogDrawerProps> = ({ update }) => {
  const { t } = useTranslation();
  const [replaced, setReplaced] = useState(false);
  const html = useMemo(() => {
    const text = update.changelog?.trim();
    return text ? sanitizeHtml(marked.parse(update.changelog, { async: false }) as string) : null;
  }, [update.changelog]);
  // 更新日志插图经后端缓存收敛（真实 Tauri 下首屏不挂远端图片）。
  const { htmlProps, containerRef } = useResolvedMarkdownImages(html ?? '', update.app_id);

  return (
    <div className="manage-changelog-drawer">
      {html ? (
        <div className="manage-changelog-scroll">
          <PluginCommands appId={update.app_id} text={update.changelog} kind="changelog" language=""
            releaseId={update.release_target?.id} tag={update.release_target?.tag} onReplace={setReplaced} />
          <div className="readme-markdown-body" hidden={replaced} ref={containerRef} dangerouslySetInnerHTML={htmlProps} />
        </div>
      ) : (
        <span className="manage-changelog-empty">{t('installed.changelog_empty')}</span>
      )}
    </div>
  );
};

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { repositoryStar, repositoryStarStatus, subscribeRepositoryStar } from '../../services/repositoryStar';
import { normalizeId } from '../../services/normalizeId';
import { notifyToast } from '../../useToasts';

/** AppDetailModal 标星 Hook：维护当前应用的 GitHub 标星状态与切换操作。 */
export function useDetailStarVerify(opts: {
  appId: string;
  owner: string;
  repo: string;
  oauthLogin?: string | null;
  isRefreshing?: boolean;
  isLoading?: boolean;
}) {
  const { appId, owner, repo, oauthLogin, isLoading } = opts;
  const { t } = useTranslation();

  const [, rerender] = useState(0);
  const generation = useRef(0);
  const isTargetReady = !isLoading && Boolean(owner && repo);
  const authKey = oauthLogin ? `1:${oauthLogin}` : '0';

  const status = repositoryStarStatus(appId, authKey);
  const isStarred = status?.snapshot?.starred ?? false;
  const unknown = Boolean(oauthLogin && !status?.snapshot);
  const isStarring = Boolean(status?.pending);

  useEffect(() => {
    generation.current += 1;
    const unsubscribe = subscribeRepositoryStar(authKey, ({ id, authKey: viewer }) => {
      if (viewer === authKey && normalizeId(id) === normalizeId(appId)) rerender((n) => n + 1);
    });
    if (isTargetReady) void repositoryStar(appId, authKey).catch(() => {});
    return () => {
      generation.current += 1;
      unsubscribe();
    };
  }, [appId, owner, repo, isTargetReady, authKey]);

  // A background/manual refresh keeps the header mounted; isLoading does not change.
  const wasRefreshing = useRef(Boolean(opts.isRefreshing));
  useEffect(() => {
    if (opts.isRefreshing && !wasRefreshing.current && isTargetReady) {
      void repositoryStar(appId, authKey).catch(() => {});
    }
    wasRefreshing.current = Boolean(opts.isRefreshing);
  }, [appId, authKey, opts.isRefreshing, isTargetReady]);

  const handleToggleStar = async () => {
    if (!isTargetReady || isStarring || unknown) return;
    if (!oauthLogin) {
      notifyToast(t('detail.star.login_required'), 'info');
      return;
    }
    const seq = generation.current;
    try {
      const res = await repositoryStar(appId, authKey, !isStarred);
      if (generation.current === seq && res?.warning) notifyToast(res.warning, 'warning');
    } catch (e) {
      if (generation.current !== seq) return;
      const errStr = String(e);
      if (/(?:请先完成 GitHub 登录|未配置|401)/i.test(errStr)) {
        notifyToast(t('detail.star.login_required'), 'info');
      } else {
        notifyToast(t('detail.star.failed', { error: errStr }), 'error');
      }
    }
  };

  return {
    stars: status?.snapshot?.stars,
    starDisabled: !isTargetReady || unknown || isStarring,
    isStarred,
    isStarring,
    handleToggleStar,
  };
}

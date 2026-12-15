import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { repositoryStar, subscribeRepositoryStar } from '../../services/repositoryStar';
import { normalizeId } from '../../services/normalizeId';
import { notifyToast } from '../../useToasts';

/** AppDetailModal 标星 Hook：维护当前应用的 GitHub 标星状态与切换操作。 */
export function useDetailStarVerify(opts: {
  appId: string;
  owner: string;
  repo: string;
  oauthLogin?: string | null;
  onRefresh?: (id: string) => void | Promise<unknown>;
  isLoading?: boolean;
}) {
  const { appId, owner, repo, oauthLogin, isLoading } = opts;
  const { t } = useTranslation();

  const [isStarred, setIsStarred] = useState(false);
  const [stars, setStars] = useState<number | null>(null);
  const [isStarring, setIsStarring] = useState(false);
  const generation = useRef(0);
  const isTargetReady = !isLoading && Boolean(owner && repo);
  const authKey = oauthLogin ? `1:${oauthLogin}` : '0';

  useEffect(() => {
    const seq = ++generation.current;
    setIsStarred(false);
    setStars(null);
    setIsStarring(isTargetReady);
    if (!isTargetReady) return;
    const unsubscribe = subscribeRepositoryStar(({ id, authKey: viewer, snapshot }) => {
      if (viewer !== authKey || normalizeId(id) !== normalizeId(appId)) return;
      setIsStarred(snapshot.starred);
      if (snapshot.stars != null) setStars(snapshot.stars);
    });
    void repositoryStar(appId, authKey)
      .catch(() => { /* Keep the last public count when GitHub is unavailable. */ })
      .finally(() => { if (seq === generation.current) setIsStarring(false); });
    return () => {
      generation.current += 1;
      unsubscribe();
    };
  }, [appId, owner, repo, isTargetReady, authKey]);

  const handleToggleStar = async () => {
    if (!isTargetReady || isStarring) return;
    const seq = generation.current;
    setIsStarring(true);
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
    } finally {
      if (generation.current === seq) setIsStarring(false);
    }
  };

  return {
    stars,
    isStarred,
    isStarring,
    handleToggleStar,
  };
}

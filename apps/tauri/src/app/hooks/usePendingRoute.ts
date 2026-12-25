import { useState } from 'react';

/** 切换底页时，保留仍在编辑或已请求打开浏览器的弹窗。 */
export function usePendingRoute(active: boolean) {
  const [retained, setRetained] = useState(false);
  return active || retained ? { active, onRetainChange: setRetained } : null;
}

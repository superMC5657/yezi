import React from 'react';

/** 按具名导出懒加载组件，并附带 `preload()`（加载失败时清除缓存 Promise 以便重试）。 */
export function lazyNamed<M extends Record<K, React.ComponentType<any>>, K extends keyof M>(
  loader: () => Promise<M>,
  name: K,
): React.LazyExoticComponent<M[K]> & { preload: () => Promise<M> } {
  let pending: Promise<M> | null = null;
  const preload = (): Promise<M> => {
    if (!pending) {
      pending = loader().catch((err: unknown) => {
        pending = null;
        throw err;
      });
    }
    return pending;
  };
  const component = React.lazy(() => preload().then((m) => ({ default: m[name] })));
  return Object.assign(component, { preload });
}

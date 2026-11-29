/** 画像更新事件订阅。 */

/** 订阅后端 `zstore://affinity-updated` 与本地 `zstore:affinity-updated` 事件。 */
export function subscribeAffinityUpdated(onUpdate: () => void): () => void {
  let disposed = false;
  let unlistenTauri: (() => void) | undefined;

  const handleDomEvent = () => {
    if (!disposed) onUpdate();
  };
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('zstore:affinity-updated', handleDomEvent);
  }

  const hasTauri = (() => {
    try {
      return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
    } catch {
      return false;
    }
  })();

  if (hasTauri) {
    import('@tauri-apps/api/event')
      .then((mod) => mod.listen('zstore://affinity-updated', () => {
        if (!disposed) onUpdate();
      }))
      .then((unlisten) => {
        if (disposed) {
          unlisten();
        } else {
          unlistenTauri = unlisten;
        }
      })
      .catch(() => {
        // 非 Tauri 环境或监听失败时静默忽略
      });
  }

  return () => {
    disposed = true;
    if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
      window.removeEventListener('zstore:affinity-updated', handleDomEvent);
    }
    if (unlistenTauri) {
      try {
        unlistenTauri();
      } catch {
        // ignore
      }
    }
  };
}

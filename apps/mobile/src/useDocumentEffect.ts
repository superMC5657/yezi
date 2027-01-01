import { useLayoutEffect, useRef, type DependencyList } from 'react';

// WebView history can suspend a document without unmounting its React tree.
export function useDocumentEffect(connect: () => () => void, dependencies: DependencyList) {
  const suspended = useRef(false);
  useLayoutEffect(() => {
    let detach: (() => void) | undefined;
    function show() {
      suspended.current = false;
      detach ??= connect();
    }
    function hide() {
      suspended.current = true;
      detach?.();
      detach = undefined;
    }
    window.addEventListener('pagehide', hide);
    window.addEventListener('pageshow', show);
    if (!suspended.current) show();
    return () => {
      window.removeEventListener('pagehide', hide);
      window.removeEventListener('pageshow', show);
      detach?.();
    };
  }, dependencies);
}

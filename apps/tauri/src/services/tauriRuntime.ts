/** Demo 也会安装 Tauri 桥，检查时须读取当前 window。 */
export function hasTauriBridge(): boolean {
  try {
    return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  } catch {
    return false;
  }
}

type RuntimeWindow = Window & {
  __TAURI_INTERNALS__?: { invoke?: unknown };
  __YEZI_DEMO_MOCK__?: unknown;
};

export function canInvokeTauri(): boolean {
  return typeof window !== 'undefined' && typeof (window as RuntimeWindow).__TAURI_INTERNALS__?.invoke === 'function';
}

/** 仅用于依赖桌面资源或原生行为的操作。 */
export function isRealTauriRuntime(): boolean {
  return canInvokeTauri() && !(window as RuntimeWindow).__YEZI_DEMO_MOCK__;
}

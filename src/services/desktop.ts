import type { Window } from '@tauri-apps/api/window';
import { isTauri, tauriInvokePlugin } from './api/client';

/** 桌面原生窗口与进程控制出口（视图层禁止直接调用 `@tauri-apps/api/window`）。 */

export type WindowResizeDirection = Parameters<Window['startResizeDragging']>[0];

async function currentWindow(): Promise<Window> {
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  return getCurrentWindow();
}

export function minimizeWindow(): Promise<void> {
  return currentWindow().then((w) => w.minimize());
}

export function toggleMaximizeWindow(): Promise<void> {
  return currentWindow().then((w) => w.toggleMaximize());
}

/**
 * 订阅窗口最大化状态：立即回报一次当前值，之后每次窗口尺寸变化重新读取。
 * 覆盖标题栏按钮之外的所有切换途径（拖出最大化、Aero Snap、Win+方向键、拖拽区原生双击）。
 * 非 Tauri 环境为 no-op。返回取消订阅函数。
 */
export function watchWindowMaximized(onChange: (maximized: boolean) => void): () => void {
  if (!isTauri) return () => {};
  let disposed = false;
  let unlisten: (() => void) | null = null;
  const report = async (w: Window) => {
    try {
      const maximized = await w.isMaximized();
      if (!disposed) onChange(maximized);
    } catch {
      // 窗口已销毁：忽略。
    }
  };
  void currentWindow()
    .then(async (w) => {
      const off = await w.onResized(() => void report(w));
      if (disposed) {
        off();
        return;
      }
      unlisten = off;
      await report(w);
    })
    .catch(() => {});
  return () => {
    disposed = true;
    unlisten?.();
  };
}

export function closeWindow(): Promise<void> {
  return currentWindow().then((w) => w.close());
}

/** 边缘拖拽调窗：非 Tauri 或最大化状态一律 no-op，失败吞错确保演示模式稳定。 */
export async function startWindowResizeDragging(direction: WindowResizeDirection): Promise<void> {
  if (!isTauri) return;
  try {
    const w = await currentWindow();
    if (await w.isMaximized()) return;
    await w.startResizeDragging(direction);
  } catch {
    // 非 Tauri 演示模式 / WebView2 降级：空操作。
  }
}

/** 客户端自更新完成后的进程重启（官方 `plugin:process|restart`，未启用时由调用方提示手动重启）。 */
export async function restartApp(): Promise<void> {
  await tauriInvokePlugin('plugin:process|restart');
}

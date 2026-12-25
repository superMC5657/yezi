import type { Window } from '@tauri-apps/api/window';
import { isTauri } from './api/client';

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

let flushSettings: (() => Promise<void>) | undefined;

/** 更新安装和重启可直接退出进程，不一定经过原生关窗事件。 */
export async function flushWindowWrites(): Promise<void> {
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  await flushSettings?.();
}

/** 系统关窗与标题栏关闭共用原生事件。Tauri 等待监听器返回后才销毁 WebView。 */
export function watchWindowClosing(flush: () => Promise<void>): () => void {
  if (!isTauri) return () => {};
  flushSettings = flush;
  let disposed = false;
  let unlisten: (() => void) | undefined;
  void currentWindow().then(async (w) => {
    if (disposed) return;
    const off = await w.onCloseRequested(async () => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        await Promise.race([
          flushWindowWrites(),
          new Promise<void>((resolve) => { timer = setTimeout(resolve, 4000); }),
        ]);
      } finally {
        clearTimeout(timer);
      }
    });
    if (disposed) off();
    else unlisten = off;
  }).catch(() => {});
  return () => {
    disposed = true;
    if (flushSettings === flush) flushSettings = undefined;
    unlisten?.();
  };
}

/**
 * 让窗口外观与应用主题一致，`null` 跟随系统。系统按窗口外观给材质上色，
 * 不同步会出现深色界面配浅色材质；窗口没有材质时无需处理。
 */
export async function syncWindowTheme(theme: 'light' | 'dark' | null): Promise<void> {
  if (!isTauri || !document.documentElement.dataset.windowMaterial) return;
  try {
    await (await currentWindow()).setTheme(theme);
  } catch {
    // 窗口已销毁：忽略。
  }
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

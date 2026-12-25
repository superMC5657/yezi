/** 通知与行内反馈系统测试：覆盖 `useFeedbackState`、`InlineNotice`、`StatusBanner`、Toast、`useCopy` 与硬编码状态色守卫。 */
import { readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { InlineNotice } from './InlineNotice';
import { StatusBanner } from './StatusBanner';
import { ToastContainer } from './Toast';
import { useCopy } from './useCopy';
import { useFeedbackState } from './useFeedbackState';
import { notifyToast, useToasts } from '../useToasts';
import { listSourceFiles } from '../test-utils/sourceFiles';

const SRC = join(process.cwd(), 'src');

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe('useFeedbackState', () => {
  it('success 与 info 在设定时间后自动清空，warning 与 error 默认持久保留', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() =>
      useFeedbackState({ successDurationMs: 3000, infoDurationMs: 2500 }),
    );

    act(() => result.current.showSuccess('已保存'));
    expect(result.current.feedback).toEqual({ text: '已保存', tone: 'success' });
    act(() => vi.advanceTimersByTime(2999));
    expect(result.current.text).toBe('已保存');
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.feedback).toBeNull();

    act(() => result.current.showInfo('已同步'));
    expect(result.current.feedback).toEqual({ text: '已同步', tone: 'info' });
    act(() => vi.advanceTimersByTime(2500));
    expect(result.current.feedback).toBeNull();

    act(() => result.current.showWarning('延迟较高'));
    act(() => vi.advanceTimersByTime(60_000));
    expect(result.current.feedback).toEqual({ text: '延迟较高', tone: 'warning' });

    act(() => result.current.showError('网络超时'));
    expect(result.current.isError).toBe(true);
    act(() => vi.advanceTimersByTime(60_000));
    expect(result.current.feedback).toEqual({ text: '网络超时', tone: 'error' });

    act(() => result.current.clear());
    expect(result.current.feedback).toBeNull();
    expect(result.current.isError).toBe(false);
  });

  it('卸载时清理未触发的定时器', () => {
    vi.useFakeTimers();
    const clearSpy = vi.spyOn(globalThis, 'clearTimeout');
    try {
      const { result, unmount } = renderHook(() => useFeedbackState({ successDurationMs: 4000 }));
      act(() => result.current.showSuccess('完成'));
      unmount();
      expect(clearSpy).toHaveBeenCalled();
    } finally {
      clearSpy.mockRestore();
    }
  });
});

describe('InlineNotice & StatusBanner', () => {
  it('按语义 tone 渲染对应样式类、图标与无障碍 role', () => {
    render(
      <>
        <InlineNotice tone="success" variant="badge" size="xs" role="status" dataTestId="notice-badge">
          已应用
        </InlineNotice>
        <StatusBanner tone="warning" dataTestId="banner-warn" actions={<button type="button">重试</button>}>
          离线模式
        </StatusBanner>
        <StatusBanner tone="error" dataTestId="banner-err">
          加载失败
        </StatusBanner>
      </>,
    );

    const notice = screen.getByTestId('notice-badge');
    expect(notice.className).toContain('inline-notice is-badge is-success is-xs');
    expect(notice.getAttribute('role')).toBe('status');
    expect(notice.querySelector('svg')).not.toBeNull();

    const warnBanner = screen.getByTestId('banner-warn');
    expect(warnBanner.className).toContain('status-banner is-warning');
    expect(warnBanner.getAttribute('role')).toBe('status');
    expect(warnBanner.querySelector('.status-banner-text')?.textContent).toBe('离线模式');
    expect(screen.getByRole('button', { name: '重试' })).toBeTruthy();

    const errBanner = screen.getByTestId('banner-err');
    expect(errBanner.className).toContain('status-banner is-error');
    expect(errBanner.getAttribute('role')).toBe('alert');
  });

  it('自定义 icon 仍被包裹在语义图标容器中以继承主题着色', () => {
    render(
      <>
        <InlineNotice tone="info" icon={<svg data-testid="custom-inline-icon" />} dataTestId="custom-inline">
          提示
        </InlineNotice>
        <StatusBanner tone="info" icon={<svg data-testid="custom-banner-icon" />} dataTestId="custom-banner">
          说明
        </StatusBanner>
      </>,
    );

    const inlineWrap = screen.getByTestId('custom-inline').querySelector('.inline-notice-icon');
    expect(inlineWrap).not.toBeNull();
    expect(inlineWrap?.contains(screen.getByTestId('custom-inline-icon'))).toBe(true);

    const bannerWrap = screen.getByTestId('custom-banner').querySelector('.status-banner-icon');
    expect(bannerWrap).not.toBeNull();
    expect(bannerWrap?.contains(screen.getByTestId('custom-banner-icon'))).toBe(true);
  });
});

describe('useToasts', () => {
  it('按语义时长自动消失：info/success 3800ms，warning 4500ms，error 5000ms', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useToasts());

    act(() => result.current.showToast('成功消息', 'success'));
    act(() => vi.advanceTimersByTime(3799));
    expect(result.current.toasts).toHaveLength(1);
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.toasts).toHaveLength(0);

    act(() => result.current.showToast('警告消息', 'warning'));
    act(() => vi.advanceTimersByTime(4499));
    expect(result.current.toasts).toHaveLength(1);
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.toasts).toHaveLength(0);

    act(() => result.current.showToast('错误消息', 'error'));
    act(() => vi.advanceTimersByTime(4999));
    expect(result.current.toasts).toHaveLength(1);
    act(() => vi.advanceTimersByTime(1));
    expect(result.current.toasts).toHaveLength(0);
  });

  it('notifyToast 按默认语义时长自动消失并支持 handleDismissToast 提前关闭', () => {
    vi.useFakeTimers();
    const clearSpy = vi.spyOn(globalThis, 'clearTimeout');
    try {
      const { result } = renderHook(() => useToasts());

      act(() => notifyToast('同步完成', 'success'));
      expect(result.current.toasts).toHaveLength(1);
      expect(result.current.toasts[0].text).toBe('同步完成');
      expect(result.current.toasts[0].type).toBe('success');

      act(() => vi.advanceTimersByTime(3799));
      expect(result.current.toasts).toHaveLength(1);
      act(() => vi.advanceTimersByTime(1));
      expect(result.current.toasts).toHaveLength(0);

      act(() => notifyToast('操作提示', 'info'));
      expect(result.current.toasts).toHaveLength(1);
      const id = result.current.toasts[0].id;
      act(() => result.current.handleDismissToast(id));
      expect(result.current.toasts).toHaveLength(0);
      expect(clearSpy).toHaveBeenCalled();
    } finally {
      clearSpy.mockRestore();
    }
  });

  it('各自计时，互不遮挡：后来的成功提示不会盖住先前的错误', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useToasts());
    const texts = () => result.current.toasts.map((toast) => toast.text);

    act(() => result.current.showToast('安装失败', 'error'));
    act(() => vi.advanceTimersByTime(500));
    act(() => result.current.showToast('已保存', 'success'));
    expect(texts()).toEqual(['安装失败', '已保存']);
    act(() => vi.advanceTimersByTime(3800));
    expect(texts()).toEqual(['安装失败']);
    act(() => vi.advanceTimersByTime(700));
    expect(texts()).toEqual([]);
  });

  it('最多三条，相同内容合并并重新计时', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useToasts());
    const texts = () => result.current.toasts.map((toast) => toast.text);

    act(() => ['1', '2', '3', '4'].forEach((text) => result.current.showToast(text)));
    expect(texts()).toEqual(['2', '3', '4']);

    act(() => vi.advanceTimersByTime(3000));
    act(() => result.current.showToast('2'));
    expect(texts()).toEqual(['2', '3', '4']);
    act(() => vi.advanceTimersByTime(800));
    expect(texts()).toEqual(['2']);
    act(() => vi.advanceTimersByTime(3000));
    expect(texts()).toEqual([]);
  });
});

describe('ToastContainer', () => {
  function Harness() {
    const { toasts, handleDismissToast, holdToasts } = useToasts();
    return <ToastContainer toasts={toasts} onDismiss={handleDismissToast} onHold={holdToasts} />;
  }
  const slot = (text: string) => screen.queryByText(text)?.closest('.toast-slot');

  it('移除后先放退场动画，再从页面上去掉', () => {
    vi.useFakeTimers();
    render(<Harness />);
    act(() => notifyToast('已保存', 'success'));
    expect(slot('已保存')?.className).toBe('toast-slot');
    act(() => vi.advanceTimersByTime(3800));
    expect(slot('已保存')?.className).toContain('is-leaving');
    act(() => vi.advanceTimersByTime(180));
    expect(slot('已保存')).toBeUndefined();
  });

  it('指针停在上面时全部暂停，移开后继续；关掉指针下的那条也会继续', () => {
    vi.useFakeTimers();
    render(<Harness />);
    act(() => notifyToast('甲'));
    act(() => notifyToast('乙'));
    act(() => vi.advanceTimersByTime(3000));

    fireEvent.pointerEnter(screen.getByText('乙').parentElement!);
    act(() => vi.advanceTimersByTime(60_000));
    expect(slot('甲')?.className).toBe('toast-slot');

    fireEvent.pointerLeave(screen.getByText('乙').parentElement!);
    act(() => vi.advanceTimersByTime(999));
    expect(slot('甲')?.className).toBe('toast-slot');

    fireEvent.pointerEnter(screen.getByText('乙').parentElement!);
    act(() => vi.advanceTimersByTime(60_000));
    fireEvent.click(slot('乙')!.querySelector('button')!);
    act(() => vi.advanceTimersByTime(1000));
    act(() => vi.advanceTimersByTime(180));
    expect(slot('甲')).toBeUndefined();
  });
});

describe('useCopy', () => {
  it('过期的剪贴板请求不再回退复制，保留最新成功状态', async () => {
    const original = navigator.clipboard;
    let rejectOlder!: () => void;
    const writeText = vi.fn()
      .mockImplementationOnce(() => new Promise((_, reject) => { rejectOlder = () => reject(new Error('late')); }))
      .mockResolvedValueOnce(undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    const exec = vi.fn(() => true);
    const previous = document.execCommand;
    document.execCommand = exec;
    try {
      const { result } = renderHook(() => useCopy());
      await act(async () => {
        const old = result.current.copy('one', 'old');
        await result.current.copy('two', 'new');
        rejectOlder();
        await old;
      });
      expect(exec).not.toHaveBeenCalled();
      expect(result.current.copiedKey).toBe('two');
    } finally {
      document.execCommand = previous;
      Object.defineProperty(navigator, 'clipboard', { configurable: true, value: original });
    }
  });

  it('标记最后一次复制的那一项，1.5 秒后恢复；失败时不标记', async () => {
    vi.useFakeTimers();
    const original = navigator.clipboard;
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    try {
      const { result } = renderHook(() => useCopy());
      await act(async () => { expect(await result.current.copy('a', 'text-a')).toBe(true); });
      act(() => vi.advanceTimersByTime(1000));
      await act(async () => { await result.current.copy('b', 'text-b'); });
      expect(result.current.copiedKey).toBe('b');
      act(() => vi.advanceTimersByTime(1499));
      expect(result.current.copiedKey).toBe('b');
      act(() => vi.advanceTimersByTime(1));
      expect(result.current.copiedKey).toBeNull();

      writeText.mockRejectedValue(new Error('denied'));
      await act(async () => { expect(await result.current.copy('a', 'text-a')).toBe(false); });
      expect(result.current.copiedKey).toBeNull();
    } finally {
      Object.defineProperty(navigator, 'clipboard', { configurable: true, value: original });
    }
  });
});

describe('notification color token guard', () => {
  /** 已纳入统一通知/反馈规范的源码目录与 CSS：禁止重新引入硬编码状态十六进制色值 */
  const MIGRATED_NOTICE_FILES = new Set([
    'useToasts.ts',
    'components/Toast.tsx',
    'components/NoticeIcon.tsx',
    'components/InlineNotice.tsx',
    'components/StatusBanner.tsx',
    'components/useFeedbackState.ts',
    'components/AffinityPrivacyRow.tsx',
    'components/ClientUpdateRow.tsx',
    'components/DataBackupRow.tsx',
    'components/OAuthAccountCard.tsx',
    'components/Sidebar.tsx',
    'components/RulesManagerModal.tsx',
    'components/ShareBadgeModal.tsx',
    'components/CollectionShareModal.tsx',
    'components/AppImportModal.tsx',
    'components/AppDetailModal/index.tsx',
    'components/AppDetailModal/InstallActions.tsx',
    'components/DeveloperProfileModal/ProfileHeader.tsx',
    'views/SettingsView.tsx',
    'views/SettingsView/sections/NetworkDataSection.tsx',
    'views/SettingsView/sections/StorageSection.tsx',
    'views/FeaturedView.tsx',
    'views/LaunchpadView.tsx',
    'styles/components-featured.css',
    'styles/components-feedback.css',
    'styles/components-manage.css',
    'styles/components-modal.css',
    'styles/components-toast.css',
    'styles/components-pending.css',
  ]);
  const BANNED_STATUS_HEX = /#(?:10b981|ef4444|f87171|dc2626|ea580c|f59e0b|eab308)\b/i;

  it('已统一的通知与反馈模块不得硬编码状态色十六进制值', () => {
    const cssFiles = listSourceFiles(join(SRC, 'styles')).filter((f) => f.endsWith('.css'));
    const allFiles = [...listSourceFiles(SRC), ...cssFiles];
    const offenders: string[] = [];

    for (const file of allFiles) {
      const rel = relative(SRC, file).replace(/\\/g, '/');
      if (!MIGRATED_NOTICE_FILES.has(rel)) continue;
      const lines = readFileSync(file, 'utf8').split(/\r?\n/);
      lines.forEach((line, idx) => {
        if (BANNED_STATUS_HEX.test(line)) {
          offenders.push(`${rel}:${idx + 1}: ${line.trim()}`);
        }
      });
    }

    expect(offenders).toEqual([]);
  });
});

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import i18n from '../i18n';
import { chooseMenu, draftEntry, renderPending, row, rowIds } from './pending/pendingTestHarness';
import { PREFILL_URL_LENGTH_LIMIT, runSubmitPrefillFlow } from './pending/submitPrefillFlow';
import { tauriApi } from '../services/api';
import * as clientModule from '../services/api/client';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

beforeEach(async () => {
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  delete (window.navigator as unknown as Record<string, unknown>)['clipboard'];
});

/** 剪贴板桩：直接覆写 navigator.clipboard.writeText。 */
function stubClipboard(): ReturnType<typeof vi.fn> {
  const writeSpy = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(window.navigator, 'clipboard', {
    value: { writeText: writeSpy },
    configurable: true,
  });
  return writeSpy;
}

const BATCH_URL = 'https://github.com/superMC5657/yezi-catalog/issues/new?title=batch';
const ISSUE_URL = 'https://github.com/o/r/issues/42';

const submitIssue = () => fireEvent.click(row('o/a').getByRole('button', { name: '提交 Issue' }));
const issueDialog = () => within(screen.getByRole('dialog', { name: 'Issue 链接' }));
const notice = () => screen.queryByTestId('pending-dialog-notice')?.textContent;

describe('PendingView 提交 Issue', () => {
  const collected = (partial = {}) => [draftEntry({ id: 'o/a', status: 'collected', ...partial })];

  it('打开预填页后请用户贴回链接，不自动标记为已提交', async () => {
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const onNotify = vi.fn();
    const { backend } = await renderPending({ entries: collected(), onNotify, prUrl: BATCH_URL });
    submitIssue();
    const input = await screen.findByPlaceholderText('提交 Issue 后，把链接粘贴到这里');
    expect(openSpy).toHaveBeenCalledExactlyOnceWith(BATCH_URL);
    expect(backend.markCustomSubmitted).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(input);
    expect(rowIds()).toEqual(['o/a']);

    fireEvent.change(input, { target: { value: `  ${ISSUE_URL} ` } });
    fireEvent.click(issueDialog().getByRole('button', { name: '标记已提交' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(backend.markCustomSubmitted).toHaveBeenCalledExactlyOnceWith('o/a', ISSUE_URL);
    expect(onNotify).toHaveBeenCalledExactlyOnceWith('已标记为已提交：o/a', 'success');
    expect(screen.getByTestId('pending-tab-submitted').textContent).toBe('提交 1');
    expect(screen.getByTestId('pending-tab-to_submit').getAttribute('aria-selected')).toBe('true');
  });

  it('可以从菜单填写链接：带出已有链接，只接受 https，失败留在弹窗内', async () => {
    const { backend } = await renderPending({ entries: collected({ pr_url: 'http://old.example' }) });
    chooseMenu('o/a', '填写 Issue 链接');
    const input = issueDialog().getByLabelText('Issue 链接') as HTMLInputElement;
    const mark = issueDialog().getByRole('button', { name: '标记已提交' }) as HTMLButtonElement;
    expect(input.value).toBe('http://old.example');
    fireEvent.click(mark);
    expect(notice()).toBe('Issue 链接要以 https:// 开头');
    expect(backend.markCustomSubmitted).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: '' } });
    expect(mark.disabled).toBe(true);
    backend.markCustomSubmitted.mockRejectedValueOnce(new Error('db locked'));
    fireEvent.change(input, { target: { value: ISSUE_URL } });
    fireEvent.click(mark);
    await waitFor(() => expect(notice()).toBe('标记失败：o/a：db locked'));
    expect(input.value).toBe(ISSUE_URL);
  });

  it('已标记但列表没能刷新时用警告说明', async () => {
    const onNotify = vi.fn();
    const { backend } = await renderPending({ entries: collected(), onNotify });
    backend.listCustomApps.mockRejectedValueOnce(new Error('offline'));
    chooseMenu('o/a', '填写 Issue 链接');
    fireEvent.change(issueDialog().getByLabelText('Issue 链接'), { target: { value: ISSUE_URL } });
    fireEvent.click(issueDialog().getByRole('button', { name: '标记已提交' }));
    await waitFor(() => expect(onNotify).toHaveBeenCalledExactlyOnceWith('已标记为已提交：o/a 列表刷新失败：offline', 'warning'));
  });

  it('演示站没有预填页，只提示去桌面版完成', async () => {
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const onNotify = vi.fn();
    await renderPending({ entries: collected(), onNotify, demoMode: true });
    submitIssue();
    await waitFor(() => expect(onNotify).toHaveBeenCalledWith('预览模式仅演示，提交 Issue 请在桌面版完成', 'warning'));
    expect(openSpy).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('预填页未打开时切换标签也不能再提交另一行，回填只对应第一行', async () => {
    let complete!: (url: string) => void;
    const open = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const { backend } = await renderPending({
      entries: [...collected(), ...collected({ id: 'o/b' })],
    });
    backend.getCustomAppPrUrl.mockReturnValueOnce(new Promise<string>((resolve) => { complete = resolve; }));
    submitIssue();
    fireEvent.click(screen.getByTestId('pending-tab-draft'));
    fireEvent.click(screen.getByTestId('pending-tab-to_submit'));
    const other = () => row('o/b').getByRole('button', { name: '提交 Issue' }) as HTMLButtonElement;
    expect(other().disabled).toBe(true);
    fireEvent.click(other());
    expect(backend.getCustomAppPrUrl).toHaveBeenCalledExactlyOnceWith('o/a');
    await act(async () => complete(BATCH_URL));
    expect(open).toHaveBeenCalledExactlyOnceWith(BATCH_URL);
    fireEvent.change(issueDialog().getByLabelText('Issue 链接'), { target: { value: ISSUE_URL } });
    fireEvent.click(issueDialog().getByRole('button', { name: '标记已提交' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(backend.markCustomSubmitted).toHaveBeenCalledExactlyOnceWith('o/a', ISSUE_URL);
    expect(other().disabled).toBe(false);
  });

  it('提交期间按钮停用，打开失败后恢复且不弹出链接弹窗', async () => {
    let reject!: (error: Error) => void;
    vi.spyOn(tauriApi, 'openUrl').mockReturnValue(new Promise((_, rej) => { reject = rej; }));
    await renderPending({ entries: collected() });
    const button = row('o/a').getByRole('button', { name: '提交 Issue' }) as HTMLButtonElement;
    fireEvent.click(button);
    expect(button.disabled).toBe(true);
    await act(async () => reject(new Error('denied')));
    await waitFor(() => expect(button.disabled).toBe(false));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('PendingView prefill open via tauriApi (hijack/open-fail/long-url)', () => {
  it('single submit goes through tauriApi.openUrl, never the hijacked window.open', async () => {
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue(null);
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const onNotify = vi.fn();
    const onGetPrUrl = vi.fn().mockResolvedValue(BATCH_URL);

    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'collected' })],
      onNotify,
      api: { getCustomAppPrUrl: onGetPrUrl },
    });
    submitIssue();

    await waitFor(() => expect(openSpy).toHaveBeenCalledWith(BATCH_URL));
    // 经 tauriApi.openUrl 打开，未调用 window.open
    expect(windowOpenSpy).not.toHaveBeenCalled();
  });

  it('backend pr-url gate error surfaces and aborts without silent local fallback or open', async () => {
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const onNotify = vi.fn();
    const onGetPrUrl = vi.fn().mockRejectedValue(new Error('gate rejected: license_osi'));

    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'collected' })],
      onNotify,
      api: { getCustomAppPrUrl: onGetPrUrl },
    });
    submitIssue();

    await waitFor(() => expect(onGetPrUrl).toHaveBeenCalledWith('o/a'));
    // 后端门禁错直接透出，不静默回退本地 URL、不开页
    await waitFor(() =>
      expect(onNotify).toHaveBeenCalledWith(expect.stringContaining('gate rejected'), 'error'),
    );
    expect(openSpy).not.toHaveBeenCalled();
    // 未取到 URL 不谎报“已复制正在打开”
    expect(onNotify).not.toHaveBeenCalledWith(
      expect.stringContaining('正在打开预填页'),
      'success',
    );
  });

  it('single open failure copies the prefill URL and toasts the copied hint without calling window.open', async () => {
    const openSpy = vi.spyOn(tauriApi, 'openUrl');
    vi.spyOn(clientModule, 'tauriInvoke').mockRejectedValue(new Error('shell open denied'));
    const windowOpenSpy = vi.spyOn(window, 'open').mockReturnValue({} as unknown as Window);
    const writeSpy = stubClipboard();
    const onNotify = vi.fn();
    const onGetPrUrl = vi.fn().mockResolvedValue(BATCH_URL);

    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'collected' })],
      onNotify,
      api: { getCustomAppPrUrl: onGetPrUrl },
    });
    submitIssue();

    await waitFor(() => expect(openSpy).toHaveBeenCalledWith(BATCH_URL));
    expect(windowOpenSpy).not.toHaveBeenCalled();
    // 失败降级：复制预填链接并明确提示已复制可手动打开
    await waitFor(() => expect(writeSpy).toHaveBeenCalledWith(BATCH_URL));
    await waitFor(() =>
      expect(onNotify).toHaveBeenCalledWith(
        expect.stringContaining('已复制链接，请手动打开'),
        'error',
      ),
    );
  });

  it('single over-long prefill URL warns to split batches but still opens', async () => {
    expect(PREFILL_URL_LENGTH_LIMIT).toBe(8000);
    const longUrl = `https://example.com/new?body=${'x'.repeat(PREFILL_URL_LENGTH_LIMIT + 100)}`;
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const onNotify = vi.fn();
    const onGetPrUrl = vi.fn().mockResolvedValue(longUrl);

    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'collected' })],
      onNotify,
      api: { getCustomAppPrUrl: onGetPrUrl },
    });
    submitIssue();

    await waitFor(() => expect(openSpy).toHaveBeenCalledWith(longUrl));
    // 超长提示分批（复用 url_too_long 文案）
    await waitFor(() =>
      expect(onNotify).toHaveBeenCalledWith(expect.stringContaining('过长'), 'warning'),
    );
  });

  it('single over-limit copies the backend payload verbatim and still opens the prefill URL', async () => {
    const longUrl = `https://example.com/new?body=${'x'.repeat(PREFILL_URL_LENGTH_LIMIT + 100)}`;
    const payload = '{"id":"o/a","name":"Atlas"}';
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const writeSpy = stubClipboard();
    const onNotify = vi.fn();
    const onGetPrUrl = vi.fn().mockResolvedValue(longUrl);
    const onGetPrPayload = vi.fn().mockResolvedValue(payload);

    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'collected' })],
      onNotify,
      api: { getCustomAppPrUrl: onGetPrUrl, getCustomAppPrPayload: onGetPrPayload },
    });
    submitIssue();

    // 载荷由后端命令产出：回调按 id 取，剪贴板收到的就是原样字符串（前端不改写）
    await waitFor(() => expect(onGetPrPayload).toHaveBeenCalledWith('o/a'));
    await waitFor(() => expect(writeSpy).toHaveBeenCalledWith(payload));
    expect(writeSpy).not.toHaveBeenCalledWith(longUrl);
    // 复制载荷后仍尝试打开预填页
    await waitFor(() => expect(openSpy).toHaveBeenCalledWith(longUrl));
    await waitFor(() =>
      expect(onNotify).toHaveBeenCalledWith(expect.stringContaining('已复制提交载荷'), 'success'),
    );
    expect(onNotify).not.toHaveBeenCalledWith(expect.stringContaining('建议分批提交'), 'warning');
  });

  it('over-limit without a payload provider falls back to copying the prefill URL', async () => {
    const longUrl = `https://example.com/new?body=${'z'.repeat(PREFILL_URL_LENGTH_LIMIT + 50)}`;
    const openSpy = vi.spyOn(tauriApi, 'openUrl').mockResolvedValue(undefined);
    const writeSpy = stubClipboard();
    const notify = vi.fn();

    // 视图经 useCustomApps 恒成对提供 URL / 载荷获取；只有 URL 的退化路径在流程层验证。
    await runSubmitPrefillFlow(
      { t: i18n.t.bind(i18n), notify },
      { loadUrl: async () => longUrl, loadPayload: undefined, failLabel: 'o/a' },
    );

    expect(writeSpy).toHaveBeenCalledWith(longUrl);
    // 保留超长告警，另加“已复制链接”提示
    expect(notify).toHaveBeenCalledWith(expect.stringContaining('建议分批提交'), 'warning');
    expect(notify).toHaveBeenCalledWith(expect.stringContaining('已复制 Issue 预填链接'), 'info');
    expect(notify).not.toHaveBeenCalledWith(expect.stringContaining('已复制提交载荷'), 'success');
    // 仍尝试打开
    expect(openSpy).toHaveBeenCalledWith(longUrl);
  });
});

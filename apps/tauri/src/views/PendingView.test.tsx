import { isAllowedLicense, normalizeLicense, validatePendingDraft } from '../demo/handlers/draftValidation';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import i18n from '../i18n';
import { OFFICIAL_CATEGORIES } from '../utils/appHelper';
import {
  PENDING_EMPTY_DRAFT,
  canonicalDraftId,
  parseIdentifiersText,
  resolvePendingDraftDescription,
  type CustomDraftEntry,
} from './pending/draftModel';
import { chooseMenu, draftEntry, entryToWire, renderPending, row, rowIds } from './pending/pendingTestHarness';
import { selectPendingFilteredCount } from '../app/selectors';
import type { LicenseAllowlistResult, RepoDraft } from '../services/api/catalog';
import {
  PENDING_SECTION_PREFS_STORAGE_KEY,
  PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY,
  getPendingSectionPrefs,
  setPendingSectionPrefs,
} from '../lib/pendingPrefs';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

beforeEach(async () => {
  await i18n.changeLanguage('zh-CN');
});

afterEach(async () => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  await i18n.changeLanguage('zh-CN');
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

/** 当前弹窗内的查询。 */
const dialog = () => within(screen.getByRole('dialog'));
const dialogClosed = () => waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
const type = (label: string, value: string) =>
  fireEvent.change(dialog().getByLabelText(label), { target: { value } });
const clickInDialog = (name: string) => fireEvent.click(dialog().getByRole('button', { name }));
const notice = () => screen.queryByTestId('pending-dialog-notice')?.textContent;

describe('Offline validation fixture behavior', () => {
  // 名单唯一源头为后端；单测以快照形态显式传入，不依赖硬编码。
  const gate: LicenseAllowlistResult = {
    enabled: true,
    allowed: ['MIT', 'ISC', 'Apache-2.0', 'GPL-3.0', 'GPL-3.0+', 'MPL-2.0', 'Unlicense'],
  };

  it('accepts a canonical draft in submit mode with the backend allowlist', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'https://example.com', license: 'MIT' };
    expect(validatePendingDraft(item, 'submit', gate)).toEqual({});
  });

  it('category whitelist parity with backend (submit rejects unknown, allows official 10)', () => {
    const base = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', homepage: 'https://example.com', license: 'MIT' };

    // draft 档放行任意分类
    expect(validatePendingDraft({ ...base, category: 'arbitrary_custom' }, 'draft').category).toBeUndefined();

    // submit 档拒绝非官方分类
    expect(validatePendingDraft({ ...base, category: 'arbitrary_custom' }, 'submit', gate).category).toBe('category_invalid');
    expect(validatePendingDraft({ ...base, category: '' }, 'submit', gate).category).toBe('category_required');

    // 10 个官方分类在 submit 档均通过
    for (const cat of OFFICIAL_CATEGORIES) {
      expect(validatePendingDraft({ ...base, category: cat }, 'submit', gate).category).toBeUndefined();
    }
  });

  it('draft mode only checks identity (backend DraftLenient mirror)', () => {
    // 占位 license / 空 homepage / 不完整字段暂存放行，身份不错即过。
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: '', owner: 'o', repo: 'r', description: '', category: '', homepage: '', license: 'OpenSource' };
    expect(validatePendingDraft(item, 'draft')).toEqual({});
    // 身份错误两档同拦。
    const badId = { ...item, id: 'o/other' };
    expect(validatePendingDraft(badId, 'draft').id).toBe('id_mismatch');
    expect(validatePendingDraft(badId, 'submit', gate).id).toBe('id_mismatch');
  });

  it('rejects mismatched id (must equal lower owner/repo)', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/other', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'https://example.com', license: 'MIT' };
    expect(validatePendingDraft(item, 'submit', gate).id).toBe('id_mismatch');
  });

  it('rejects non-http homepage', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'example.com/no-scheme', license: 'MIT' };
    expect(validatePendingDraft(item, 'submit', gate).homepage).toBe('homepage_scheme');
  });

  it('rejects non-allowlist license in submit mode (D1)', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'https://example.com', license: 'CC-BY-4.0' };
    expect(validatePendingDraft(item, 'submit', gate).license).toBe('license_osi');
    expect(isAllowedLicense('MIT', gate)).toBe(true);
    expect(isAllowedLicense('mit', gate)).toBe(true);
    expect(isAllowedLicense('gpl-3.0+', gate)).toBe(true);
    expect(isAllowedLicense('CC-BY-4.0', gate)).toBe(false);
  });

  it('submit mode normalizes both sides before comparing', () => {
    expect(normalizeLicense('gpl-3.0+')).toBe('GPL-3.0-OR-LATER');
    expect(isAllowedLicense('apache 2.0', gate)).toBe(true);
  });

  it('submit mode without a gate fails closed (never falls back to a baked-in list)', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'https://example.com', license: 'MIT' };
    expect(validatePendingDraft(item, 'submit').license).toBe('license_gate_unavailable');
    expect(validatePendingDraft(item, 'submit', null).license).toBe('license_gate_unavailable');
    expect(isAllowedLicense('MIT', null)).toBe(false);
    expect(isAllowedLicense('MIT', undefined)).toBe(false);
  });

  it('disabled gate permits any non-empty license (backend mirror)', () => {
    const item = { ...PENDING_EMPTY_DRAFT, id: 'o/r', name: 'Demo', owner: 'o', repo: 'r', description: 'd', category: 'dev', homepage: 'https://example.com', license: 'OpenSource' };
    expect(validatePendingDraft(item, 'submit', { enabled: false, allowed: [] }).license).toBeUndefined();
    const empty = { ...item, license: '  ' };
    expect(validatePendingDraft(empty, 'submit', { enabled: false, allowed: [] }).license).toBe('license_required');
  });

  it('canonicalDraftId lowercases owner/repo', () => {
    expect(canonicalDraftId('O', 'R')).toBe('o/r');
  });
});

describe('Sidebar pending nav (discovery group + badge slot)', () => {
  it('renders pending item and marks it active', async () => {
    const { Sidebar } = await import('../components/Sidebar');
    await i18n.changeLanguage('zh-CN');
    const { container } = render(
      <Sidebar
        currentView="pending"
        onSelectView={() => {}}
        onOpenAccount={() => {}}
        pendingCount={2}
      />,
    );
    expect(screen.getByText('收录')).toBeTruthy();
    expect(screen.getByText('2')).toBeTruthy();
    const active = container.querySelector('.nav-item.active');
    expect(active?.textContent).toContain('收录');
  });
});

describe('PendingView 列表行', () => {
  it('没有任何条目时新建入口只在空状态里出现一次', async () => {
    const { container } = await renderPending();
    expect(screen.getByText('暂无草稿')).toBeTruthy();
    expect(container.querySelector('.page-header')?.textContent).not.toContain('新建草稿');
    expect(screen.getByRole('button', { name: '新建草稿' })).toBeTruthy();
  });

  it('一行只有名称、简介、主要动作和更多菜单，没有简介时显示 ID', async () => {
    const blank = draftEntry({ id: 'o/blank' });
    blank.item = { ...blank.item, name: 'Blank', description: '' };
    await renderPending({ entries: [draftEntry({ id: 'o/a' }), blank] });
    const texts = screen.getAllByTestId('pending-row').map((el) =>
      [el.querySelector('.manage-app-name'), el.querySelector('.manage-meta-line')].map((node) => node?.textContent));
    expect(texts).toEqual([['Demo', 'demo'], ['Blank', 'o/blank']]);
    expect(row('o/a').getAllByRole('button').map((el) => el.getAttribute('aria-label') ?? el.textContent)).toEqual([
      'Demo：编辑', '收录进本地', '更多操作',
    ]);
  });

  it('resolvePendingDraftDescription 按语言取主文案、空回退另一语言', () => {
    const item = { description: '中文简介', description_en: 'English desc' };
    expect(resolvePendingDraftDescription(item, 'zh-CN')).toBe('中文简介');
    expect(resolvePendingDraftDescription(item, 'en-US')).toBe('English desc');
    expect(resolvePendingDraftDescription({ description: '  中文  ', description_en: '  ' }, 'en-US')).toBe('中文');
    expect(resolvePendingDraftDescription({ description: '  ', description_en: ' English ' }, 'zh-CN')).toBe('English');
    expect(resolvePendingDraftDescription({ description: '  ', description_en: '  ' }, 'zh-CN')).toBe('');
    expect(resolvePendingDraftDescription({ description: '  ', description_en: '  ' }, 'en-US')).toBe('');
  });


  it('简介随语言切换', async () => {
    const entry = draftEntry({ id: 'o/a' });
    entry.item = { ...entry.item, description: '中文简介', description_en: 'English desc' };
    await renderPending({ entries: [entry] });
    expect(screen.getByText('中文简介')).toBeTruthy();
    await act(async () => { await i18n.changeLanguage('en-US'); });
    expect(screen.getByText('English desc')).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Pending' })).toBeTruthy();
  });

  it.each([
    ['draft', '收录进本地', ['编辑', '删除']],
    ['collected', '提交 Issue', ['填写 Issue 链接', '退回草稿']],
    ['submitted', '查看 Issue', ['退回本地', '删除']],
    ['archived', '查看 Issue', ['复制为新草稿']],
  ] as const)('%s 行的主要动作是「%s」', async (status, primary, menu) => {
    const archived = status === 'archived';
    const url = 'https://github.com/x/y/issues/1';
    await renderPending({
      entries: [draftEntry({ id: 'o/a', status: archived ? 'submitted' : status, archived, pr_url: status === 'draft' ? null : url })],
    });
    if (primary === '查看 Issue') {
      expect(row('o/a').getByRole('link', { name: primary }).getAttribute('href')).toBe(url);
    } else {
      expect(row('o/a').getByRole('button', { name: primary })).toBeTruthy();
    }
    fireEvent.click(row('o/a').getByRole('button', { name: '更多操作' }));
    expect([...document.querySelectorAll('.flyout-item')].map((el) => el.textContent)).toEqual(menu);
  });

  it('收录行菜单按方向键循环，Esc 收起菜单并将焦点还给原行', async () => {
    await renderPending({ entries: [draftEntry({ id: 'o/a', status: 'draft' })] });
    const trigger = row('o/a').getByRole('button', { name: '更多操作' });
    trigger.focus();
    fireEvent.click(trigger);
    const edit = row('o/a').getByRole('button', { name: '编辑' });
    const remove = row('o/a').getByRole('button', { name: '删除' });
    fireEvent.keyDown(trigger, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(remove);
    fireEvent.keyDown(remove, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(edit);
    fireEvent.pointerMove(remove);
    expect(document.activeElement).toBe(remove);
    fireEvent.keyDown(remove, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(edit);
    fireEvent.keyDown(edit, { key: 'Escape' });
    expect(document.activeElement).toBe(trigger);
    expect(trigger.getAttribute('aria-expanded')).toBe('false');
  });

  it('点击草稿行打开编辑弹窗，点击其他行打开应用详情', async () => {
    const onOpenDetail = vi.fn();
    await renderPending({
      entries: [draftEntry({ id: 'o/a' }), draftEntry({ id: 'o/b', status: 'collected' })],
      onOpenDetail,
    });
    fireEvent.click(row('o/a').getByText('Demo'));
    expect(dialog().getByLabelText('名称')).toBeTruthy();
    expect(onOpenDetail).not.toHaveBeenCalled();
    clickInDialog('关闭');
    fireEvent.click(screen.getByTestId('pending-tab-to_submit'));
    fireEvent.click(row('o/b').getByText('Demo'));
    expect(onOpenDetail).toHaveBeenCalledExactlyOnceWith('o/b');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it.each([
    ['draft', '删除', '确认删除', '草稿已删除', null],
    ['collected', '退回草稿', '确认退回', '已退回草稿', 'draft'],
    ['submitted', '退回本地', '确认退回', '已退回本地', 'collected'],
  ] as const)('%s 行%s已落盘时，刷新失败仍按回执更新列表', async (status, action, confirm, done, next) => {
    const onNotify = vi.fn();
    const { backend, store } = await renderPending({
      entries: [draftEntry({ id: 'o/a', status }), draftEntry({ id: 'o/b', status })],
      onNotify,
    });
    backend.listCustomApps.mockRejectedValueOnce(new Error('offline'));
    chooseMenu('o/a', action);
    fireEvent.click(row('o/a').getByRole('button', { name: confirm }));
    await waitFor(() => expect(onNotify).toHaveBeenCalledExactlyOnceWith(
      `${done}：o/a 列表刷新失败：offline`, 'warning',
    ));
    expect(rowIds()).toEqual(['o/b']);
    expect(store().customAppEntries?.find((e) => e.id === 'o/a')?.status ?? null).toBe(next);
    expect(store().localLibrarySummaries.some((app) => app.id === 'o/a')).toBe(next === 'collected');
  });

  it('已提交条目版本过期时重新加载，用户再次确认才按新版本删除', async () => {
    const { backend, store } = await renderPending({
      entries: [draftEntry({ id: 'o/a', status: 'submitted' })],
    });
    const remove = () => {
      chooseMenu('o/a', '删除');
      fireEvent.click(row('o/a').getByRole('button', { name: '确认删除' }));
    };
    backend.rows[0].version_token = 'replacement';
    remove();
    await waitFor(() => expect(store().customAppEntries?.[0].version_token).toBe('replacement'));
    expect(backend.deleteCustomApp).toHaveBeenCalledExactlyOnceWith('o/a', 'original');
    expect(backend.rows).toHaveLength(1);
    expect(row('o/a').queryByRole('button', { name: '确认删除' })).toBeNull();
    remove();
    await waitFor(() => expect(backend.rows).toHaveLength(0));
    expect(backend.deleteCustomApp).toHaveBeenLastCalledWith('o/a', 'replacement');
  });

  it('下架后可确认删除本地归档', async () => {
    const { backend } = await renderPending({
      entries: [draftEntry({ id: 'o/a', archived: true, can_delete_archive: true })],
    });
    chooseMenu('o/a', '删除');
    expect(backend.deleteCustomApp).not.toHaveBeenCalled();
    fireEvent.click(row('o/a').getByRole('button', { name: '确认删除' }));
    await waitFor(() => expect(backend.rows).toHaveLength(0));
  });

  it('删除要再次确认，取消或超时都会还原', async () => {
    const onNotify = vi.fn();
    const { backend } = await renderPending({ entries: [draftEntry({ id: 'o/a' }), draftEntry({ id: 'o/b' })], onNotify });
    chooseMenu('o/a', '删除');
    expect(row('o/a').queryByRole('button', { name: '收录进本地' })).toBeNull();
    fireEvent.click(row('o/a').getByRole('button', { name: '取消' }));
    expect(row('o/a').getByRole('button', { name: '收录进本地' })).toBeTruthy();

    vi.useFakeTimers();
    chooseMenu('o/a', '删除');
    act(() => { vi.advanceTimersByTime(4000); });
    vi.useRealTimers();
    expect(row('o/a').queryByRole('button', { name: '确认删除' })).toBeNull();
    expect(backend.deleteCustomApp).not.toHaveBeenCalled();

    chooseMenu('o/a', '删除');
    fireEvent.click(row('o/a').getByRole('button', { name: '确认删除' }));
    await waitFor(() => expect(rowIds()).toEqual(['o/b']));
    expect(backend.deleteCustomApp).toHaveBeenCalledExactlyOnceWith('o/a', 'original');
    expect(onNotify).toHaveBeenCalledWith('草稿已删除：o/a', 'info');
  });

  it.each([
    ['collected', '退回草稿', 'revertCollectedApp', '已退回草稿：o/a', '退回草稿失败：o/a：db locked', 'to_submit'],
    ['submitted', '退回本地', 'withdrawSubmitted', '已退回本地：o/a', '退回本地失败：o/a：db locked', 'submitted'],
  ] as const)('%s 行「%s」确认后移走，停留在当前分组；失败时原样保留', async (status, label, method, done, failed, tab) => {
    const onNotify = vi.fn();
    const { backend } = await renderPending({
      entries: [draftEntry({ id: 'o/a', status }), draftEntry({ id: 'o/b', status })],
      onNotify,
    });
    backend[method].mockRejectedValueOnce(new Error('db locked'));
    chooseMenu('o/a', label);
    fireEvent.click(row('o/a').getByRole('button', { name: '确认退回' }));
    await waitFor(() => expect(onNotify).toHaveBeenCalledWith(failed, 'error'));
    expect(rowIds()).toEqual(['o/a', 'o/b']);

    chooseMenu('o/a', label);
    fireEvent.click(row('o/a').getByRole('button', { name: '确认退回' }));
    await waitFor(() => expect(onNotify).toHaveBeenCalledWith(done, 'info'));
    expect(rowIds()).toEqual(['o/b']);
    expect(screen.getByTestId(`pending-tab-${tab}`).getAttribute('aria-selected')).toBe('true');
  });

  it('写入期间该行的动作停用，其他行不受影响', async () => {
    const pending = deferred<never>();
    await renderPending({
      entries: [draftEntry({ id: 'o/a' }), draftEntry({ id: 'o/b' })],
      api: { collectLocalApp: () => pending.promise },
    });
    const collect = (id: string) => row(id).getByRole('button', { name: '收录进本地' }) as HTMLButtonElement;
    fireEvent.click(collect('o/a'));
    expect(collect('o/a').disabled).toBe(true);
    expect(collect('o/b').disabled).toBe(false);
    fireEvent.click(screen.getByTestId('pending-tab-to_submit'));
    fireEvent.click(screen.getByTestId('pending-tab-draft'));
    expect(collect('o/a').disabled).toBe(true);
    fireEvent.click(row('o/a').getByText('Demo'));
    expect(screen.queryByRole('dialog')).toBeNull();
    await act(async () => pending.reject(new Error('db locked')));
    expect(collect('o/a').disabled).toBe(false);
    fireEvent.click(row('o/a').getByText('Demo'));
    expect(dialog().getByLabelText('名称')).toBeTruthy();
  });
});

describe('PendingView 在列表里直接收录', () => {
  it('通过校验就收录已保存的内容，不重复写草稿', async () => {
    const onNotify = vi.fn();
    const { backend } = await renderPending({ entries: [draftEntry({ id: 'o/a' }), draftEntry({ id: 'o/b' })], onNotify });
    fireEvent.click(row('o/a').getByRole('button', { name: '收录进本地' }));
    await waitFor(() => expect(onNotify).toHaveBeenCalledWith('已收录进本地：o/a', 'success'));
    expect(backend.validateCustomDraft).toHaveBeenCalledWith(expect.objectContaining({ id: 'o/a' }), true);
    expect(backend.saveCustomApp).not.toHaveBeenCalled();
    expect(rowIds()).toEqual(['o/b']);
    expect(screen.getByTestId('pending-tab-to_submit').textContent).toBe('本地收录 1');
  });

  it('没通过校验时打开编辑弹窗，标出问题并把焦点放到第一个字段', async () => {
    const entry = draftEntry({ id: 'o/a' });
    entry.item = { ...entry.item, description: '', license: '' };
    const { backend } = await renderPending({ entries: [entry] });
    fireEvent.click(row('o/a').getByRole('button', { name: '收录进本地' }));
    expect(await screen.findByTestId('pending-error-description')).toBeTruthy();
    expect(screen.getByTestId('pending-error-license')).toBeTruthy();
    await waitFor(() => expect(notice()).toBe('请先修正标出的字段'));
    expect(document.activeElement).toBe(dialog().getByLabelText('简介'));
    expect(backend.collectLocalApp).not.toHaveBeenCalled();
  });

  it('核心不能校验时提示重试，收录失败时报出原因', async () => {
    const onNotify = vi.fn();
    const { backend } = await renderPending({ entries: [draftEntry({ id: 'o/a' })], onNotify });
    const collect = () => fireEvent.click(row('o/a').getByRole('button', { name: '收录进本地' }));
    backend.validateCustomDraft.mockRejectedValueOnce(new Error('ipc'));
    collect();
    await waitFor(() => expect(onNotify).toHaveBeenLastCalledWith('暂时无法校验草稿，请重试。', 'warning'));
    backend.collectLocalApp.mockRejectedValueOnce(new Error('db locked'));
    collect();
    await waitFor(() => expect(onNotify).toHaveBeenLastCalledWith('收录进本地失败：o/a：db locked', 'error'));
    expect(rowIds()).toEqual(['o/a']);
  });

  it('等待校验时打开了别的草稿，迟到的结果不顶掉正在编辑的内容', async () => {
    const issues = deferred<[{ field: 'license'; code: string }]>();
    await renderPending({
      entries: [draftEntry({ id: 'o/a' }), draftEntry({ id: 'o/b' })],
      api: { validateCustomDraft: () => issues.promise },
    });
    fireEvent.click(row('o/a').getByRole('button', { name: '收录进本地' }));
    chooseMenu('o/b', '编辑');
    type('名称', 'Second edit');
    await act(async () => issues.resolve([{ field: 'license', code: 'license_required' }]));
    expect(dialog().getByDisplayValue('Second edit')).toBeTruthy();
    expect(dialog().getByText('o/b')).toBeTruthy();
    expect(screen.queryByTestId('pending-error-license')).toBeNull();
  });
});

describe('PendingView 编辑弹窗', () => {
  async function openDraft(options: Parameters<typeof renderPending>[0] = {}, id = 'o/a') {
    const view = await renderPending({ entries: [draftEntry({ id })], ...options });
    chooseMenu(id, '编辑');
    return view;
  }

  it('页头随名称更新，仓库不可改，没有改动时不能保存', async () => {
    await openDraft();
    expect(dialog().getByRole('heading', { name: 'Demo' })).toBeTruthy();
    expect(dialog().getByText('o/a')).toBeTruthy();
    expect(dialog().queryByLabelText('仓库名')).toBeNull();
    const save = dialog().getByRole('button', { name: '保存' }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    type('名称', 'Edited');
    expect(dialog().getByRole('heading', { name: 'Edited' })).toBeTruthy();
    expect(save.disabled).toBe(false);
    type('名称', 'Demo');
    expect(save.disabled).toBe(true);
  });

  it('程序标识的空行可忽略，非空行必须包含平台和程序名', () => {
    for (const invalid of ['linux', 'windows:tool.exe', ' =tool', 'linux= , ']) {
      expect(parseIdentifiersText(`macos=Tool\n${invalid}`)).toBeNull();
    }
    expect(parseIdentifiersText(' \n')).toEqual({});
    expect(parseIdentifiersText('Windows=app.exe\nwindows=app-x64.exe')).toEqual({
      windows: ['app.exe', 'app-x64.exe'],
    });
    expect(parseIdentifiersText('Windows = Tool.exe, helper.exe\n\nlinux=tool=v1')).toEqual({
      windows: ['Tool.exe', 'helper.exe'], linux: ['tool=v1'],
    });
  });

  it('未写完的标识符受关闭保护，收起分组后仍会拦住保存和收录', async () => {
    setPendingSectionPrefs({ supplemental: false, runtime: false });
    const entry = draftEntry({ id: 'o/a' });
    entry.item.identifiers = { windows: ['Tool.exe'] };
    const { backend } = await openDraft({ entries: [entry] });
    clickInDialog('平台与标识');
    const before = 'windows=Tool.exe\n';
    for (const partial of ['linux', 'linux:tool']) {
      type('程序标识', before + partial);
      fireEvent.keyDown(window, { key: 'Escape' });
      expect(notice()).toBe('有未保存的修改，再次关闭将放弃');
    }
    clickInDialog('平台与标识');
    type('名称', 'Edited');
    for (const action of ['保存', '收录进本地']) {
      clickInDialog(action);
      await waitFor(() => expect(notice()).toBe('请先修正标出的字段'));
      expect(dialog().getByTestId('pending-error-identifiers').textContent).toContain('linux=tool');
      expect((dialog().getByLabelText('程序标识') as HTMLTextAreaElement).value).toBe(before + 'linux:tool');
    }
    expect(backend.saveCustomApp).not.toHaveBeenCalled();
    expect(backend.collectLocalApp).not.toHaveBeenCalled();
    type('程序标识', before + 'Linux=Tool');
    expect(dialog().queryByTestId('pending-error-identifiers')).toBeNull();
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ name: 'Edited', identifiers: { windows: ['Tool.exe'], linux: ['Tool'] } }), { edit: 'original' },
    );
  });

  it('不编辑标识时保留导入的原始程序名和平台键', async () => {
    const entry = draftEntry({ id: 'o/a' });
    const identifiers = { Windows: ['App, Helper.exe'], windows: ['App.exe'] };
    entry.item.identifiers = identifiers;
    const { backend } = await openDraft({ entries: [entry] });
    type('名称', 'Edited');
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.rows[0].item.identifiers).toEqual(identifiers);
  });

  it('保存后关闭弹窗，保留扫描得到的安装信息', async () => {
    const entry = draftEntry({ id: 'o/a' });
    const scan = { install_dirs: ['App'], publishers: ['Acme'], search_subdirs: ['bin'] };
    Object.assign(entry.item, scan);
    const onNotify = vi.fn();
    const { backend } = await openDraft({ entries: [entry], onNotify });
    type('名称', ' Edited ');
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ id: 'o/a', name: 'Edited', ...scan }), { edit: 'original' },
    );
    expect(onNotify).toHaveBeenCalledExactlyOnceWith('草稿已保存：o/a', 'success');
    expect(row('o/a').getByText('Edited')).toBeTruthy();
  });

  it('保存失败时留在弹窗内说明原因，可以重试', async () => {
    const onNotify = vi.fn();
    const { backend } = await openDraft({ onNotify });
    backend.saveCustomApp.mockRejectedValueOnce(new Error('disk full'));
    type('名称', 'Edited');
    clickInDialog('保存');
    await waitFor(() => expect(notice()).toBe('保存失败：o/a：disk full'));
    expect(onNotify).not.toHaveBeenCalled();
    expect(dialog().getByDisplayValue('Edited')).toBeTruthy();
    clickInDialog('保存');
    await dialogClosed();
  });

  it('保存成功而列表没能刷新时用警告说明', async () => {
    const onNotify = vi.fn();
    const { backend } = await openDraft({ onNotify });
    backend.listCustomApps.mockRejectedValueOnce(new Error('offline'));
    type('名称', 'Edited');
    clickInDialog('保存');
    await dialogClosed();
    expect(onNotify).toHaveBeenCalledExactlyOnceWith('草稿已保存：o/a 列表刷新失败：offline', 'warning');
  });

  it('收录前先保存改动，两步都成功才关闭', async () => {
    const onNotify = vi.fn();
    const { backend } = await openDraft({ onNotify });
    type('版本', 'v2.0.0');
    clickInDialog('收录进本地');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ default_version: 'v2.0.0' }), { edit: 'original' });
    expect(backend.saveCustomApp.mock.invocationCallOrder[0]).toBeLessThan(backend.collectLocalApp.mock.invocationCallOrder[0]);
    expect(onNotify).toHaveBeenCalledExactlyOnceWith('已收录进本地：o/a', 'success');
    expect(screen.getByTestId('pending-tab-to_submit').textContent).toBe('本地收录 1');
  });

  it('改动已保存但收录失败时说明两步的结果，再次收录不重复保存', async () => {
    const { backend } = await openDraft();
    backend.collectLocalApp.mockRejectedValueOnce(new Error('db locked'));
    type('名称', 'Edited');
    clickInDialog('收录进本地');
    await waitFor(() => expect(notice()).toBe('草稿已保存，但收录进本地失败：o/a：db locked'));
    expect((dialog().getByRole('button', { name: '保存' }) as HTMLButtonElement).disabled).toBe(true);
    clickInDialog('收录进本地');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledTimes(1);
  });

  it('保存后收录失败，继续删除绑定刚刚保存的版本', async () => {
    const { backend } = await openDraft();
    backend.collectLocalApp.mockRejectedValueOnce(new Error('db locked'));
    type('名称', 'Edited');
    clickInDialog('收录进本地');
    await waitFor(() => expect(notice()).toContain('db locked'));
    fireEvent.click(dialog().getByTestId('pending-delete'));
    fireEvent.click(dialog().getByTestId('pending-delete'));
    await dialogClosed();
    expect(backend.deleteCustomApp).toHaveBeenCalledWith('o/a', 'saved-original');
  });

  it('收录按严格要求校验，保存只检查仓库；改动一个字段只撤掉它的问题', async () => {
    const { backend } = await openDraft();
    type('名称', '');
    type('协议', '');
    clickInDialog('收录进本地');
    expect(await screen.findByTestId('pending-error-name')).toBeTruthy();
    expect(screen.getByTestId('pending-error-license')).toBeTruthy();
    expect(document.activeElement).toBe(dialog().getByLabelText('名称'));
    expect(backend.saveCustomApp).not.toHaveBeenCalled();
    type('名称', 'Back');
    expect(screen.queryByTestId('pending-error-name')).toBeNull();
    expect(screen.getByTestId('pending-error-license')).toBeTruthy();
    expect(notice()).toBeUndefined();
    clickInDialog('保存');
    await dialogClosed();
  });

  it('写入期间停用整张表单，也不能关闭', async () => {
    const saving = deferred<never>();
    await openDraft({ api: { saveCustomApp: () => saving.promise } });
    type('名称', 'Edited');
    clickInDialog('保存');
    expect(dialog().getByLabelText('名称').closest('fieldset')?.disabled).toBe(true);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.getByRole('dialog')).toBeTruthy();
    await act(async () => saving.reject(new Error('disk full')));
    expect(dialog().getByLabelText('名称').closest('fieldset')?.disabled).toBe(false);
  });

  it('有未保存的改动时，第一次关闭只提醒；继续编辑后重新提醒', async () => {
    const { backend } = await openDraft();
    const escape = () => fireEvent.keyDown(window, { key: 'Escape' });
    type('名称', 'Edited');
    escape();
    expect(notice()).toBe('有未保存的修改，再次关闭将放弃');
    type('名称', 'Edited again');
    expect(notice()).toBeUndefined();
    escape();
    expect(screen.getByRole('dialog')).toBeTruthy();
    clickInDialog('关闭');
    await dialogClosed();
    expect(backend.saveCustomApp).not.toHaveBeenCalled();
    chooseMenu('o/a', '编辑');
    expect(dialog().getByDisplayValue('Demo')).toBeTruthy();
    escape();
    await dialogClosed();
  });

  it('导航离开收录页时保留草稿和关闭提醒', async () => {
    const { rerenderView } = await openDraft();
    type('名称', 'Unsaved');
    rerenderView({ active: false });
    expect(dialog().getByDisplayValue('Unsaved')).toBeTruthy();
    clickInDialog('关闭');
    expect(notice()).toBe('有未保存的修改，再次关闭将放弃');
    clickInDialog('关闭');
    await dialogClosed();
    expect(rowIds()).toEqual([]);
  });

  it('旧弹窗不能覆盖同名新草稿，失败后保留未提交的编辑内容', async () => {
    const { backend } = await openDraft();
    backend.rows[0].version_token = 'replacement';
    backend.rows[0].item.name = 'New name';
    await act(async () => { window.dispatchEvent(new Event('yezi:custom-apps-changed')); });
    type('名称', 'Old edits');
    clickInDialog('保存');
    await waitFor(() => expect(notice()).toContain('保存失败'));
    expect(backend.rows[0].item.name).toBe('New name');
    expect(dialog().getByDisplayValue('Old edits')).toBeTruthy();
  });

  it('旧弹窗不能删除同名新草稿', async () => {
    const { backend } = await openDraft();
    backend.rows[0].version_token = 'replacement';
    await act(async () => { window.dispatchEvent(new Event('yezi:custom-apps-changed')); });
    fireEvent.click(dialog().getByTestId('pending-delete'));
    fireEvent.click(dialog().getByTestId('pending-delete'));
    await waitFor(() => expect(notice()).toContain('删除失败'));
    expect(backend.rows).toHaveLength(1);
  });

  it('删除要再次确认，失败写在弹窗内', async () => {
    const { backend } = await openDraft();
    backend.deleteCustomApp.mockRejectedValueOnce(new Error('db locked'));
    const remove = () => {
      fireEvent.click(dialog().getByTestId('pending-delete'));
      fireEvent.click(dialog().getByTestId('pending-delete'));
    };
    fireEvent.click(dialog().getByTestId('pending-delete'));
    expect(backend.deleteCustomApp).not.toHaveBeenCalled();
    clickInDialog('取消');
    remove();
    await waitFor(() => expect(notice()).toBe('删除失败：o/a：db locked'));
    remove();
    await dialogClosed();
    expect(rowIds()).toEqual([]);
  });

  it('分类从 10 个官方分类里选，一并填好显示名；Esc 只收起菜单', async () => {
    const entry = draftEntry({ id: 'o/a' });
    entry.item = { ...entry.item, category: 'external' };
    const { backend } = await openDraft({ entries: [entry] });
    const trigger = dialog().getByTestId('pending-select-category');
    expect(trigger.textContent).toBe('external');
    fireEvent.click(trigger);
    const options = dialog().getAllByRole('option');
    expect(options).toHaveLength(OFFICIAL_CATEGORIES.length);
    fireEvent.keyDown(options[0], { key: 'Escape' });
    expect(dialog().queryAllByRole('option')).toHaveLength(0);
    fireEvent.click(trigger);
    fireEvent.click(dialog().getByRole('option', { name: '影音视听' }));
    clickInDialog('保存');
    await waitFor(() => expect(backend.saveCustomApp).toHaveBeenCalledWith(
      expect.objectContaining({ category: 'media', category_name: '影音视听' }), { edit: 'original' },
    ));
  });

  it('不常用的字段默认收起，记住展开状态', async () => {
    setPendingSectionPrefs({ supplemental: false, runtime: false });
    await openDraft();
    expect(dialog().queryByLabelText('别名')).toBeNull();
    fireEvent.click(dialog().getByRole('button', { name: '补充信息' }));
    expect(dialog().getByLabelText('别名')).toBeTruthy();
    expect(dialog().queryByLabelText('平台')).toBeNull();
    expect(getPendingSectionPrefs()).toEqual({ supplemental: true, runtime: false });
    clickInDialog('关闭');
    chooseMenu('o/a', '编辑');
    expect(dialog().getByLabelText('别名')).toBeTruthy();
    setPendingSectionPrefs({ supplemental: false, runtime: false });
  });

  it('旧 storage key 兼容迁移读（sectionPrefs）', async () => {
    await i18n.changeLanguage('zh-CN');
    window.localStorage.removeItem(PENDING_SECTION_PREFS_STORAGE_KEY);
    window.localStorage.removeItem(PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY);
    window.localStorage.setItem(
      PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY,
      JSON.stringify({ optional: false, runtime: true }),
    );
    // Local fallback understands the legacy field without falsely recording migration.
    expect(getPendingSectionPrefs()).toEqual({ supplemental: false, runtime: true });
    expect(window.localStorage.getItem(PENDING_SECTION_PREFS_STORAGE_KEY)).toBeNull();
    window.localStorage.removeItem(PENDING_SECTION_PREFS_STORAGE_KEY);
    window.localStorage.removeItem(PENDING_SECTION_PREFS_STORAGE_KEY_LEGACY);
  });

  it('下拉选项底色来自共用输入样式', () => {
    const css = readFileSync(join(process.cwd(), 'src', 'styles', 'components-inputs.css'), 'utf8');
    const optionRule = css.match(/\.select-fluent option\s*\{([^}]*)\}/);
    expect(optionRule?.[1]).toContain('background: var(--bg-surface-flyout)');
    expect(optionRule?.[1]).toContain('color: var(--text-primary)');
  });
});

describe('PendingView 新建草稿', () => {
  async function openRepoDialog(options: Parameters<typeof renderPending>[0] = {}) {
    const view = await renderPending(options);
    fireEvent.click(screen.getByRole('button', { name: '新建草稿' }));
    return view;
  }

  it('填好仓库地址后由核心建好草稿，接着打开编辑弹窗', async () => {
    const { backend } = await openRepoDialog({ entries: [draftEntry({ id: 'o/c', status: 'collected' })] });
    const next = dialog().getByRole('button', { name: '下一步' }) as HTMLButtonElement;
    expect(next.disabled).toBe(true);
    expect(document.activeElement).toBe(dialog().getByLabelText('仓库'));
    type('仓库', 'https://github.com/Acme/Tool');
    fireEvent.submit(dialog().getByLabelText('仓库').closest('form')!);
    expect(await screen.findByRole('heading', { name: 'Demo' })).toBeTruthy();
    expect(backend.draftFromRepo).toHaveBeenCalledExactlyOnceWith('https://github.com/Acme/Tool');
    expect(dialog().getByText('acme/tool')).toBeTruthy();
    expect(notice()).toBe('已存为草稿');
    expect(screen.getByTestId('pending-tab-draft').getAttribute('aria-selected')).toBe('true');
    clickInDialog('关闭');
    await dialogClosed();
    expect(rowIds()).toEqual(['acme/tool']);
  });

  it.each([
    [{ status: 'invalid_repo' }, '请填写 GitHub 仓库地址'],
    [{ status: 'draft_exists', id: 'acme/tool' }, '收录里已有 acme/tool'],
    [{ status: 'cataloged', id: 'acme/tool' }, '应用目录里已有 acme/tool'],
  ] as Array<[RepoDraft, string]>)('结果为 %o 时留在弹窗内说明', async (result, text) => {
    await openRepoDialog({ api: { draftFromRepo: async () => result } });
    type('仓库', 'acme/tool');
    clickInDialog('下一步');
    await waitFor(() => expect(notice()).toBe(text));
    type('仓库', 'acme/other');
    expect(notice()).toBeUndefined();
  });

  it('取不到资料时说明原因，可以带着仓库改为手动填写', async () => {
    await openRepoDialog({ api: { draftFromRepo: async () => { throw new Error('timeout'); } } });
    type('仓库', 'github.com/acme/tool');
    clickInDialog('下一步');
    await waitFor(() => expect(notice()).toBe('获取仓库信息失败：timeout'));
    clickInDialog('手动填写');
    expect(dialog().getByDisplayValue('acme')).toBeTruthy();
    expect(dialog().getByDisplayValue('tool')).toBeTruthy();
  });

  it('获取期间可以关闭弹窗，结果改用轻提示告知，不再打开编辑弹窗', async () => {
    const onNotify = vi.fn();
    const result = deferred<RepoDraft>();
    await openRepoDialog({ onNotify, api: { draftFromRepo: () => result.promise } });
    type('仓库', 'acme/tool');
    clickInDialog('下一步');
    expect(dialog().getByRole('button', { name: '获取中…' })).toBeTruthy();
    clickInDialog('关闭');
    await dialogClosed();
    await act(async () => result.resolve({ status: 'created', entry: entryToWire(draftEntry({ id: 'acme/tool' })) }));
    expect(onNotify).toHaveBeenCalledExactlyOnceWith('已存为收录草稿：acme/tool', 'success');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('从仓库地址切到手动填写时只将 ID 转成小写', async () => {
    const { backend } = await openRepoDialog();
    type('仓库', 'https://github.com/Acme/MyTool');
    clickInDialog('手动填写');
    expect(dialog().getByDisplayValue('Acme')).toBeTruthy();
    expect(dialog().getByDisplayValue('MyTool')).toBeTruthy();
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ id: 'acme/mytool', owner: 'Acme', repo: 'MyTool' }), 'create',
    );
  });

  it('手动填写时由仓库推导 ID，只有保存一个动作', async () => {
    const { backend } = await openRepoDialog();
    clickInDialog('手动填写');
    expect(document.activeElement).toBe(dialog().getByLabelText('仓库所有者'));
    expect(dialog().getByRole('heading', { name: '新建草稿' })).toBeTruthy();
    expect(dialog().queryByRole('button', { name: '收录进本地' })).toBeNull();
    expect(dialog().queryByTestId('pending-delete')).toBeNull();
    clickInDialog('保存');
    expect(await screen.findByTestId('pending-error-owner')).toBeTruthy();
    type('仓库所有者', 'Acme');
    type('仓库名', 'Tool');
    expect(screen.queryByTestId('pending-error-owner')).toBeNull();
    expect(dialog().getByText('acme/tool')).toBeTruthy();
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.saveCustomApp).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ id: 'acme/tool', owner: 'Acme', repo: 'Tool' }), 'create',
    );
    expect(rowIds()).toEqual(['acme/tool']);
  });

  it('只收录 GitHub 仓库，同名条目由核心拒绝并保留输入', async () => {
    const { backend } = await openRepoDialog({ entries: [draftEntry({ id: 'acme/tool' })] });
    clickInDialog('手动填写');
    type('仓库所有者', 'gitlab:team');
    type('仓库名', 'tool');
    clickInDialog('保存');
    expect((await screen.findByTestId('pending-error-owner')).textContent).toContain('仅支持 GitHub');
    type('仓库所有者', 'acme');
    clickInDialog('保存');
    await waitFor(() => expect(notice()).toBe('已存在相同 ID：acme/tool'));
    expect(backend.rows).toHaveLength(1);
    expect(dialog().getByDisplayValue('acme')).toBeTruthy();
  });

  it('归档条目可复制为新草稿：换仓库后另存，不带走安装信息，原条目不变', async () => {
    const archived = draftEntry({ id: 'o/b', archived: true });
    Object.assign(archived.item, { release_repo: 'other/builds', install_dirs: ['App'], publishers: ['Acme'], search_subdirs: ['bin'] });
    const { backend } = await renderPending({ entries: [archived] });
    chooseMenu('o/b', '复制为新草稿');
    expect((dialog().getByLabelText('仓库所有者') as HTMLInputElement).value).toBe('');
    expect((dialog().getByLabelText('仓库名') as HTMLInputElement).value).toBe('');
    type('仓库所有者', 'o');
    type('仓库名', 'copy');
    clickInDialog('保存');
    await dialogClosed();
    expect(backend.rows.map((r) => r.id)).toEqual(['o/b', 'o/copy']);
    expect(backend.rows[1].item).toMatchObject({ install_dirs: [], publishers: [], search_subdirs: [] });
    expect(backend.rows[1].item.release_repo).toBeUndefined();
    expect(archived.item.release_repo).toBe('other/builds');
    expect(rowIds()).toEqual(['o/copy']);
  });
});

describe('PendingView 四个顶层 Tab + 全局设备平台筛选对齐', () => {
  function withPlatforms(entry: CustomDraftEntry, platforms: string[]): CustomDraftEntry {
    return { ...entry, item: { ...entry.item, platforms } };
  }

  function tabTexts(container: HTMLElement): string[] {
    return Array.from(container.querySelectorAll('[role="tab"]')).map((el) => el.textContent ?? '');
  }

  it('renders 4 flat tabs whose badges equal the rendered list length', async () => {
    const entries = [
      draftEntry({ id: 'o/a' }),
      draftEntry({ id: 'o/col', status: 'collected' }),
      draftEntry({ id: 'o/lc', status: 'local_collected' }),
      draftEntry({ id: 'o/b', status: 'submitted', pr_url: 'https://github.com/x/y/pull/1' }),
      draftEntry({ id: 'o/c', archived: true }),
    ];
    const { container } = await renderPending({
      entries,
    });
    expect(tabTexts(container)).toEqual(['草稿 1', '本地收录 2', '提交 1', '归档 1']);
    const expected: Record<string, string[]> = {
      draft: ['o/a'],
      to_submit: ['o/col', 'o/lc'],
      submitted: ['o/b'],
      archived: ['o/c'],
    };
    for (const [id, ids] of Object.entries(expected)) {
      fireEvent.click(screen.getByTestId(`pending-tab-${id}`));
      expect(rowIds()).toEqual(ids);
    }
  });

  it('lands on the first non-empty tab on mount (draft empty → 本地收录)', async () => {
    const entries = [
      draftEntry({ id: 'o/col', status: 'collected' }),
      draftEntry({ id: 'o/lc', status: 'local_collected' }),
      draftEntry({ id: 'o/b', status: 'submitted' }),
    ];
    await renderPending({
      entries,
    });
    expect(screen.getByTestId('pending-tab-to_submit').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('pending-tab-to_submit').textContent).toBe('本地收录 2');
    expect(rowIds()).toEqual(['o/col', 'o/lc']);
  });

  it('lands on the first non-empty tab once entries first arrive', async () => {
    const { backend } = await renderPending({
      entries: [],
    });
    // 后端列表在挂载后才出现条目：经跨视图变更事件重拉
    backend.rows.push(entryToWire(draftEntry({ id: 'o/b', status: 'submitted' })));
    act(() => {
      window.dispatchEvent(new CustomEvent('yezi:custom-apps-changed'));
    });
    await waitFor(() => expect(screen.getByTestId('pending-tab-submitted').getAttribute('aria-selected')).toBe('true'));
    expect(rowIds()).toEqual(['o/b']);
  });

  it('filters tab badges and list by selectedPlatforms and offers a platform reset on filtered-empty tabs', async () => {
    const onResetPlatformFilter = vi.fn();
    const entries = [
      withPlatforms(draftEntry({ id: 'o/win' }), ['windows']),
      withPlatforms(draftEntry({ id: 'o/mac' }), ['macos', 'windows']),
      withPlatforms(draftEntry({ id: 'o/col', status: 'collected' }), ['windows']),
      withPlatforms(draftEntry({ id: 'o/sub', status: 'submitted' }), ['macos']),
      withPlatforms(draftEntry({ id: 'o/arch', archived: true }), []),
    ];
    const { container } = await renderPending({
      entries,
      selectedPlatforms: new Set(['macos']),
      onResetPlatformFilter,
    });
    expect(tabTexts(container)).toEqual(['草稿 1', '本地收录 0', '提交 1', '归档 0']);
    expect(rowIds()).toEqual(['o/mac']);
    fireEvent.click(screen.getByTestId('pending-tab-to_submit'));
    expect(rowIds()).toEqual([]);
    fireEvent.click(screen.getByTestId('pending-platform-reset'));
    expect(onResetPlatformFilter).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId('pending-tab-submitted'));
    expect(rowIds()).toEqual(['o/sub']);
    expect(screen.queryByTestId('pending-platform-reset')).toBeNull();
  });

  it('a truly empty tab shows its own empty copy without the platform reset', async () => {
    await renderPending({
      entries: [draftEntry({ id: 'o/col', status: 'collected' })],
    });
    fireEvent.click(screen.getByTestId('pending-tab-submitted'));
    expect(screen.getByText('暂无已提交应用')).toBeTruthy();
    expect(screen.queryByTestId('pending-platform-reset')).toBeNull();
  });

  it('falls back to the first raw non-empty tab when the platform filter hides everything', async () => {
    const entries = [withPlatforms(draftEntry({ id: 'o/col', status: 'collected' }), ['windows'])];
    await renderPending({
      entries,
      selectedPlatforms: new Set(['linux']),
    });
    expect(screen.getByTestId('pending-tab-to_submit').getAttribute('aria-selected')).toBe('true');
    expect(screen.getByTestId('pending-platform-reset')).toBeTruthy();
  });

  it('reports the platform distribution of the active tab only, independent of the platform selection', async () => {
    const onDisplayPlatformCounts = vi.fn();
    const entries = [
      withPlatforms(draftEntry({ id: 'o/win' }), ['windows']),
      withPlatforms(draftEntry({ id: 'o/both', status: 'collected' }), ['macos', 'windows']),
      withPlatforms(draftEntry({ id: 'o/lib', status: 'submitted' }), []),
      withPlatforms(draftEntry({ id: 'o/arch', archived: true }), ['linux']),
    ];
    await renderPending({
      entries,
      selectedPlatforms: new Set(['macos']),
      onDisplayPlatformCounts,
    });
    fireEvent.click(screen.getByTestId('pending-tab-draft'));
    expect(onDisplayPlatformCounts).toHaveBeenLastCalledWith({
      windows: 1, macos: 0, linux: 0, ios: 0, android: 0, other: 0,
    });
    fireEvent.click(screen.getByTestId('pending-tab-to_submit'));
    expect(onDisplayPlatformCounts).toHaveBeenLastCalledWith({
      windows: 1, macos: 1, linux: 0, ios: 0, android: 0, other: 0,
    });
    fireEvent.click(screen.getByTestId('pending-tab-submitted'));
    expect(onDisplayPlatformCounts).toHaveBeenLastCalledWith({
      windows: 0, macos: 0, linux: 0, ios: 0, android: 0, other: 1,
    });
    fireEvent.click(screen.getByTestId('pending-tab-archived'));
    expect(onDisplayPlatformCounts).toHaveBeenLastCalledWith({
      windows: 0, macos: 0, linux: 1, ios: 0, android: 0, other: 0,
    });
  });

  it('unarchived tab badges sum to the sidebar pending count under the same platform filter', async () => {
    const selected = new Set(['windows']);
    const entries = [
      withPlatforms(draftEntry({ id: 'o/w' }), ['windows']),
      withPlatforms(draftEntry({ id: 'o/m' }), ['macos']),
      withPlatforms(draftEntry({ id: 'o/c', status: 'collected' }), ['windows']),
      withPlatforms(draftEntry({ id: 'o/s', status: 'submitted' }), ['windows', 'linux']),
      withPlatforms(draftEntry({ id: 'o/a', archived: true }), ['windows']),
    ];
    const { container } = await renderPending({
      entries,
      selectedPlatforms: selected,
    });
    const nums = tabTexts(container).map((s) => Number(s.replace(/\D/g, '')));
    expect(nums.slice(0, 3).reduce((a, b) => a + b, 0)).toBe(selectPendingFilteredCount(entries, selected));
    expect(nums).toEqual([1, 1, 1, 1]);
  });
});

it('starts a manual draft without a preselected platform', () => {
  expect(PENDING_EMPTY_DRAFT.platforms).toEqual([]);
});

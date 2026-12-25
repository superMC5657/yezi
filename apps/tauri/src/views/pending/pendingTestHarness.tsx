import { validatePendingDraft } from '../../demo/handlers/draftValidation';
/**
 * 收录页测试装配：挂载真实 `useCustomApps`，在 `tauriApi` 接缝上替换一个内存草稿后端。
 * 只供单测导入（依赖 vitest）。
 */
import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, vi } from 'vitest';
import { tauriApi } from '../../services/api';
import { itemToWire, type DraftEntryWire, type DraftItemWire } from '../../services/custom';
import { DRAFT_ID_CONFLICT } from '../../services/customDraftErrors';
import type { LicenseAllowlistResult, RepoDraft } from '../../services/api/catalog';
import { parseGithubRepo } from '../../services/normalizeId';
import { useCustomApps, type CustomAppsStore } from '../../app/hooks/useCustomApps';
import { usePendingRoute } from '../../app/hooks/usePendingRoute';
import { PendingView } from '../PendingView';
import { PENDING_EMPTY_DRAFT, type CustomDraftEntry } from './draftModel';

type PendingViewProps = React.ComponentProps<typeof PendingView>;
type PendingViewTestProps = Omit<PendingViewProps, 'customApps'>;

type BackendMethod =
  | 'validateCustomDraft'
  | 'saveCustomApp'
  | 'draftFromRepo'
  | 'deleteCustomApp'
  | 'collectLocalApp'
  | 'revertCollectedApp'
  | 'withdrawSubmitted'
  | 'markCustomSubmitted'
  | 'getCustomAppPrUrl'
  | 'getCustomAppPrPayload';

interface PendingHarnessOptions extends PendingViewTestProps {
  entries?: CustomDraftEntry[];
  /**
   * 替换某个后端写/读方法的实现（不再改内存行，等价后端未变更）：用于注入失败、挂起或断言入参。
   */
  api?: Partial<Record<BackendMethod, (...args: never[]) => unknown>>;
  /** 许可名单响应；缺省即请求失败（与非 Tauri 环境一致）。函数形态可自定义延迟/失败/计数。 */
  gate?: LicenseAllowlistResult | (() => Promise<LicenseAllowlistResult>);
  /** 演示站模式：Issue 预填获取缺席。 */
  demoMode?: boolean;
  prUrl?: string;
  prPayload?: string;
}

/** 能通过收录校验的条目，默认是草稿。 */
export function draftEntry(partial: Partial<CustomDraftEntry> & { id: string }): CustomDraftEntry {
  const [owner, repo] = partial.id.split('/');
  return {
    item: {
      ...PENDING_EMPTY_DRAFT,
      id: partial.id,
      name: 'Demo',
      owner,
      repo,
      description: 'demo',
      homepage: 'https://example.com',
    },
    status: 'draft',
    version_token: 'original',
    pr_url: null,
    archived: false,
    ...partial,
  };
}

/** 当前列表里各行的条目 ID，按显示顺序。 */
export function rowIds(): string[] {
  return screen.queryAllByTestId('pending-row')
    .map((row) => row.querySelector('.manage-identity-text')?.getAttribute('title') ?? '');
}

/** 某一行内的查询。 */
export function row(id: string) {
  const element = screen.getAllByTestId('pending-row')
    .find((el) => el.querySelector('.manage-identity-text')?.getAttribute('title') === id);
  if (!element) throw new Error(`没有这一行: ${id}`);
  return within(element);
}

/** 展开某一行的更多菜单并选择一项。 */
export function chooseMenu(id: string, label: string): void {
  fireEvent.click(row(id).getByRole('button', { name: '更多操作' }));
  fireEvent.click(row(id).getByRole('button', { name: label }));
}

export function entryToWire(e: CustomDraftEntry): DraftEntryWire {
  return {
    id: e.id,
    version_token: e.version_token,
    can_delete_archive: e.can_delete_archive,
    item: { ...itemToWire(e.item), id: e.item.id || e.id },
    status: e.status,
    pr_url: e.pr_url ?? null,
    created_at: 0,
    updated_at: e.updated_at ?? 0,
    archived: e.archived,
  };
}

/** 内存草稿后端：每个方法都是 spy，可用 `mockRejectedValueOnce` 注入失败。 */
function installPendingBackend(
  options: Pick<PendingHarnessOptions, 'entries' | 'gate' | 'prUrl' | 'prPayload' | 'api'>,
) {
  const rows: DraftEntryWire[] = (options.entries ?? []).map(entryToWire);
  const find = (id: string): DraftEntryWire => {
    const row = rows.find((r) => r.id === id);
    if (!row) throw new Error(`草稿不存在: ${id}`);
    return row;
  };
  const setStatus = (id: string, status: string, prUrl: string | null) => {
    const row = find(id);
    row.status = status;
    row.pr_url = prUrl;
    return { ...row };
  };
  const gate = options.gate;
  const backend = {
    rows,
    listCustomApps: vi
      .spyOn(tauriApi, 'listCustomApps')
      .mockImplementation(async () => rows.map((r) => ({ ...r, item: { ...r.item } }))),
    saveCustomApp: vi.spyOn(tauriApi, 'saveCustomApp').mockImplementation(async (item: DraftItemWire, intent) => {
      const existing = rows.find((r) => r.id === item.id);
      if (existing) {
        if (intent === 'create') throw new Error(DRAFT_ID_CONFLICT);
        if (intent && (!intent.edit || intent.edit !== existing.version_token)) throw new Error('stale draft');
        existing.version_token = 'saved-' + existing.version_token;
        const { install_dirs, search_subdirs, publishers, stars, forks } = existing.item;
        existing.item = intent
          ? { ...item, install_dirs, search_subdirs, publishers, stars, forks }
          : { ...item };
        return { ...existing };
      }
      if (intent && intent !== 'create') throw new Error('draft not found');
      const created: DraftEntryWire = {
        id: item.id,
        version_token: 'created',
        item: intent === 'create'
          ? { ...item, install_dirs: [], search_subdirs: [], publishers: [], stars: 0, forks: 0 }
          : { ...item },
        status: 'draft',
        pr_url: null,
        created_at: 0,
        updated_at: 0,
        archived: false,
      };
      rows.push(created);
      return { ...created };
    }),
    draftFromRepo: vi.spyOn(tauriApi, 'draftFromRepo').mockImplementation(async (repo: string): Promise<RepoDraft> => {
      const coord = parseGithubRepo(repo);
      if (!coord) return { status: 'invalid_repo' };
      if (rows.some((r) => r.id === coord.id)) return { status: 'draft_exists', id: coord.id };
      const entry = entryToWire(draftEntry({ id: coord.id }));
      rows.push(entry);
      return { status: 'created', entry };
    }),
    deleteCustomApp: vi.spyOn(tauriApi, 'deleteCustomApp').mockImplementation(async (id: string, token: string) => {
      const idx = rows.findIndex((r) => r.id === id && !!token && token === r.version_token && (!r.archived || r.can_delete_archive));
      if (idx >= 0) rows.splice(idx, 1);
      return idx >= 0;
    }),
    collectLocalApp: vi
      .spyOn(tauriApi, 'collectLocalApp')
      .mockImplementation(async (id: string) => setStatus(id, 'collected', find(id).pr_url ?? null)),
    revertCollectedApp: vi
      .spyOn(tauriApi, 'revertCollectedApp')
      .mockImplementation(async (id: string) => setStatus(id, 'draft', null)),
    withdrawSubmitted: vi
      .spyOn(tauriApi, 'withdrawSubmitted')
      .mockImplementation(async (id: string) => setStatus(id, 'collected', null)),
    markCustomSubmitted: vi
      .spyOn(tauriApi, 'markCustomSubmitted')
      .mockImplementation(async (id: string, prUrl: string) => setStatus(id, 'submitted', prUrl)),
    getCustomAppPrUrl: vi
      .spyOn(tauriApi, 'getCustomAppPrUrl')
      .mockImplementation(async (id: string) => options.prUrl ?? `https://github.com/test/catalog/issues/new?title=${id}`),
    getCustomAppPrPayload: vi
      .spyOn(tauriApi, 'getCustomAppPrPayload')
      .mockImplementation(async (id: string) => options.prPayload ?? JSON.stringify({ id })),
    validateCustomDraft: vi.spyOn(tauriApi, 'validateCustomDraft').mockImplementation(async (item, strict) => {
      const current = strict
        ? (typeof gate === 'function' ? await gate() : gate ?? { enabled: false, allowed: [] })
        : undefined;
      const errors = validatePendingDraft({ ...item, homepage: item.homepage ?? '' }, strict ? 'submit' : 'draft', current);
      return Object.entries(errors).map(([field, code]) => ({ field, code })) as Awaited<ReturnType<typeof tauriApi.validateCustomDraft>>;
    }),
    getLicenseAllowlist: vi.spyOn(tauriApi, 'getLicenseAllowlist').mockImplementation(async () => {
      if (typeof gate === 'function') return gate();
      if (gate) return { ...gate, allowed: [...gate.allowed] };
      throw new Error('license allowlist unavailable');
    }),
  };
  for (const [method, impl] of Object.entries(options.api ?? {})) {
    if (impl) (backend[method as BackendMethod] as { mockImplementation: (f: unknown) => unknown }).mockImplementation(impl);
  }
  return backend;
}

type PendingBackend = ReturnType<typeof installPendingBackend>;

/** 等待挂载拉取与许可名单预取落定。 */
async function settleMount(backend: PendingBackend): Promise<void> {
  await waitFor(() => expect(backend.listCustomApps).toHaveBeenCalled());
  await act(async () => {
    await Promise.allSettled(backend.listCustomApps.mock.results.map((r) => r.value));
    await Promise.allSettled(backend.getLicenseAllowlist.mock.results.map((r) => r.value));
  });
}

/** 挂载 `useCustomApps` + `PendingView`，等待首屏列表落定后返回。 */
export async function renderPending(options: PendingHarnessOptions = {}) {
  const { entries, gate, demoMode = false, prUrl, prPayload, api, ...viewProps } = options;
  const backend = installPendingBackend({ entries, gate, prUrl, prPayload, api });
  const latest: { current: CustomAppsStore | null } = { current: null };

  function Harness(props: PendingViewTestProps) {
    const store = useCustomApps({ demoMode });
    latest.current = store;
    const route = usePendingRoute(props.active !== false);
    return route && <PendingView customApps={store} {...props} {...route} />;
  }

  const rendered = render(<Harness {...viewProps} />);
  await settleMount(backend);
  return {
    ...rendered,
    backend,
    store: () => latest.current!,
    rerenderView: (next: PendingViewTestProps) => rendered.rerender(<Harness {...viewProps} {...next} />),
  };
}

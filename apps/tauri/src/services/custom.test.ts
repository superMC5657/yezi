/** `services/custom.ts` 线格式转换与 `moveInToDraft` 接口测试。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppSummary } from '../types';
import { tauriApi } from './api';
import {
  entryFromWire,
  entryToCollectedSummary,
  isCollectedStatus,
  itemToSummary,
  itemToWire,
  moveInToDraft,
  type DraftEntryWire,
  type DraftItem,
  type DraftItemWire,
} from './custom';
import { resolveRemoteIconUrl } from './iconStore';

function wireItem(extra: Partial<DraftItemWire> = {}): DraftItemWire {
  return {
    id: 'acme/atlas',
    name: 'Atlas',
    owner: 'acme',
    repo: 'atlas',
    icon: '',
    icon_bg: '',
    description: 'tool',
    description_en: null,
    category: 'dev',
    category_name: '开发工具',
    aliases: [],
    default_version: 'v0.1.0',
    license: 'MIT',
    stars: 42,
    forks: 7,
    is_verified: false,
    homepage: null,
    install_dirs: [],
    search_subdirs: [],
    publishers: [],
    platforms: ['windows'],
    identifiers: {},
    ...extra,
  };
}

function wireEntry(extra: Partial<DraftEntryWire> = {}): DraftEntryWire {
  return {
    id: 'acme/atlas',
    item: wireItem(),
    status: 'collected',
    pr_url: null,
    created_at: 1,
    updated_at: 2,
    archived: false,
    ...extra,
  };
}

it('preserves alternatives when editing a draft', () => {
  const wire = wireItem({ alternatives: ['acme/other'] });
  expect(itemToWire(entryFromWire(wireEntry({ item: wire })).item).alternatives).toEqual(wire.alternatives);
});

function draftItem(extra: Partial<DraftItem> = {}): DraftItem {
  return { ...entryFromWire(wireEntry()).item, ...extra };
}

function onlineApp(extra: Partial<AppSummary> = {}): AppSummary {
  return {
    id: 'acme/atlas',
    name: 'Atlas',
    owner: 'acme',
    repo: 'atlas',
    icon: '',
    icon_bg: '',
    description: 'Atlas tool',
    stars: 5,
    forks: 1,
    license: 'OpenSource',
    latest_version: 'latest',
    category: 'external',
    category_name: '跨平台开源',
    is_verified: false,
    forge: 'github',
    forge_host: 'github.com',
    homepage: null,
    platforms: [],
    ...extra,
  } as AppSummary;
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('草稿 mappers 与状态判定', () => {
  it('isCollectedStatus 与 resolveRemoteIconUrl 语义守恒', () => {
    expect(isCollectedStatus('collected')).toBe(true);
    expect(isCollectedStatus('local_collected')).toBe(true);
    expect(isCollectedStatus('submitted')).toBe(false);
    expect(isCollectedStatus('draft')).toBe(false);
    expect(resolveRemoteIconUrl({ remote_url: ' https://example.com/a.png ' })).toBe(
      'https://example.com/a.png',
    );
    expect(resolveRemoteIconUrl({ remote_url: 'data:image/png;base64,AAA' })).toBe('');
    expect(resolveRemoteIconUrl(null)).toBe('');
  });

  it('entryFromWire：null 归一空串、local_collected 归一 collected、缺省 updated_at 保留', () => {
    const entry = entryFromWire(wireEntry({ status: 'local_collected' }));
    expect(entry.status).toBe('collected');
    expect(entry.item.description_en).toBe('');
    expect(entry.item.homepage).toBe('');
    expect(entry.item.stars).toBe(42);
    expect(entry.pr_url).toBeNull();
    expect(entry.updated_at).toBe(2);
    expect(entryFromWire(wireEntry({ status: 'submitted' })).status).toBe('submitted');
    expect(entryFromWire(wireEntry({ status: 'draft' })).status).toBe('draft');
    expect(entryFromWire(wireEntry({ status: 'weird' })).status).toBe('draft');
  });

  it('itemToWire：空串归 null、is_verified 恒 false、stars/forks 沿用已有行', () => {
    const wire = itemToWire(
      draftItem({ description_en: '', homepage: '', stars: 3, forks: 1 }),
      { stars: 99, forks: 8 },
    );
    expect(wire.description_en).toBeNull();
    expect(wire.homepage).toBeNull();
    expect(wire.is_verified).toBe(false);
    expect(wire.stars).toBe(99);
    expect(wire.forks).toBe(8);
    expect(itemToWire(draftItem({ stars: 3, forks: 1 })).stars).toBe(3);
  });

  it('往返：领域 → 线格式 → 领域保持业务字段不变', () => {
    const item = draftItem({ description_en: 'tool en', homepage: 'https://example.com' });
    const roundTrip = entryFromWire(wireEntry({ item: itemToWire(item) })).item;
    expect(roundTrip).toEqual(item);
  });

  it('itemToSummary：本地收录黄标字段（source=local + 显式 status）与统一归一化', () => {
    const item = draftItem({ name: '', icon_bg: '', description_en: '' });
    const summary = itemToSummary(item, 'collected');
    expect(summary.id).toBe('acme/atlas');
    expect(summary.name).toBe('acme/atlas');
    expect(summary.icon_bg).toBe('linear-gradient(135deg, #475569, #334155)');
    expect(summary.description_en).toBeUndefined();
    expect(summary.source).toBe('local');
    expect(summary.status).toBe('collected');
    expect(summary.is_verified).toBe(false);
    expect(summary.stars).toBe(42);
    expect(summary.homepage).toBeNull();
    expect(summary.platforms).toEqual(['windows']);
    expect('archived' in summary).toBe(false);
  });

  it('itemToSummary：草稿不是收录（无 source），collected 系与后链路才带黄标来源', () => {
    const item = draftItem();
    const draft = itemToSummary(item, 'draft');
    expect(draft.source).toBeUndefined();
    expect('source' in draft).toBe(false);
    expect(draft.status).toBe('draft');
    expect(itemToSummary(item, 'local_collected').source).toBe('local');
    expect(itemToSummary(item, 'collected').source).toBe('local');
    expect(itemToSummary(item, 'submitted').source).toBe('local');
    expect(itemToSummary(item, 'collected', true).source).toBe('local');
    expect(itemToSummary(item, 'draft', true).source).toBe('local');
  });

  it('itemToSummary：stars/forks 非有限数回退 0，platforms 复制而非共享引用', () => {
    const item = draftItem({ stars: undefined, forks: undefined });
    const summary = itemToSummary(item, 'draft');
    expect(summary.stars).toBe(0);
    expect(summary.forks).toBe(0);
    expect(summary.platforms).not.toBe(item.platforms);
  });

  it('entryToCollectedSummary：与收录页路径共用归一化，并透传 status/archived', () => {
    const item = draftItem({ name: '', icon_bg: '', description_en: '' });
    const entry = { ...entryFromWire(wireEntry({ archived: true })), item };
    const summary = entryToCollectedSummary(entry);
    const pending = itemToSummary(item, entry.status);

    expect({ ...summary, archived: undefined }).toEqual({ ...pending, archived: undefined });
    expect(summary.name).toBe('acme/atlas');
    expect(summary.icon_bg).toBe(pending.icon_bg);
    expect(summary.description_en).toBeUndefined();
    expect(summary.source).toBe('local');
    expect(summary.status).toBe('collected');
    expect(summary.archived).toBe(true);
    expect(summary.is_verified).toBe(false);
    expect(summary.latest_version).toBe('v0.1.0');
    expect(summary.platforms).not.toBe(item.platforms);
  });

  it('added_at 只读投影：item.added_at 优先，缺省按 created_at 取 UTC 日期，写盘剥离', () => {
    // 1767225599 = 2025-12-31T23:59:59Z（东八区已是次日，必须按 UTC 取日）
    const derived = entryFromWire(wireEntry({ created_at: 1767225599 }));
    expect(derived.item.added_at).toBe('2025-12-31');
    expect(entryToCollectedSummary(derived).added_at).toBe('2025-12-31');

    const explicit = entryFromWire(
      wireEntry({ created_at: 1767225599, item: wireItem({ added_at: '2024-03-05' }) }),
    );
    expect(explicit.item.added_at).toBe('2024-03-05');
    expect(entryToCollectedSummary(explicit).added_at).toBe('2024-03-05');

    expect(entryFromWire(wireEntry({ created_at: 0 })).item.added_at).toBeUndefined();
    expect('added_at' in itemToSummary(draftItem({ added_at: undefined }), 'collected')).toBe(false);
    expect('added_at' in itemToWire(explicit.item)).toBe(false);
  });
});

describe('moveInToDraft', () => {
  it('传递原始摘要并使用核心返回的草稿和规范 ID 广播变更', async () => {
    const app = onlineApp({ id: 'Acme/Atlas' });
    const entry = wireEntry({ status: 'draft', item: wireItem({ icon: 'https://example.com/atlas.png' }) });
    const move = vi.spyOn(tauriApi, 'moveInToDraft').mockResolvedValue(entry);
    const dispatch = vi.spyOn(window, 'dispatchEvent');
    expect(await moveInToDraft(app)).toEqual({ ok: true, id: entry.id, item: entry.item });
    expect(move).toHaveBeenCalledExactlyOnceWith(app);
    expect(dispatch).toHaveBeenCalledWith(expect.objectContaining({
      type: 'yezi:custom-apps-changed', detail: { id: entry.id },
    }));
  });

  it('核心拒绝或保存失败时返回错误且不广播', async () => {
    vi.spyOn(tauriApi, 'moveInToDraft').mockRejectedValue(new Error('db locked'));
    const dispatch = vi.spyOn(window, 'dispatchEvent');
    expect(await moveInToDraft(onlineApp({ id: 'Acme/Atlas' }))).toEqual({
      ok: false, id: 'acme/atlas', error: 'db locked',
    });
    expect(dispatch).not.toHaveBeenCalled();
  });
});

import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import '../i18n';
import { AffinityPrivacyRow } from './AffinityPrivacyRow';
import { tauriApi } from '../services/api';

const sourceSwitch = (source: 'local' | 'github') =>
  within(screen.getByTestId(`affinity-source-${source}`)).getByRole('switch');
const sourceOn = (source: 'local' | 'github') => sourceSwitch(source).getAttribute('aria-checked') === 'true';

/** 画像明细默认收起，断言前先展开。 */
const openStats = () =>
  fireEvent.click(within(screen.getByTestId('affinity-privacy-row')).getByRole('button', { name: '展开' }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe('AffinityPrivacyRow 本地推荐画像与隐私数据看板', () => {
  it('正常渲染信号统计、Top 分类与语言，支持独立切换两个信号源开关', async () => {
    const getSummarySpy = vi
      .spyOn(tauriApi, 'getAffinityProfileSummary')
      .mockResolvedValueOnce({
        enabled: true,
        starred_repo_count: 12,
        forked_repo_count: 4,
        owned_repo_count: 3,
        favorites_count: 5,
        watched_count: 2,
        top_categories: [{ category: 'security', weight: 0.91 }],
        top_languages: ['Rust', 'TypeScript'],
        last_synced_at: 1700000500,
      })
      .mockResolvedValueOnce({
        enabled: true,
        local_enabled: true,
        github_enabled: false,
        starred_repo_count: 0,
        forked_repo_count: 0,
        owned_repo_count: 0,
        favorites_count: 5,
        watched_count: 2,
        top_categories: [],
        top_languages: [],
        last_synced_at: null,
      });
    const saveSettingSpy = vi.spyOn(tauriApi, 'saveSetting').mockResolvedValue(true);

    render(<AffinityPrivacyRow />);
    expect(screen.queryByTestId('affinity-privacy-stats')).toBeNull();
    openStats();

    await waitFor(() => {
      expect(screen.getByTestId('affinity-privacy-stats').textContent).toContain('12');
    });
    expect(screen.getByTestId('affinity-privacy-stats').textContent).toContain('4');
    expect(screen.getByTestId('affinity-privacy-top-signals').textContent).toContain('Rust / TypeScript');

    // 两个信号源开关各写各的设置键；旧后端只回 `enabled` 时两者随总开关
    expect(sourceOn('local')).toBe(true);
    expect(sourceOn('github')).toBe(true);
    fireEvent.click(sourceSwitch('github'));
    await waitFor(() => {
      expect(saveSettingSpy).toHaveBeenCalledWith('enable_github_affinity', 'false');
    });
    await waitFor(() => {
      expect(sourceSwitch('local').hasAttribute('disabled')).toBe(false);
    });
    expect(sourceOn('github')).toBe(false);
    fireEvent.click(sourceSwitch('local'));
    await waitFor(() => {
      expect(saveSettingSpy).toHaveBeenCalledWith('enable_local_affinity', 'false');
    });
    expect(getSummarySpy.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it('GitHub 用户信息关闭时同步按钮禁用、GitHub 计数淡化', async () => {
    vi.spyOn(tauriApi, 'getAffinityProfileSummary').mockResolvedValue({
      enabled: true,
      local_enabled: true,
      github_enabled: false,
      starred_repo_count: 7,
      forked_repo_count: 0,
      owned_repo_count: 0,
      favorites_count: 3,
      watched_count: 0,
      top_categories: [],
      top_languages: [],
      last_synced_at: null,
    });
    render(<AffinityPrivacyRow />);
    await waitFor(() => {
      expect(sourceOn('github')).toBe(false);
    });
    expect(sourceOn('local')).toBe(true);
    openStats();
    expect(screen.getByTestId('affinity-sync-btn').hasAttribute('disabled')).toBe(true);
    const stats = screen.getByTestId('affinity-privacy-stats');
    const githubTag = stats.querySelector<HTMLElement>('[data-source="github"]');
    const localTag = stats.querySelector<HTMLElement>('[data-source="local"]');
    expect(githubTag?.style.opacity).toBe('0.5');
    expect(localTag?.style.opacity).toBe('');
  });

  it('旧后端缺少新字段时不渲染新增统计行', async () => {
    vi.spyOn(tauriApi, 'getAffinityProfileSummary').mockResolvedValue({
      enabled: true,
      starred_repo_count: 1,
      forked_repo_count: 0,
      owned_repo_count: 0,
      favorites_count: 0,
      watched_count: 0,
      top_categories: [],
      top_languages: [],
      last_synced_at: null,
    });
    render(<AffinityPrivacyRow />);
    openStats();
    await waitFor(() => {
      expect(screen.getByTestId('affinity-privacy-stats').textContent).toContain('1');
    });
    expect(screen.queryByTestId('affinity-stat-installed')).toBeNull();
    expect(screen.queryByTestId('affinity-clear-feedback-btn')).toBeNull();
    expect(screen.queryByTestId('affinity-interest-seeds')).toBeNull();
  });

  it('展示已装、浏览、搜索、兴趣与反馈；清空反馈需二次确认', async () => {
    vi.spyOn(tauriApi, 'getAffinityProfileSummary').mockResolvedValue({
      enabled: true,
      starred_repo_count: 0,
      forked_repo_count: 0,
      owned_repo_count: 0,
      favorites_count: 0,
      watched_count: 0,
      top_categories: [],
      top_languages: [],
      last_synced_at: null,
      installed_count: 6,
      viewed_count: 9,
      search_query_count: 3,
      interest_seeds: ['dev', 'games'],
      feedback_count: 2,
      signal_count: 20,
    });
    const clearSpy = vi.spyOn(tauriApi, 'clearFeedFeedback').mockResolvedValue(2);
    render(<AffinityPrivacyRow />);
    openStats();
    await waitFor(() => {
      expect(screen.getByTestId('affinity-stat-installed').textContent).toContain('6');
    });
    expect(screen.getByTestId('affinity-stat-viewed').textContent).toContain('9');
    expect(screen.getByTestId('affinity-stat-feedback').textContent).toContain('2');
    expect(screen.getByTestId('affinity-interest-seeds').textContent).toContain('开发工具');

    const btn = screen.getByTestId('affinity-clear-feedback-btn');
    fireEvent.click(btn);
    expect(clearSpy).not.toHaveBeenCalled();
    fireEvent.click(btn);
    await waitFor(() => {
      expect(clearSpy).toHaveBeenCalledTimes(1);
    });
  });

  it('支持重新选择、取消与清空感兴趣的方向', async () => {
    let currentSeeds = ['dev', 'games'];
    const getSummarySpy = vi
      .spyOn(tauriApi, 'getAffinityProfileSummary')
      .mockImplementation(async () => ({
        enabled: true,
        starred_repo_count: 0,
        forked_repo_count: 0,
        owned_repo_count: 0,
        favorites_count: 0,
        watched_count: 0,
        top_categories: [],
        top_languages: [],
        last_synced_at: null,
        interest_seeds: [...currentSeeds],
      }));
    const saveSeedsSpy = vi
      .spyOn(tauriApi, 'saveInterestSeeds')
      .mockImplementation(async (cats) => {
        currentSeeds = [...cats];
      });
    const affinityEvents: Event[] = [];
    const onAffinity = (e: Event) => affinityEvents.push(e);
    window.addEventListener('yezi:affinity-updated', onAffinity);

    try {
      render(<AffinityPrivacyRow />);

      // 平时只列出已选方向，清空收在编辑区里
      expect((await screen.findByTestId('affinity-interest-seeds')).textContent).toBe('开发工具 · 休闲游戏');
      const editBtn = screen.getByTestId('affinity-edit-interests-btn');
      expect(editBtn.getAttribute('aria-label')).toBe('选择方向');
      expect(screen.queryByTestId('affinity-clear-interests-btn')).toBeNull();

      // 展开编辑并验证已选中的方向预填充
      fireEvent.click(editBtn);
      expect(screen.getByTestId('affinity-interest-chip-dev').getAttribute('aria-pressed')).toBe('true');
      expect(screen.getByTestId('affinity-interest-chip-games').getAttribute('aria-pressed')).toBe('true');
      expect(screen.getByTestId('affinity-interest-chip-media').getAttribute('aria-pressed')).toBe('false');

      // 未做变更时保存禁用；取消后不写入
      const saveBtn = screen.getByTestId('affinity-save-interests-btn');
      expect(saveBtn.hasAttribute('disabled')).toBe(true);
      fireEvent.click(screen.getByTestId('affinity-interest-chip-media'));
      expect(saveBtn.hasAttribute('disabled')).toBe(false);
      fireEvent.click(screen.getByTestId('affinity-cancel-interests-btn'));
      expect(screen.queryByTestId('affinity-interests-editor')).toBeNull();
      expect(saveSeedsSpy).not.toHaveBeenCalled();

      // 重新展开，取消 games 并勾选 media，保存新方向
      fireEvent.click(screen.getByTestId('affinity-edit-interests-btn'));
      fireEvent.click(screen.getByTestId('affinity-interest-chip-games'));
      fireEvent.click(screen.getByTestId('affinity-interest-chip-media'));
      fireEvent.click(screen.getByTestId('affinity-save-interests-btn'));

      await waitFor(() => {
        expect(saveSeedsSpy).toHaveBeenCalledWith(['media', 'dev']);
      });
      await waitFor(() => {
        expect(screen.queryByTestId('affinity-interests-editor')).toBeNull();
      });
      expect(screen.getByTestId('affinity-interest-seeds').textContent).toContain('影音视听');
      expect(affinityEvents.length).toBeGreaterThanOrEqual(1);

      // 点击清空按钮直接清除已选方向
      fireEvent.click(screen.getByTestId('affinity-edit-interests-btn'));
      fireEvent.click(screen.getByTestId('affinity-clear-interests-btn'));
      await waitFor(() => {
        expect(saveSeedsSpy).toHaveBeenCalledWith([]);
      });
      await screen.findByTestId('affinity-edit-interests-btn');
      expect(screen.queryByTestId('affinity-interest-seeds')).toBeNull();
      expect(getSummarySpy.mock.calls.length).toBeGreaterThanOrEqual(3);
    } finally {
      window.removeEventListener('yezi:affinity-updated', onAffinity);
    }
  });

  it('保存兴趣方向失败时保留编辑区并提示错误', async () => {
    vi.spyOn(tauriApi, 'getAffinityProfileSummary').mockResolvedValue({
      enabled: true,
      starred_repo_count: 0,
      forked_repo_count: 0,
      owned_repo_count: 0,
      favorites_count: 0,
      watched_count: 0,
      top_categories: [],
      top_languages: [],
      last_synced_at: null,
      interest_seeds: [],
    });
    vi.spyOn(tauriApi, 'saveInterestSeeds').mockRejectedValueOnce(new Error('db write failed'));

    render(<AffinityPrivacyRow />);
    const editBtn = await screen.findByTestId('affinity-edit-interests-btn');
    fireEvent.click(editBtn);
    expect(screen.queryByTestId('affinity-clear-interests-btn')).toBeNull();
    fireEvent.click(screen.getByTestId('affinity-interest-chip-security'));
    fireEvent.click(screen.getByTestId('affinity-save-interests-btn'));

    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain('db write failed');
    });
    expect(screen.getByTestId('affinity-interests-editor')).toBeTruthy();
  });
});

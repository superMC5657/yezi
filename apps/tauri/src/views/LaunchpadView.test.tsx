import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import i18n from '../i18n';
import type { LaunchpadEntry, LaunchpadFeedResponse, LaunchpadPulseItem, OAuthUser } from '../types';
import type { PlatformId } from '../lib/platformFilter';
import { PLATFORM_IDS } from '../lib/platformFilter';
import { sortLaunchpadItems } from './LaunchpadView/sortLaunchpad';
import filterSample from '../../../../tests/fixtures/launchpad-filter.json';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const api = vi.hoisted(() => ({
  getLaunchpadFeed: vi.fn(),
  syncLaunchpadDiscussions: vi.fn(async (): Promise<LaunchpadPulseItem[]> => []),
  repositoryStar: vi.fn(),
  starApp: vi.fn(),
  unstarApp: vi.fn(),
  openUrl: vi.fn(async () => undefined),
  toggleLaunchpadUpvote: vi.fn(),
  getLaunchpadDiscussion: vi.fn(),
  addLaunchpadComment: vi.fn(),
  toggleLaunchpadReaction: vi.fn(),
}));

vi.mock('../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api')>();
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) =>
        prop in api ? api[prop as keyof typeof api] : (target as Record<string | symbol, unknown>)[prop],
    }),
  };
});

import { LaunchpadView } from './LaunchpadView';

const NOW = Date.parse('2027-01-15T00:00:00Z');

function entry(
  id: string,
  opts: Partial<LaunchpadEntry> & { forge?: string; platforms?: string[]; stars?: number } = {},
): LaunchpadEntry {
  const coord = id.includes(':') ? id.split(':')[1] : id;
  const [owner, repo] = coord.split('/');
  const { forge = 'github', platforms = ['windows'], stars = 10, ...rest } = opts;
  return {
    summary: {
      id,
      name: repo,
      owner,
      repo,
      icon: '',
      icon_bg: '',
      description: `${repo} desc`,
      stars,
      forks: 0,
      license: 'MIT',
      latest_version: 'v1.0.0',
      category: 'dev',
      category_name: 'Dev',
      is_verified: false,
      is_cataloged: false,
      forge,
      forge_host: forge === 'github' ? 'github.com' : 'codeberg.org',
      homepage: null,
      platforms,
    },
    maker_note: `${repo} 中文自荐`,
    maker_note_en: `${repo} english pitch`,
    maker: { login: owner, avatar_url: '', html_url: `https://codeberg.org/${owner}` },
    launched_at: '2027-01-10T00:00:00Z',
    stars_7d_delta: 0,
    discussion_repo: 'superMC5657/yezi-launchpad',
    discussion_number: 1,
    discussion_node_id: 'D_1',
    discussion_url: 'https://github.com/superMC5657/yezi-launchpad/discussions/' + (opts.discussion_number ?? 1),
    discussion_comments_count: 0,
    discussion_upvotes: 0,
    is_pinned: false,
    viewer_has_starred: false,
    ...rest,
  };
}

function feed(spotlight: LaunchpadEntry[], items: LaunchpadEntry[]): LaunchpadFeedResponse {
  return {
    spotlight,
    items,
    discussions_repo: 'superMC5657/yezi-launchpad',
    submit_issue_url: 'https://github.com/x/issues/new',
    submit_web_url: 'https://yezi-webx.pages.dev/launchpad/submit',
    is_stale: false,
  };
}

const user: OAuthUser = { login: 'me', has_list_scope: true, is_expired: false };

function renderView(overrides: Partial<React.ComponentProps<typeof LaunchpadView>> = {}) {
  const props = {
    selectedPlatforms: new Set<PlatformId>(PLATFORM_IDS),
    installedIds: new Set<string>(),
    oauthUser: user as OAuthUser | null,
    onOpenDetail: vi.fn(),
    onQuickInstall: vi.fn(),
    onOpenDeveloper: vi.fn(),
    onOpenAccount: vi.fn(),
    onResetPlatformFilter: vi.fn(),
    onDisplayPlatformCounts: vi.fn(),
    ...overrides,
  };
  const r = render(<LaunchpadView {...props} />);
  return { ...r, props };
}

function gridOrder(): string[] {
  const grid = screen.getByTestId('launchpad-grid');
  return Array.from(grid.querySelectorAll('[data-launchpad-id]')).map((el) => el.getAttribute('data-launchpad-id')!);
}

const titleBadge = () => document.querySelector('.page-title .count-badge')?.textContent;

beforeEach(async () => {
  vi.clearAllMocks();
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => cleanup());

describe('LaunchpadView', () => {
  it('置顶卡带「置顶推荐」标签与自荐语，排在同一网格最前且不重复', async () => {
    const pinned = entry('acme/hyper', { is_pinned: true, pin_tier: 'sponsor' });
    const latest = entry('b/two', { launched_at: '2027-01-14T00:00:00Z' });
    const active = entry('c/three', { discussion_comments_count: 100 });
    api.getLaunchpadFeed.mockResolvedValue(feed([pinned], [latest, active]));
    renderView();
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    expect(within(card).getByText('置顶推荐').className).toBe('status-tag');
    expect(within(card).getByText('hyper 中文自荐')).toBeTruthy();
    expect(screen.getAllByTestId('launchpad-card-acme/hyper')).toHaveLength(1);
    expect(gridOrder()[0]).toBe('acme/hyper');
    fireEvent.click(screen.getByRole('tab', { name: '最新上架' }));
    expect(gridOrder()).toEqual(['acme/hyper', 'b/two', 'c/three']);
    fireEvent.click(screen.getByRole('tab', { name: '讨论热度' }));
    expect(gridOrder()).toEqual(['acme/hyper', 'c/three', 'b/two']);
    expect(titleBadge()).toBe('3');
    expect(document.querySelectorAll('.launchpad-view .section-title')).toHaveLength(0);
  });

  it('页头的搜索地标仅包含广场搜索控件', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
    renderView();
    const input = await screen.findByRole('textbox', { name: '搜索作品或作者' });
    const search = screen.getByRole('search', { name: '广场' });
    expect(search.closest('.page-header')).toBeTruthy();
    expect(search.contains(input)).toBe(true);
    expect(within(search).queryByRole('button', { name: '刷新' })).toBeNull();
    fireEvent.change(input, { target: { value: 'missing' } });
    expect(titleBadge()).toBe('0');
    fireEvent.click(within(search).getByRole('button'));
    expect(titleBadge()).toBe('1');
  });

  it('三档排序重排新品流且不改变集合大小', async () => {
    const fresh = entry('a/fresh', { launched_at: '2027-01-14T00:00:00Z' });
    const talked = entry('b/talked', { launched_at: '2027-01-01T00:00:00Z', discussion_comments_count: 40, discussion_upvotes: 5 });
    const starry = entry('c/starry', { launched_at: '2027-01-14T00:00:00Z', stars: 900 });
    api.getLaunchpadFeed.mockResolvedValue(feed([], [fresh, talked, starry]));
    renderView();
    await screen.findByTestId('launchpad-card-a/fresh');
    fireEvent.click(screen.getByRole('tab', { name: '最新上架' }));
    expect(gridOrder()).toEqual(['c/starry', 'a/fresh', 'b/talked']);
    fireEvent.click(screen.getByRole('tab', { name: '讨论热度' }));
    expect(gridOrder()[0]).toBe('b/talked');
    expect(gridOrder()).toHaveLength(3);
  });

  it('点击作者头像呼起开发者画像（非 GitHub 源走外链）', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([], [entry('acme/hyper'), entry('codeberg:pix/palette', { forge: 'codeberg' })]),
    );
    const { props } = renderView();
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    fireEvent.click(within(card).getByRole('button', { name: '查看 @acme 的主页' }));
    expect(props.onOpenDeveloper).toHaveBeenCalledWith('acme');
    expect(props.onOpenDetail).not.toHaveBeenCalled();

    const cb = screen.getByTestId('launchpad-card-codeberg:pix/palette');
    fireEvent.click(within(cb).getByRole('button', { name: '查看 @pix 的主页' }));
    expect(api.openUrl).toHaveBeenCalledWith('https://codeberg.org/pix');
  });

  it('GitHub 源一键 Star / 取消 Star 更新星数；Codeberg 源无 Star 写按钮、外链走 openUrl', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([], [entry('acme/hyper', { stars: 10 }), entry('codeberg:pix/palette', { forge: 'codeberg', stars: 5 })]),
    );
    api.repositoryStar.mockResolvedValueOnce({ starred: true, stars: 173 }).mockResolvedValueOnce({ starred: false, stars: 67 });
    renderView();
    const star = await screen.findByTestId('launchpad-star-acme/hyper');
    await act(async () => {
      fireEvent.click(star);
    });
    expect(api.repositoryStar).toHaveBeenCalledWith('acme/hyper', true);
    await waitFor(() => expect(screen.getByTestId('launchpad-star-acme/hyper').textContent).toContain('173'));
    await act(async () => {
      fireEvent.click(screen.getByTestId('launchpad-star-acme/hyper'));
    });
    expect(api.repositoryStar).toHaveBeenCalledWith('acme/hyper', false);
    await waitFor(() => expect(screen.getByTestId('launchpad-star-acme/hyper').textContent).toContain('67'));

    expect(screen.queryByTestId('launchpad-star-codeberg:pix/palette')).toBeNull();
    fireEvent.click(screen.getByTestId('launchpad-source-codeberg:pix/palette'));
    expect(api.openUrl).toHaveBeenCalledWith('https://codeberg.org/pix/palette');
  });

  it('自建 GitLab 源链接保留单标签主机标记和完整子组路径', async () => {
    const id = 'gitlab:office./team/sub/tool';
    const item = entry(id, { forge: 'gitlab' });
    Object.assign(item.summary, { forge_host: 'office', owner: 'team/sub', repo: 'tool' });
    api.getLaunchpadFeed.mockResolvedValue(feed([], [item]));
    renderView();
    fireEvent.click(await screen.findByTestId('launchpad-source-' + id));
    expect(api.openUrl).toHaveBeenCalledWith('https://office./team/sub/tool');
  });

  it('未登录点击 Star 不发写请求并引导账号设置', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
    const { props } = renderView({ oauthUser: null });
    fireEvent.click(await screen.findByTestId('launchpad-star-acme/hyper'));
    expect(api.repositoryStar).not.toHaveBeenCalled();
    expect(props.onOpenAccount).toHaveBeenCalled();
  });

  it('空选择隐藏未决平台的置顶行和普通行', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([entry('a/pinned', { is_pinned: true, platforms: [] })], [entry('b/pending', { platforms: [] })]),
    );
    renderView({ selectedPlatforms: new Set<PlatformId>() });
    await screen.findByRole('button', { name: '重置设备筛选' });
    expect(screen.queryByTestId('launchpad-star-a/pinned')).toBeNull();
    expect(screen.queryByTestId('launchpad-star-b/pending')).toBeNull();
  });

  it('缺图标时显示首字母，不沿用其他列表按仓库选择的图标', async () => {
    const { admitIconHit } = await import('../services/iconStore');
    const row = entry('test/no-icon');
    admitIconHit({ id: row.summary.id, icon: 'data:image/png;base64,QUJD', level: 2 });
    api.getLaunchpadFeed.mockResolvedValue(feed([], [row]));
    const { container } = renderView({});
    await screen.findByTestId('launchpad-star-test/no-icon');
    expect(container.querySelector('.app-icon-fallback-badge')?.textContent).toBe('NO');
  });

  it('空平台落定为其他并计入侧栏', async () => {
    const row = entry('test/no-platform', { platforms: [] });
    api.getLaunchpadFeed.mockResolvedValue(feed([], [row]));
    const onDisplayPlatformCounts = vi.fn();
    const { container } = renderView({ selectedPlatforms: new Set<PlatformId>(['other']), onDisplayPlatformCounts });
    await screen.findByTestId('launchpad-star-test/no-platform');
    expect(container.querySelector('.launchpad-platform-skeleton')).toBeNull();
    expect(onDisplayPlatformCounts.mock.calls.at(-1)?.[0].other).toBe(1);
  });

  it('未声明平台的作品不会出现在 Windows 筛选结果中', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('a/empty', { platforms: [] })]));
    renderView({ selectedPlatforms: new Set<PlatformId>(['windows']) });
    await screen.findByRole('button', { name: '重置设备筛选' });
    expect(screen.queryByTestId('launchpad-star-a/empty')).toBeNull();
  });

  it('平台筛空时渲染 FilterEmptyState，侧栏上报全量未裁剪分布', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([entry('a/win', { is_pinned: true, platforms: ['windows'] })], [entry('b/mac', { platforms: ['macos'] })]),
    );
    const onDisplayPlatformCounts = vi.fn();
    const { props } = renderView({ selectedPlatforms: new Set<PlatformId>(['linux']), onDisplayPlatformCounts });
    const reset = await screen.findByRole('button', { name: '重置设备筛选' });
    fireEvent.click(reset);
    expect(props.onResetPlatformFilter).toHaveBeenCalled();
    await waitFor(() => expect(onDisplayPlatformCounts).toHaveBeenCalled());
    const counts = onDisplayPlatformCounts.mock.calls.at(-1)?.[0] as Record<string, number>;
    expect(counts.windows).toBe(1);
    expect(counts.macos).toBe(1);
    expect(counts.linux).toBe(0);
  });

  it('英文界面优先展示 maker_note_en 且无残留中文', async () => {
    await i18n.changeLanguage('en-US');
    api.getLaunchpadFeed.mockResolvedValue(feed([entry('acme/hyper', { is_pinned: true })], [entry('b/two')]));
    renderView();
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    expect(within(card).getByText('hyper english pitch')).toBeTruthy();
    expect(within(card).getByText('Spotlight')).toBeTruthy();
    const text = document.querySelector('.launchpad-view')!.textContent ?? '';
    expect(text).not.toMatch(/[一-鿿]/);
  });

  it('网络失败且无缓存时展示重试', async () => {
    api.getLaunchpadFeed.mockRejectedValueOnce(new Error('offline'));
    api.getLaunchpadFeed.mockResolvedValueOnce(feed([], [entry('acme/hyper')]));
    renderView();
    fireEvent.click(await screen.findByRole('button', { name: '重试' }));
    expect(await screen.findByTestId('launchpad-card-acme/hyper')).toBeTruthy();
    expect(api.getLaunchpadFeed).toHaveBeenLastCalledWith(true);
  });

  it('刷新期间保留旧卡片并隐藏数量，失败后不显示旧数量或零值', async () => {
    let fail!: (error: Error) => void;
    api.getLaunchpadFeed
      .mockResolvedValueOnce(feed([], [entry('acme/hyper')]))
      .mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }));
    renderView();
    await screen.findByTestId('launchpad-card-acme/hyper');
    expect(titleBadge()).toBe('1');
    fireEvent.click(screen.getByRole('button', { name: '刷新' }));
    expect(screen.getByTestId('launchpad-card-acme/hyper')).toBeTruthy();
    expect(titleBadge()).toBeUndefined();
    await act(async () => fail(new Error('offline')));
    expect(screen.getByRole('button', { name: '重试' })).toBeTruthy();
    expect(titleBadge()).toBeUndefined();
  });

  it('离线快照展示提示条但不阻断浏览', async () => {
    api.getLaunchpadFeed.mockResolvedValue({ ...feed([], [entry('acme/hyper')]), is_stale: true });
    renderView();
    expect(await screen.findByTestId('launchpad-card-acme/hyper')).toBeTruthy();
    expect(screen.getByRole('status').textContent).toContain('离线缓存');
  });

  it('登录态在卡片上顶帖并回写计数', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper', { discussion_upvotes: 3 })]));
    api.toggleLaunchpadUpvote.mockResolvedValue({ subject_id: 'D_1', upvote_count: 4, viewer_has_upvoted: true, mode: 'upvote' });
    renderView();
    const btn = await screen.findByTestId('launchpad-upvote-acme/hyper');
    expect(btn.querySelector('svg')?.getAttribute('fill')).toBe('none');
    await act(async () => {
      fireEvent.click(btn);
    });
    expect(api.toggleLaunchpadUpvote).toHaveBeenCalledWith({
      discussionRepo: 'superMC5657/yezi-launchpad',
      discussionNumber: 1,
      subjectId: 'D_1',
      currentlyUpvoted: false,
    });
    await waitFor(() => expect(screen.getByTestId('launchpad-upvote-acme/hyper').textContent).toBe('4'));
    expect(screen.getByTestId('launchpad-upvote-acme/hyper').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('launchpad-upvote-acme/hyper').querySelector('svg')?.getAttribute('fill')).toBe('currentColor');
  });

  it.each(['', 'https://example.com/forum'])('没有绑定讨论时保留顶帖和评论按钮，只转交有效外链 %s', async (url) => {
    const { handleGetLaunchpadFeed } = await import('../demo/handlers/launchpad');
    const note = handleGetLaunchpadFeed({}).spotlight.find((e) => e.summary.name === 'NoteFlow')!;
    api.getLaunchpadFeed.mockResolvedValue(feed([{ ...note, discussion_url: url }], []));
    const { props } = renderView();
    fireEvent.click(await screen.findByTestId('launchpad-upvote-' + note.summary.id));
    fireEvent.click(screen.getByTestId('launchpad-discussion-' + note.summary.id));
    expect(api.toggleLaunchpadUpvote).not.toHaveBeenCalled();
    expect(api.getLaunchpadDiscussion).not.toHaveBeenCalled();
    expect(api.openUrl.mock.calls).toEqual(url ? [[url], [url]] : []);
    expect(props.onOpenDetail).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId('launchpad-card-' + note.summary.id));
    expect(props.onOpenDetail).toHaveBeenCalledWith(note.summary.id);
    expect(api.getLaunchpadDiscussion).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('点击卡片默认打开讨论弹窗，详情从讨论内跳转；无讨论绑定的卡片直接打开详情', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([], [entry('acme/hyper'), entry('solo/tool', { discussion_number: 0, discussion_repo: '' })]),
    );
    api.getLaunchpadDiscussion.mockResolvedValue({
      id: 'D_1',
      number: 1,
      title: 'hyper',
      body: 'post body',
      url: 'https://github.com/superMC5657/yezi-launchpad/discussions/1',
      created_at: '2027-01-10T00:00:00Z',
      locked: false,
      closed: false,
      author: { login: 'yezi-bot', avatar_url: '', html_url: '' },
      category_name: 'Launches',
      upvote_count: 0,
      viewer_has_upvoted: false,
      viewer_can_upvote: true,
      viewer_can_comment: true,
      auth_required_for_write: false,
      comments_total: 0,
      has_next_page: false,
      end_cursor: null,
      comments: [],
      is_stale: false,
    });
    const { props } = renderView();
    fireEvent.click(await screen.findByTestId('launchpad-card-acme/hyper'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.className).toContain('launchpad-discussion-modal');
    expect(props.onOpenDetail).not.toHaveBeenCalled();
    fireEvent.click(within(dialog).getByTestId('launchpad-open-detail'));
    expect(props.onOpenDetail).toHaveBeenCalledWith('acme/hyper');
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    fireEvent.click(screen.getByTestId('launchpad-card-solo/tool'));
    expect(props.onOpenDetail).toHaveBeenLastCalledWith('solo/tool');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('社区邀请仅出现在对应项目的讨论头部，不依赖登录或 GitHub 讨论加载成功', async () => {
    const qq = 'https://qm.qq.com/q/Test_1';
    const discord = 'https://discord.gg/Test-2';
    api.getLaunchpadFeed.mockResolvedValue(feed(
      [entry('acme/hyper', { is_pinned: true, qq_group_url: qq, discord_invite_url: discord })],
      [entry('solo/tool', { discussion_number: 2, discord_invite_url: discord }), entry('old/app', { discussion_number: 3 })],
    ));
    let fail!: (error: Error) => void;
    api.getLaunchpadDiscussion
      .mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }))
      .mockRejectedValue(new Error('offline'));
    const { props } = renderView({ oauthUser: null });
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    expect(screen.queryByText(/加入 QQ 群|加入 Discord/)).toBeNull();
    fireEvent.click(card);
    const modal = await screen.findByRole('dialog');
    const header = within(modal.querySelector('header')!);
    expect(api.openUrl).not.toHaveBeenCalled();
    fireEvent.click(header.getByRole('button', { name: '加入 QQ 群' }));
    expect(api.openUrl).toHaveBeenCalledWith(qq);
    await act(async () => fail(new Error('offline')));
    expect(await within(modal).findByText(/offline/)).toBeTruthy();
    fireEvent.click(header.getByRole('button', { name: '加入 Discord' }));
    expect(api.openUrl).toHaveBeenLastCalledWith(discord);
    expect(header.getByRole('button', { name: '在 GitHub 打开' })).toBeTruthy();
    expect(props.onOpenDetail).not.toHaveBeenCalled();
    expect(props.onOpenAccount).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: 'Escape' });
    await act(async () => { await i18n.changeLanguage('en-US'); });
    fireEvent.click(screen.getByTestId('launchpad-card-solo/tool'));
    expect(await screen.findByRole('button', { name: 'Join Discord' })).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Join QQ group' })).toBeNull();
    fireEvent.keyDown(window, { key: 'Escape' });
    fireEvent.click(screen.getByTestId('launchpad-card-old/app'));
    await screen.findByRole('dialog');
    expect(screen.queryByText(/Join QQ group|Join Discord/)).toBeNull();
  });

  it('已上架项目不换 ID 或讨论，刷新广场即可补充或撤回邀请', async () => {
    const app = entry('acme/existing');
    const qq = { qq_group_url: 'https://qm.qq.com/q/Test_1' };
    const discord = { discord_invite_url: 'https://discord.com/invite/Test-2' };
    const versions: Partial<LaunchpadEntry>[] = [{}, qq, { ...qq, ...discord }, discord, {}];
    for (const fields of versions) api.getLaunchpadFeed.mockResolvedValueOnce(feed([], [{ ...app, ...fields }]));
    api.getLaunchpadDiscussion.mockRejectedValue(new Error('offline'));
    renderView({ oauthUser: null });

    for (const [index, fields] of versions.entries()) {
      if (index > 0) {
        await act(async () => { fireEvent.click(screen.getByRole('button', { name: '刷新' })); });
        expect(api.getLaunchpadFeed).toHaveBeenLastCalledWith(true);
      }
      fireEvent.click(await screen.findByTestId('launchpad-card-acme/existing'));
      const modal = within(await screen.findByRole('dialog'));
      await modal.findByText(/offline/);
      expect(modal.queryByRole('button', { name: '加入 QQ 群' })?.title).toBe(fields.qq_group_url);
      expect(modal.queryByRole('button', { name: '加入 Discord' })?.title).toBe(fields.discord_invite_url);
      fireEvent.keyDown(window, { key: 'Escape' });
    }
  });

  it('分页统计不可用时，30 行和发帖回执都不把历史占位 0 变成总数 1', async () => {
    const comment = (id: string) => ({
      id, body: id, created_at: '', author_association: 'NONE', upvote_count: 0,
      viewer_has_upvoted: false, replies: [],
    });
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper', { discussion_comments_count: 0 })]));
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([{
      id: 'acme/hyper', discussion_repo: 'superMC5657/yezi-launchpad', discussion_number: 1,
      comments_unavailable: true,
    }]);
    api.getLaunchpadDiscussion.mockResolvedValueOnce({
      id: 'D_1', number: 1, title: 'Hyper', body: '', created_at: '', locked: false, closed: false,
      upvote_count: 7, viewer_has_upvoted: false, viewer_can_upvote: true, viewer_can_comment: true,
      auth_required_for_write: false, comments_total: null, has_next_page: true, end_cursor: 'after-30',
      comments: Array.from({ length: 30 }, (_, i) => comment('DC_' + i)),
    });
    api.addLaunchpadComment.mockResolvedValueOnce(comment('DC_new'));
    renderView();
    const open = await screen.findByTestId('launchpad-discussion-acme/hyper');
    await waitFor(() => expect(open.textContent).toBe('–'));
    fireEvent.click(open);
    await screen.findByTestId('launchpad-comment-DC_29');
    fireEvent.change(screen.getByTestId('launchpad-comment-input'), { target: { value: 'hi' } });
    fireEvent.click(screen.getByTestId('launchpad-comment-send'));
    await screen.findByTestId('launchpad-comment-DC_new');
    expect(document.querySelector('.launchpad-comments-title')?.textContent).not.toMatch(/[0-9]/);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.getByTestId('launchpad-discussion-acme/hyper').textContent).toBe('–');
  });

  it('打开讨论弹窗拿到最新 discussions 数据后同步更新卡片顶帖数、已顶态与评论数', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed([], [entry('acme/hyper', { discussion_upvotes: 0, discussion_comments_count: 0 })]),
    );
    api.getLaunchpadDiscussion.mockResolvedValue({
      id: 'D_1',
      number: 1,
      title: 'HyperTerm',
      body: 'hello',
      url: 'https://github.com/superMC5657/yezi-launchpad/discussions/1',
      created_at: '2027-01-10T00:00:00Z',
      locked: false,
      closed: false,
      author: { login: 'acme', avatar_url: '', html_url: '' },
      category_name: 'Launches',
      upvote_count: 7,
      viewer_has_upvoted: true,
      viewer_can_upvote: true,
      viewer_can_comment: true,
      auth_required_for_write: false,
      comments_total: 4,
      has_next_page: false,
      end_cursor: null,
      comments: [],
      is_stale: false,
    });
    renderView();
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    expect(within(card).getByTestId('launchpad-upvote-acme/hyper').textContent).toBe('0');
    expect(within(card).getByTestId('launchpad-discussion-acme/hyper').textContent).toBe('0');

    fireEvent.click(within(card).getByTestId('launchpad-discussion-acme/hyper'));
    await screen.findByRole('dialog');
    await waitFor(() => expect(screen.getByTestId('launchpad-discussion-upvote').textContent).toBe('7'));
    fireEvent.keyDown(window, { key: 'Escape' });

    expect(screen.getByTestId('launchpad-upvote-acme/hyper').textContent).toBe('7');
    expect(screen.getByTestId('launchpad-upvote-acme/hyper').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('launchpad-discussion-acme/hyper').textContent).toBe('4');
  });

  it('进入广场时自动根据 syncLaunchpadDiscussions 刷新卡片计数/已顶态/星数，且数据库水合的已顶态跨重启保留', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed(
        [],
        [
          entry('supermc5657/z-viewer', {
            stars: 0,
            discussion_number: 3,
            discussion_upvotes: 0,
            discussion_comments_count: 0,
            viewer_has_upvoted: false,
          }),
        ],
      ),
    );
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([
      {
        id: 'supermc5657/z-viewer',
        discussion_repo: 'superMC5657/yezi-launchpad',
        discussion_number: 3,
        discussion_node_id: 'D_3',
        discussion_upvotes: 6,
        discussion_comments_count: 2,
        viewer_has_upvoted: true,
        stars: 12,
        latest_version: 'v0.3.3',
        viewer_has_starred: true,
      },
    ]);

    const first = renderView();
    await waitFor(() =>
      expect(screen.getByTestId('launchpad-upvote-supermc5657/z-viewer').textContent).toBe('6'),
    );
    expect(api.syncLaunchpadDiscussions).toHaveBeenCalledWith(false);
    expect(screen.getByTestId('launchpad-upvote-supermc5657/z-viewer').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('launchpad-discussion-supermc5657/z-viewer').textContent).toBe('2');
    expect(screen.getByTestId('launchpad-star-supermc5657/z-viewer').textContent).toContain('12');
    expect(screen.getByTestId('launchpad-star-supermc5657/z-viewer').getAttribute('aria-pressed')).toBe('true');
    first.unmount();

    // 模拟重启应用后数据库直接水合出已保存的 viewer_has_upvoted / 计数（离线时 sync 返回空）
    api.getLaunchpadFeed.mockResolvedValueOnce(
      feed(
        [],
        [
          entry('supermc5657/z-viewer', {
            stars: 12,
            discussion_number: 3,
            discussion_node_id: 'D_3',
            discussion_upvotes: 6,
            discussion_comments_count: 2,
            viewer_has_upvoted: true,
            viewer_has_starred: true,
          }),
        ],
      ),
    );
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([]);
    api.toggleLaunchpadUpvote.mockResolvedValueOnce({
      subject_id: 'D_3',
      upvote_count: 5,
      viewer_has_upvoted: false,
      mode: 'upvote',
    });

    renderView();
    const upvoteBtn = await screen.findByTestId('launchpad-upvote-supermc5657/z-viewer');
    expect(upvoteBtn.textContent).toBe('6');
    expect(upvoteBtn.getAttribute('aria-pressed')).toBe('true');

    // 再次点击应发送 currentlyUpvoted: true（取消顶帖），而非丢失状态误发 false
    await act(async () => {
      fireEvent.click(upvoteBtn);
    });
    expect(api.toggleLaunchpadUpvote).toHaveBeenCalledWith({
      discussionRepo: 'superMC5657/yezi-launchpad',
      discussionNumber: 3,
      subjectId: 'D_3',
      currentlyUpvoted: true,
    });
    await waitFor(() =>
      expect(screen.getByTestId('launchpad-upvote-supermc5657/z-viewer').textContent).toBe('5'),
    );
    expect(screen.getByTestId('launchpad-upvote-supermc5657/z-viewer').getAttribute('aria-pressed')).toBe('false');
  });

  it('空状态时页头与空态投稿按钮互不串扰，一次只展开一个菜单', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], []));
    renderView();
    await screen.findByText('广场还没有上架作品');
    const buttons = screen.getAllByRole('button', { name: '提交作品' });
    expect(buttons).toHaveLength(2);

    fireEvent.click(buttons[1]);
    expect(screen.getAllByRole('menuitem')).toHaveLength(3);
    expect(buttons[0].getAttribute('aria-expanded')).toBe('false');
    expect(buttons[1].getAttribute('aria-expanded')).toBe('true');
    const emptyWrapper = screen.getAllByRole('menuitem')[0].closest('.flyout-menu')?.parentElement;
    expect(emptyWrapper?.getAttribute('data-align')).toBe('center');
    expect(emptyWrapper?.style.left).toBe('50%');
    expect(emptyWrapper?.style.transform).toBe('translateX(-50%)');
    expect(screen.getAllByRole('menuitem')[0].closest<HTMLElement>('.flyout-menu')?.style.transform).toBe('');

    fireEvent.click(buttons[0]);
    expect(screen.getAllByRole('menuitem')).toHaveLength(3);
    expect(buttons[0].getAttribute('aria-expanded')).toBe('true');
    expect(buttons[1].getAttribute('aria-expanded')).toBe('false');
    const headerWrapper = screen.getAllByRole('menuitem')[0].closest('.flyout-menu')?.parentElement;
    expect(headerWrapper?.getAttribute('data-align')).toBe('right');
    expect(headerWrapper?.style.right).toBe('0px');
  });

  it('首次加载中与空态刷新期间不闪出排序栏（推荐/最新上架/讨论热度）', async () => {
    let resolveInitial!: (v: LaunchpadFeedResponse) => void;
    api.getLaunchpadFeed.mockImplementationOnce(
      () => new Promise<LaunchpadFeedResponse>((resolve) => { resolveInitial = resolve; }),
    );
    renderView();
    expect(screen.queryByRole('group', { name: '新品排序方式' })).toBeNull();
    expect(titleBadge()).toBeUndefined();
    expect(screen.queryByText('广场还没有上架作品')).toBeNull();

    await act(async () => {
      resolveInitial(feed([], []));
    });
    expect(await screen.findByText('广场还没有上架作品')).toBeTruthy();
    expect(titleBadge()).toBe('0');

    let resolveRefresh!: (v: LaunchpadFeedResponse) => void;
    api.getLaunchpadFeed.mockImplementationOnce(
      () => new Promise<LaunchpadFeedResponse>((resolve) => { resolveRefresh = resolve; }),
    );
    fireEvent.click(screen.getByRole('button', { name: '刷新' }));
    expect(screen.getByText('广场还没有上架作品')).toBeTruthy();
    expect(titleBadge()).toBeUndefined();
    expect(screen.queryByRole('group', { name: '新品排序方式' })).toBeNull();

    await act(async () => {
      resolveRefresh(feed([], []));
    });
    expect(titleBadge()).toBe('0');
    expect(screen.getByText('广场还没有上架作品')).toBeTruthy();
    expect(screen.queryByRole('group', { name: '新品排序方式' })).toBeNull();
  });

  it('局部脉冲缺失讨论计数时不冲零卡片原有顶帖数与评论数', async () => {
    api.getLaunchpadFeed.mockResolvedValue(
      feed(
        [],
        [
          entry('acme/hyper', {
            stars: 10,
            discussion_upvotes: 4,
            discussion_comments_count: 7,
            viewer_has_upvoted: true,
          }),
        ],
      ),
    );
    api.syncLaunchpadDiscussions.mockResolvedValueOnce([
      {
        id: 'acme/hyper',
        discussion_repo: 'superMC5657/yezi-launchpad',
        discussion_number: 1,
        discussion_upvotes: null,
        discussion_comments_count: null,
        viewer_has_upvoted: null,
        stars: 22,
        forks: 3,
        latest_version: 'v1.2.0',
        viewer_has_starred: true,
      },
    ]);
    renderView();
    await waitFor(() =>
      expect(screen.getByTestId('launchpad-star-acme/hyper').textContent).toContain('22'),
    );
    expect(screen.getByTestId('launchpad-upvote-acme/hyper').textContent).toBe('4');
    expect(screen.getByTestId('launchpad-upvote-acme/hyper').getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByTestId('launchpad-discussion-acme/hyper').textContent).toBe('7');
  });

  it('讨论抽屉打开期间完成登录会自动重拉详情并解锁评论输入', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
    api.getLaunchpadDiscussion
      .mockResolvedValueOnce({
        id: 'D_1',
        number: 1,
        title: 'HyperTerm',
        body: 'hello',
        url: 'https://github.com/superMC5657/yezi-launchpad/discussions/1',
        created_at: '2027-01-10T00:00:00Z',
        locked: false,
        closed: false,
        author: { login: 'acme', avatar_url: '', html_url: '' },
        category_name: 'Launches',
        upvote_count: 1,
        viewer_has_upvoted: false,
        viewer_can_upvote: false,
        viewer_can_comment: false,
        auth_required_for_write: true,
        comments_total: 0,
        has_next_page: false,
        end_cursor: null,
        comments: [],
        is_stale: false,
      })
      .mockResolvedValueOnce({
        id: 'D_1',
        number: 1,
        title: 'HyperTerm',
        body: 'hello',
        url: 'https://github.com/superMC5657/yezi-launchpad/discussions/1',
        created_at: '2027-01-10T00:00:00Z',
        locked: false,
        closed: false,
        author: { login: 'acme', avatar_url: '', html_url: '' },
        category_name: 'Launches',
        upvote_count: 2,
        viewer_has_upvoted: true,
        viewer_can_upvote: true,
        viewer_can_comment: true,
        auth_required_for_write: false,
        comments_total: 0,
        has_next_page: false,
        end_cursor: null,
        comments: [],
        is_stale: false,
      });

    const view = renderView({ oauthUser: null });
    const card = await screen.findByTestId('launchpad-card-acme/hyper');
    fireEvent.click(within(card).getByTestId('launchpad-discussion-acme/hyper'));
    expect(await screen.findByTestId('launchpad-login-bar')).toBeTruthy();

    view.rerender(
      <LaunchpadView
        selectedPlatforms={new Set<PlatformId>(PLATFORM_IDS)}
        installedIds={new Set<string>()}
        oauthUser={user}
        onOpenDetail={vi.fn()}
        onQuickInstall={vi.fn()}
        onOpenDeveloper={vi.fn()}
        onOpenAccount={vi.fn()}
        onResetPlatformFilter={vi.fn()}
        onDisplayPlatformCounts={vi.fn()}
      />,
    );

    expect(await screen.findByTestId('launchpad-comment-input')).toBeTruthy();
    expect(screen.getByTestId('launchpad-discussion-upvote').textContent).toBe('2');
    expect(screen.getByTestId('launchpad-discussion-upvote').getAttribute('aria-pressed')).toBe('true');
  });

  it('从 Flyout 打开应用内投稿预检向导，从卡片分享按钮打开 README 徽章弹窗', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
    renderView();
    const card = await screen.findByTestId('launchpad-card-acme/hyper');

    // Open share badge modal from LaunchpadCard
    fireEvent.click(within(card).getByTestId('launchpad-share-acme/hyper'));
    const shareDialog = await screen.findByRole('dialog');
    expect(shareDialog.className).toContain('share-badge-modal');
    expect(within(shareDialog).getByTestId('share-code-deeplink').textContent).toBe(
      'yezi://launchpad/acme/hyper',
    );
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // Open submission preflight wizard from header flyout menu
    fireEvent.click(screen.getByRole('button', { name: '提交作品' }));
    fireEvent.click(screen.getByRole('menuitem', { name: /应用内预检投稿/ }));
    const wizardDialog = await screen.findByRole('dialog');
    expect(wizardDialog.className).toContain('launchpad-submit-modal');
    fireEvent.keyDown(window, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('深链 focusAppId 消费清空后不取消 60ms 滚动与 4000ms 高亮清除定时器', async () => {
    vi.useFakeTimers();
    try {
      api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
      const scrollSpy = vi.fn();
      const origScroll = Element.prototype.scrollIntoView;
      Element.prototype.scrollIntoView = scrollSpy;
      try {
        const Harness: React.FC = () => {
          const [focus, setFocus] = React.useState<string | null>('acme/hyper');
          return (
            <LaunchpadView
              focusAppId={focus}
              onFocusConsumed={() => setFocus(null)}
              selectedPlatforms={new Set<PlatformId>(PLATFORM_IDS)}
              installedIds={new Set<string>()}
              oauthUser={user}
              onOpenDetail={vi.fn()}
              onQuickInstall={vi.fn()}
              onOpenDeveloper={vi.fn()}
              onOpenAccount={vi.fn()}
              onResetPlatformFilter={vi.fn()}
              onDisplayPlatformCounts={vi.fn()}
            />
          );
        };
        render(<Harness />);
        // 让初始异步 feed resolve 并触发 focusAppId 消费
        await act(async () => {
          await Promise.resolve();
          await Promise.resolve();
        });
        const card = screen.getByTestId('launchpad-card-acme/hyper');
        expect(card.className).toContain('launchpad-card-highlight');

        await act(async () => {
          await vi.advanceTimersByTimeAsync(70);
        });
        expect(scrollSpy).toHaveBeenCalledTimes(1);
        expect(card.className).toContain('launchpad-card-highlight');

        await act(async () => {
          await vi.advanceTimersByTimeAsync(4000);
        });
        expect(card.className).not.toContain('launchpad-card-highlight');
      } finally {
        Element.prototype.scrollIntoView = origScroll;
      }
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('sortLaunchpadItems', () => {
  it('推荐分随时间衰减，并列按上架时间与 id 决胜', () => {
    const old = entry('a/old', { launched_at: '2026-11-01T00:00:00Z', discussion_upvotes: 5 });
    const fresh = entry('b/fresh', { launched_at: '2027-01-14T00:00:00Z' });
    const twinA = entry('c/twin', { launched_at: '2027-01-14T00:00:00Z' });
    const out = sortLaunchpadItems([old, twinA, fresh], 'recommended', NOW).map((e) => e.summary.id);
    expect(out).toEqual(['b/fresh', 'c/twin', 'a/old']);
  });
});

it('发评论和主帖 👍 后立即关闭重开：回执更新原卡片，等两项结束才拉取新详情', async () => {
  const original = {
    id: 'D_1', number: 1, title: 'Hyper', body: 'hello', created_at: '', locked: false, closed: false,
    upvote_count: 7, viewer_has_upvoted: false, viewer_can_upvote: false, viewer_can_comment: true,
    auth_required_for_write: false, comments_total: 33, has_next_page: false, comments: [],
    reaction_groups: [{ content: 'THUMBS_UP', count: 7, viewer_has_reacted: false }],
  };
  api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('acme/hyper')]));
  api.getLaunchpadDiscussion.mockResolvedValueOnce(original)
    .mockResolvedValueOnce({ ...original, upvote_count: 16, viewer_has_upvoted: true, comments_total: 34 });
  let finishVote!: (result: unknown) => void;
  let finishPost!: (result: unknown) => void;
  api.toggleLaunchpadReaction.mockImplementationOnce(() => new Promise((resolve) => { finishVote = resolve; }));
  api.addLaunchpadComment.mockImplementationOnce(() => new Promise((resolve) => { finishPost = resolve; }));
  renderView();
  const open = await screen.findByTestId('launchpad-discussion-acme/hyper');
  const cardVote = screen.getByTestId('launchpad-upvote-acme/hyper') as HTMLButtonElement;
  fireEvent.click(open);
  fireEvent.change(await screen.findByTestId('launchpad-comment-input'), { target: { value: 'hi' } });
  fireEvent.click(screen.getByTestId('launchpad-comment-send'));
  fireEvent.click(screen.getByTestId('launchpad-reaction-D_1-THUMBS_UP'));
  expect(api.addLaunchpadComment).toHaveBeenCalledTimes(1);
  expect(api.toggleLaunchpadReaction).toHaveBeenCalledTimes(1);
  fireEvent.keyDown(window, { key: 'Escape' });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(cardVote.disabled).toBe(true);
  fireEvent.click(cardVote);
  expect(api.toggleLaunchpadUpvote).not.toHaveBeenCalled();

  fireEvent.click(open);
  expect((await screen.findByTestId('launchpad-discussion-upvote') as HTMLButtonElement).disabled).toBe(true);
  expect(screen.queryByTestId('launchpad-comment-input')).toBeNull();
  expect(screen.queryByTestId('launchpad-login-bar')).toBeNull();
  await act(async () => { finishPost({ id: 'DC_new', body: 'hi', comments_total: 34 }); });
  expect(open.textContent).toBe('34');
  expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(1);
  await act(async () => {
    finishVote({ reaction_groups: [], topic_vote: {
      subject_id: 'D_1', upvote_count: 16, viewer_has_upvoted: true, mode: 'reaction',
    } });
  });
  await screen.findByTestId('launchpad-comment-input');
  expect(api.getLaunchpadDiscussion).toHaveBeenLastCalledWith('superMC5657/yezi-launchpad', 1, undefined, true);
  expect(cardVote.disabled).toBe(false);
  expect(cardVote.textContent).toBe('16');
  expect(cardVote.getAttribute('aria-pressed')).toBe('true');
  expect(screen.getByTestId('launchpad-discussion-upvote').textContent).toBe('16');
  expect(open.textContent).toBe('34');
});

describe('LaunchpadView 筛选与讨论', () => {
  const cards = () => Array.from(document.querySelectorAll('[data-launchpad-id]')).map((el) => el.getAttribute('data-launchpad-id'));

  function sampleFeed() {
    const entries = filterSample.entries.map((raw) => {
      const item = entry(raw.id, {
        platforms: raw.platforms,
        is_pinned: raw.pinned,
        maker_note: raw.maker_note,
      });
      Object.assign(item.summary, { name: raw.name, category: raw.category, description: raw.description });
      return item;
    });
    return feed(entries.filter((item) => item.is_pinned), entries.filter((item) => !item.is_pinned));
  }

  it('平台分布先筛页内条件，再按设备显示卡片和数量，排序不改变分布，离页清除', async () => {
    api.getLaunchpadFeed.mockResolvedValue(sampleFeed());
    const onDisplayPlatformCounts = vi.fn();
    const { props, rerender, unmount } = renderView({ onDisplayPlatformCounts });
    const counts = () => onDisplayPlatformCounts.mock.calls.at(-1)?.[0];
    const search = await screen.findByLabelText('搜索作品或作者');
    expect(counts()).toEqual(filterSample.distribution.all);
    expect(titleBadge()).toBe('3');
    fireEvent.change(search, { target: { value: 'acme' } });
    expect(counts()).toEqual(filterSample.distribution.acme);
    expect(cards()).toEqual(['acme/clip', 'acme/notes']);
    expect(titleBadge()).toBe('2');
    rerender(<LaunchpadView {...props} selectedPlatforms={new Set<PlatformId>(['linux'])} />);
    fireEvent.click(screen.getByRole('tab', { name: '讨论热度' }));
    expect(counts()).toEqual(filterSample.distribution.acme);
    expect(cards()).toEqual(['acme/clip']);
    expect(titleBadge()).toBe('1');
    fireEvent.change(search, { target: { value: 'missing' } });
    expect(Object.values(counts())).toEqual([0, 0, 0, 0, 0, 0]);
    expect(titleBadge()).toBe('0');
    expect(screen.getByRole('group', { name: '新品排序方式' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '清除筛选' }));
    expect(counts()).toEqual(filterSample.distribution.all);
    expect(cards()).toEqual(['acme/clip']);
    unmount();
    expect(counts()).toBeNull();
  });

  it('原始清单为空也优先提供设备重置，恢复后显示投稿入口', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], []));
    const {props, rerender} = renderView({selectedPlatforms: new Set<PlatformId>()});
    fireEvent.click(await screen.findByRole('button', { name: '重置设备筛选' }));
    expect(props.onResetPlatformFilter).toHaveBeenCalledTimes(1);
    rerender(<LaunchpadView {...props} selectedPlatforms={new Set<PlatformId>(PLATFORM_IDS)} />);
    expect(document.querySelector('.launchpad-empty')).toBeTruthy();
  });

  it('不同项目之间不继承讨论草稿', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('a/first'), entry('b/second')]));
    api.getLaunchpadDiscussion.mockResolvedValue({
      id: 'D_1', number: 1, title: 'title', body: 'body', created_at: '', locked: false, closed: false,
      viewer_can_comment: true, auth_required_for_write: false, comments: [],
    });
    const { props, rerender } = renderView({ focusAppId: 'a/first' });
    fireEvent.change(await screen.findByTestId('launchpad-comment-input'), { target: { value: 'private draft' } });
    rerender(<LaunchpadView {...props} focusAppId="b/second" />);
    await waitFor(() => expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(2));
    expect(screen.queryByText(/讨论已变更/)).toBeNull();
    expect((await screen.findByTestId('launchpad-comment-input') as HTMLTextAreaElement).value).toBe('');
  });

  it('同项目 A→B→A 后迟到的首次读取不能覆盖重返 A 时的新状态', async () => {
    const id = 'test/return';
    const project = (number: number) => feed([], [entry(id, { discussion_number: number, discussion_node_id: null })]);
    let finish!: (value: unknown) => void;
    api.getLaunchpadFeed.mockResolvedValueOnce(project(1)).mockResolvedValueOnce(project(2)).mockResolvedValueOnce(project(1));
    api.getLaunchpadDiscussion.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
      .mockRejectedValueOnce(Error('offline B')).mockRejectedValueOnce(Error('offline A'));
    api.toggleLaunchpadUpvote.mockResolvedValueOnce({ subject_id: 'D_1', upvote_count: 1, viewer_has_upvoted: true });
    renderView();
    const refresh = await screen.findByRole('button', { name: '刷新' });
    fireEvent.click(await screen.findByTestId('launchpad-discussion-' + id));
    await waitFor(() => expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(1));
    for (const count of [2, 3]) {
      await act(async () => { fireEvent.click(refresh); });
      expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(count);
    }
    await act(async () => {
      finish({ id: 'D_old', number: 1, comments: [], comments_total: 51, upvote_count: 88, viewer_has_upvoted: true });
    });
    const vote = screen.getByTestId('launchpad-upvote-' + id);
    expect(vote.textContent).toBe('0');
    expect(vote.getAttribute('aria-pressed')).toBe('false');
    await act(async () => { fireEvent.click(vote); });
    expect(api.toggleLaunchpadUpvote.mock.calls).toEqual([[{
      discussionRepo: 'superMC5657/yezi-launchpad', discussionNumber: 1, subjectId: null, currentlyUpvoted: false,
    }]]);
  });

  it('新清单与旧详情同批完成，新帖加载失败时投票不能携带旧节点或本人态', async () => {
    const id = 'test/rebind';
    const old = entry(id);
    const next = entry(id, { discussion_repo: 'acme/new', discussion_number: 22, discussion_node_id: null,
      discussion_url: 'https://github.com/acme/new/discussions/22', viewer_has_upvoted: false });
    let finish!: (value: unknown) => void;
    api.getLaunchpadFeed.mockResolvedValueOnce(feed([], [old])).mockResolvedValueOnce(feed([], [next]));
    api.getLaunchpadDiscussion.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }))
      .mockRejectedValueOnce(Error('new unavailable'));
    api.toggleLaunchpadUpvote.mockResolvedValueOnce({ subject_id: 'D_22', upvote_count: 1, viewer_has_upvoted: true });
    renderView();
    const refresh = await screen.findByRole('button', { name: '刷新' });
    fireEvent.click(await screen.findByTestId('launchpad-discussion-' + id));
    await waitFor(() => expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(1));
    await act(async () => {
      fireEvent.click(refresh);
      finish({ id: 'D_1', number: 1, comments: [], comments_total: 21, upvote_count: 89, viewer_has_upvoted: true });
    });
    await waitFor(() => expect(api.getLaunchpadDiscussion).toHaveBeenCalledWith('acme/new',22));
    await act(async () => { fireEvent.click(screen.getByTestId('launchpad-upvote-' + id)); });
    expect(api.toggleLaunchpadUpvote.mock.calls).toEqual([[{
      discussionRepo:'acme/new', discussionNumber:22, subjectId:null, currentlyUpvoted:false,
    }]]);
  });

  it.each([['a/forum', 2], ['b/forum', 1]] as const)(
    '单独改绑到 %s #%i 后确认草稿才能继续回复', async (repo, number) => {
      const project = (r: string, n: number) => entry('test/change', {
        discussion_repo: r, discussion_number: n, discussion_url: '',
      });
      const detail = (id: string, n: number) => ({
        id, number: n, title: id, body: id, created_at: '', locked: false, closed: false,
        upvote_count: 0, viewer_has_upvoted: false, viewer_can_upvote: true, viewer_can_comment: true,
        auth_required_for_write: false, comments_total: 2, has_next_page: false, comments: [{
          id: 'DC_root', body: 'root', created_at: '', author: { login: 'alice' },
          replies: [{ id: 'DC_child', body: 'nested', created_at: '', author: { login: 'bob' }, replies: [] }],
        }],
      });
      api.getLaunchpadFeed.mockResolvedValue(feed([], [project('a/forum', 1)]));
      api.getLaunchpadDiscussion.mockResolvedValueOnce(detail('D_old', 1)).mockResolvedValueOnce(detail('D_new', number));
      api.addLaunchpadComment.mockRejectedValueOnce(new Error('offline'));
      renderView();
      const open = await screen.findByTestId('launchpad-discussion-test/change');
      const refresh = screen.getByRole('button', { name: '刷新' });
      fireEvent.click(open);
      fireEvent.click(await screen.findByTestId('launchpad-comment-reply-DC_root'));
      fireEvent.change(screen.getByTestId('launchpad-comment-input'), { target: { value: 'draft' } });
      api.getLaunchpadFeed.mockResolvedValue(feed([], [project(repo, number)]));
      await act(async () => { fireEvent.click(refresh); });
      expect(screen.getByText('nested')).toBeTruthy();
      for (const id of ['DC_root', 'DC_child']) expect(screen.queryByTestId('launchpad-comment-reply-' + id)).toBeNull();
      fireEvent.click(screen.getByRole('button', { name: '使用此草稿' }));
      expect(api.addLaunchpadComment).not.toHaveBeenCalled();
      expect((screen.getByTestId('launchpad-comment-input') as HTMLTextAreaElement).value).toBe('draft');
      fireEvent.click(screen.getByTestId('launchpad-comment-reply-DC_root'));
      fireEvent.click(screen.getByTestId('launchpad-comment-reply-DC_child'));
      await act(async () => { fireEvent.click(screen.getByTestId('launchpad-comment-send')); });
      expect(api.addLaunchpadComment).toHaveBeenCalledWith({
        discussionRepo: repo, discussionNumber: number, discussionId: 'D_new', body: '@bob draft', replyToId: 'DC_root',
      });
    },
  );

  it('刷新改绑时丢弃旧读取与评论回执，确认后才把草稿交给新讨论', async () => {
    const project = (repo: string, number: number) => entry('test/change', {
      discussion_repo: repo, discussion_number: number, discussion_url: '',
      qq_group_url: 'https://qm.qq.com/q/Test_1', discord_invite_url: 'https://discord.gg/Test-2',
    });
    const detail = (id: string, number: number) => ({
      id, number, title: id, body: 'body ' + id, created_at: '', locked: false, closed: false,
      upvote_count: 0, viewer_has_upvoted: false, viewer_can_upvote: true, viewer_can_comment: true,
      auth_required_for_write: false, comments_total: number, has_next_page: false, comments: [],
    });
    let lateRead!: (result: unknown) => void;
    let lateWrite!: (result: unknown) => void;
    api.getLaunchpadFeed.mockResolvedValue(feed([], [project('a/forum', 1)]));
    api.getLaunchpadDiscussion.mockResolvedValueOnce(detail('A1', 1))
      .mockImplementationOnce(() => new Promise((resolve) => { lateRead = resolve; }))
      .mockResolvedValueOnce({ ...detail('B2', 2), comments: [{
        id: 'DC_root', body: 'root message', created_at: '', author: { login: 'alice' },
        replies: [{ id: 'DC_child', body: 'nested message', created_at: '', author: { login: 'bob' }, replies: [] }],
      }] })
      .mockResolvedValueOnce({ ...detail('B3', 3), auth_required_for_write: true });
    api.addLaunchpadComment.mockImplementationOnce(() => new Promise((resolve) => { lateWrite = resolve; }))
      .mockRejectedValueOnce(new Error('offline'));
    renderView();
    const open = await screen.findByTestId('launchpad-discussion-test/change');
    const refresh = screen.getByRole('button', { name: '刷新' });
    const rebind = async (repo: string, number: number) => {
      api.getLaunchpadFeed.mockResolvedValue(feed([], [project(repo, number)]));
      await act(async () => { fireEvent.click(refresh); });
    };
    fireEvent.click(open);
    fireEvent.change(await screen.findByTestId('launchpad-comment-input'), { target: { value: 'old draft' } });
    fireEvent.click(screen.getByTestId('launchpad-comment-send'));
    expect(api.addLaunchpadComment).toHaveBeenCalledWith(expect.objectContaining({
      discussionRepo: 'a/forum', discussionNumber: 1, discussionId: 'A1',
    }));
    await rebind('a/forum', 2);
    await rebind('b/forum', 2);
    expect(api.getLaunchpadDiscussion.mock.calls).toEqual([['a/forum', 1], ['a/forum', 2], ['b/forum', 2]]);
    await act(async () => {
      lateRead(detail('A2', 2));
      lateWrite({ id: 'late', body: 'stale comment', comments_total: 99 });
    });
    expect(screen.getByText('body B2')).toBeTruthy();
    expect(screen.getByText('nested message')).toBeTruthy();
    expect(screen.queryByTestId('launchpad-comment-reply-DC_root')).toBeNull();
    expect(screen.queryByTestId('launchpad-comment-reply-DC_child')).toBeNull();
    expect(screen.getByRole('button', { name: '加入 QQ 群' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '加入 Discord' })).toBeTruthy();
    expect(screen.queryByText('stale comment')).toBeNull();
    expect(open.textContent).toBe('2');
    expect(screen.getByText(/讨论已变更/)).toBeTruthy();
    expect(screen.queryByTestId('launchpad-comment-send')).toBeNull();
    expect(api.addLaunchpadComment).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: '使用此草稿' }));
    expect((screen.getByTestId('launchpad-comment-input') as HTMLTextAreaElement).value).toBe('old draft');
    await act(async () => { fireEvent.click(screen.getByTestId('launchpad-comment-send')); });
    expect(api.addLaunchpadComment).toHaveBeenLastCalledWith({
      discussionRepo: 'b/forum', discussionNumber: 2, discussionId: 'B2', body: 'old draft', replyToId: undefined,
    });
    expect(screen.getByTestId('launchpad-comment-reply-DC_root')).toBeTruthy();
    fireEvent.click(screen.getByTestId('launchpad-comment-reply-DC_child'));
    expect((screen.getByTestId('launchpad-comment-input') as HTMLTextAreaElement).value).toBe('@bob old draft');
    await rebind('b/forum', 3);
    expect(screen.getByText(/讨论已变更/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: '使用此草稿' })).toBeNull();
    expect(screen.getByTestId('launchpad-login-bar')).toBeTruthy();
    await rebind('', 0);
    expect(screen.queryByText(/加入 QQ 群|加入 Discord/)).toBeNull();
    expect(screen.getByText(/讨论已变更/)).toBeTruthy();
    expect(screen.queryByTestId('launchpad-comment-send')).toBeNull();
    expect(api.getLaunchpadDiscussion).toHaveBeenCalledTimes(4);
  });

  it('深链与点击卡片打开同一项目；不在清单或清单不可用时打开应用详情', async () => {
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('a/clip')]));
    api.getLaunchpadDiscussion.mockRejectedValue(new Error('offline'));
    const onFocusConsumed = vi.fn();
    const first = renderView({ focusAppId: 'A/clip', onFocusConsumed });
    expect(await screen.findByTestId('launchpad-open-detail')).toBeTruthy();
    expect(onFocusConsumed).toHaveBeenCalledTimes(1);
    expect(first.props.onOpenDetail).not.toHaveBeenCalled();
    cleanup();

    const missing = renderView({ focusAppId: 'x/gone', onFocusConsumed });
    await waitFor(() => expect(missing.props.onOpenDetail).toHaveBeenCalledWith('x/gone'));
    cleanup();

    api.getLaunchpadFeed.mockRejectedValue(new Error('offline'));
    const offline = renderView({ focusAppId: 'a/clip', onFocusConsumed });
    await waitFor(() => expect(offline.props.onOpenDetail).toHaveBeenCalledWith('a/clip'));
    offline.rerender(<LaunchpadView {...offline.props} focusAppId={null} />);
    api.getLaunchpadFeed.mockResolvedValue(feed([], [entry('a/clip')]));
    fireEvent.click(screen.getByRole('button', { name: i18n.t('launchpad.retry') }));
    await screen.findByTestId('launchpad-card-a/clip');
    expect(screen.queryByTestId('launchpad-open-detail')).toBeNull();
    expect(offline.props.onOpenDetail).toHaveBeenCalledTimes(1);
  });
});

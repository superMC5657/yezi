import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import fixture from '../../../../../tests/fixtures/launchpad-submission.json';
import i18n from '../../i18n';
import * as client from '../../services/api/client';
import { handleBuildLaunchpadIssueUrl, handleValidateLaunchpadInvites } from '../../demo/handlers/launchpad';
import type { LaunchpadPreflightResult, OAuthUser } from '../../types';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const api = vi.hoisted(() => ({
  preflightLaunchpadSubmission: vi.fn(),
  openUrl: vi.fn(async (_url: string): Promise<void | null> => undefined),
}));

vi.mock('../../services/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../services/api')>();
  return {
    ...actual,
    tauriApi: new Proxy(actual.tauriApi, {
      get: (target, prop) =>
        prop in api ? api[prop as keyof typeof api] : (target as Record<string | symbol, unknown>)[prop],
    }),
  };
});

import { LaunchpadSubmitModal } from './LaunchpadSubmitModal';

const PASS_RESULT: LaunchpadPreflightResult = {
  ok: true,
  expires_at: fixture.target.expiresAt,
  canonical_id: 'acme/hyper-term',
  forge: 'github',
  forge_host: 'github.com',
  owner: 'acme',
  repo: 'hyper-term',
  repo_name: 'HyperTerm',
  description: 'GPU terminal',
  homepage: 'https://hyper.example.dev',
  license: 'MIT',
  latest_version: 'v1.2.0',
  platforms: ['windows', 'linux'],
  installable_asset_count: 2,
  has_checksum_manifest: true,
  resolved_icon_url: 'https://cdn.simpleicons.org/hyper',
  stars: 420,
  forks: 30,
  maker_avatar_url: 'https://github.com/acme.png',
  already_in_launchpad: false,
  already_in_catalog: false,
  checks: [
    { key: 'coord', status: 'pass', detail: '仓库可达：acme/hyper-term' },
    { key: 'duplicate', status: 'pass', detail: '未在广场或精选目录发现重复条目' },
    { key: 'license', status: 'pass', detail: 'OSI 开源协议校验通过：MIT' },
    { key: 'release', status: 'pass', detail: 'v1.2.0 含 2 个可安装资产' },
    { key: 'icon', status: 'pass', detail: '已自动探测到仓库图标' },
  ],
};

const REVIEW_RESULT: LaunchpadPreflightResult = {
  ...PASS_RESULT,
  license: 'MITNC-1.0',
  checks: PASS_RESULT.checks.map((check) => check.key === 'license'
    ? { ...check, status: 'warn', detail: 'MITNC-1.0 属于 No-Claude 特殊许可，投稿后需维护者人工复核 LICENSE 原文' }
    : check),
};

const FAIL_RESULT: LaunchpadPreflightResult = {
  ...PASS_RESULT,
  ok: false,
  license: 'NOASSERTION',
  checks: [
    { key: 'coord', status: 'pass', detail: '仓库可达：acme/hyper-term' },
    { key: 'license', status: 'fail', detail: '未检测到明确的 OSI SPDX 协议（NOASSERTION）' },
  ],
};

const USER: OAuthUser = {
  login: 'acme',
  has_list_scope: true,
  is_expired: false,
};

beforeEach(async () => {
  vi.clearAllMocks();
  api.preflightLaunchpadSubmission.mockReset();
  vi.spyOn(client, 'tauriInvoke').mockImplementation(async (cmd, args = {}) => {
    if (cmd === 'validate_launchpad_invites') return handleValidateLaunchpadInvites(args) as never;
    if (cmd !== 'build_launchpad_issue_url') throw new Error('unexpected: ' + cmd);
    return handleBuildLaunchpadIssueUrl(args) as never;
  });
  await i18n.changeLanguage('zh-CN');
});

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

describe('LaunchpadSubmitModal', () => {
  it('runs preflight, updates live LaunchpadCard preview, and opens pre-filled issue URL when passed', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(PASS_RESULT);
    const onClose = vi.fn();

    render(
      <LaunchpadSubmitModal
        submitIssueUrl="https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml"
        oauthUser={USER}
        onClose={onClose}
      />,
    );

    const submitBtn = screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(true);

    // Quick-fill current login prefix
    fireEvent.click(screen.getByTestId('launchpad-wizard-fill-login'));
    const repoInput = screen.getByLabelText(/开源仓库地址/) as HTMLInputElement;
    expect(repoInput.value).toBe('@acme/');

    fireEvent.change(repoInput, { target: { value: 'acme/hyper-term' } });

    await act(async () => {
      fireEvent.click(screen.getByTestId('launchpad-preflight-run'));
    });

    await waitFor(() => expect(screen.getByTestId('launchpad-preflight-checks')).toBeTruthy());
    expect(api.preflightLaunchpadSubmission).toHaveBeenCalledWith('acme/hyper-term', undefined);
    expect(screen.getByText('OSI 开源协议校验通过：MIT')).toBeTruthy();

    // App name auto-filled from preflight repo_name
    const appNameInput = screen.getByLabelText(/应用名称/) as HTMLInputElement;
    expect(appNameInput.value).toBe('HyperTerm');

    // Fill maker_note and switch tier to spotlight-7d -> live LaunchpadCard shows Spotlight tag
    const noteInput = screen.getByLabelText(/一句话自荐语/);
    fireEvent.change(noteInput, { target: { value: '重写了 WebGPU 渲染管线。' } });
    const tier = screen.getByLabelText<HTMLSelectElement>(/上架档位/);
    expect(Array.from(tier.options, option => option.value)).toEqual([
      'free', 'spotlight-7d', 'spotlight-14d', 'spotlight-30d',
    ]);
    fireEvent.change(tier, { target: { value: 'spotlight-7d' } });

    // Dropdowns share the app-wide select styles so native option lists follow the theme
    for (const select of [screen.getByLabelText(/功能分类/), screen.getByLabelText(/上架档位/)]) {
      expect(select.tagName).toBe('SELECT');
      expect(select.className).toContain('select-fluent');
    }

    const preview = screen.getByTestId('launchpad-wizard-preview');
    expect(within(preview).getByText('HyperTerm')).toBeTruthy();
    expect(within(preview).getByText('重写了 WebGPU 渲染管线。')).toBeTruthy();
    expect(within(preview).getByText('置顶推荐')).toBeTruthy();

    expect(submitBtn.disabled).toBe(false);

    await act(async () => { fireEvent.click(submitBtn); });
    expect(api.openUrl).toHaveBeenCalledTimes(1);
    const openedUrl = new URL(api.openUrl.mock.calls[0][0]);
    expect(openedUrl.searchParams.get('template')).toBe('submit-launchpad.yml');
    expect(openedUrl.searchParams.get('repo_url')).toBe('https://github.com/acme/hyper-term');
    expect(openedUrl.searchParams.get('app_name')).toBe('HyperTerm');
    expect(openedUrl.searchParams.get('maker_note')).toBe('重写了 WebGPU 渲染管线。');
    expect(openedUrl.searchParams.get('launch_tier')).toMatch(/^spotlight-7d\b/);
    expect(openedUrl.searchParams.get('custom_icon_url')).toBe('https://cdn.simpleicons.org/hyper');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('shows No-Claude as a manual review while keeping the submission available', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(REVIEW_RESULT);
    render(<LaunchpadSubmitModal onClose={vi.fn()} />);
    fireEvent.change(screen.getByLabelText(/开源仓库地址/), { target: { value: 'acme/hyper-term' } });
    fireEvent.change(screen.getByLabelText(/一句话自荐语/), { target: { value: '示例项目' } });
    await act(async () => { fireEvent.click(screen.getByTestId('launchpad-preflight-run')); });
    expect(await screen.findByText(/MITNC-1.0.*人工复核/)).toBeTruthy();
    expect((screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement).disabled).toBe(false);
  });

  it('keeps submit button disabled when preflight fails or maker_note contains newlines', async () => {
    api.preflightLaunchpadSubmission
      .mockResolvedValueOnce(FAIL_RESULT)
      .mockResolvedValueOnce(PASS_RESULT);

    render(<LaunchpadSubmitModal onClose={vi.fn()} />);

    fireEvent.change(screen.getByLabelText(/开源仓库地址/), { target: { value: 'acme/hyper-term' } });
    fireEvent.change(screen.getByLabelText(/应用名称/), { target: { value: 'HyperTerm' } });
    fireEvent.change(screen.getByLabelText(/一句话自荐语/), { target: { value: '有效自荐语' } });

    await act(async () => {
      fireEvent.click(screen.getByTestId('launchpad-preflight-run'));
    });

    await waitFor(() =>
      expect(screen.getByText('未检测到明确的 OSI SPDX 协议（NOASSERTION）')).toBeTruthy(),
    );
    const submitBtn = screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(true);
    expect(api.openUrl).not.toHaveBeenCalled();

    // Pass preflight, then enter multiline note -> blocked by validation
    await act(async () => {
      fireEvent.click(screen.getByTestId('launchpad-preflight-run'));
    });
    await waitFor(() => expect(submitBtn.disabled).toBe(false));

    fireEvent.change(screen.getByLabelText(/一句话自荐语/), {
      target: { value: '第一行\n第二行' },
    });
    expect(screen.getByText('自荐语必须为单行，不能包含换行符')).toBeTruthy();
    expect(submitBtn.disabled).toBe(true);
  });

  it('uses preflight resolved_icon_url when custom_icon_url fails D8 check and falls back', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce({
      ...PASS_RESULT,
      resolved_icon_url: 'https://cdn.simpleicons.org/hyper',
      checks: [
        ...PASS_RESULT.checks.filter((c) => c.key !== 'icon'),
        { key: 'icon', status: 'warn', detail: '自定义图标直链不可用或非有效图片，已回落自动探测图标' },
      ],
    });
    const onClose = vi.fn();
    render(
      <LaunchpadSubmitModal
        submitIssueUrl="https://github.com/superMC5657/yezi-launchpad/issues/new?template=submit-launchpad.yml"
        onClose={onClose}
      />,
    );

    fireEvent.change(screen.getByLabelText(/开源仓库地址/), { target: { value: 'acme/hyper-term' } });
    fireEvent.change(screen.getByLabelText(/自定义图标/), {
      target: { value: 'https://example.com/broken.png' },
    });

    await act(async () => {
      fireEvent.click(screen.getByTestId('launchpad-preflight-run'));
    });

    await waitFor(() => expect(screen.getByTestId('launchpad-preflight-checks')).toBeTruthy());
    fireEvent.change(screen.getByLabelText(/一句话自荐语/), { target: { value: '有效自荐语' } });

    const submitBtn = screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement;
    expect(submitBtn.disabled).toBe(false);
    await act(async () => { fireEvent.click(submitBtn); });

    expect(api.openUrl).toHaveBeenCalledTimes(1);
    const openedUrl = new URL(api.openUrl.mock.calls[0][0]);
    expect(openedUrl.searchParams.get('custom_icon_url')).toBe('https://cdn.simpleicons.org/hyper');
    expect(openedUrl.searchParams.has('homepage')).toBe(false);
  });

  it('预检在途期间用户输入的应用名不会被异步回包 repo_name 覆盖', async () => {
    let resolvePreflight!: (v: LaunchpadPreflightResult) => void;
    api.preflightLaunchpadSubmission.mockImplementationOnce(
      () => new Promise((resolve) => { resolvePreflight = resolve; }),
    );
    render(<LaunchpadSubmitModal onClose={vi.fn()} />);

    fireEvent.change(screen.getByLabelText(/开源仓库地址/), { target: { value: 'acme/hyper-term' } });
    fireEvent.click(screen.getByTestId('launchpad-preflight-run'));

    // 预检进行中，用户手动输入自定义应用名
    const nameInput = screen.getByLabelText(/应用名称/) as HTMLInputElement;
    fireEvent.change(nameInput, { target: { value: 'My Custom Name' } });

    await act(async () => {
      resolvePreflight({ ...PASS_RESULT, repo_name: 'hyper-from-github' });
      await Promise.resolve();
    });

    expect(nameInput.value).toBe('My Custom Name');
    expect(screen.getByTestId('launchpad-preflight-checks')).toBeTruthy();
  });
});

describe('Launchpad submission lifecycle', () => {
  function wizard() {
    const onClose = vi.fn();
    const { unmount } = render(<LaunchpadSubmitModal onClose={onClose} />);
    const repo = screen.getByLabelText(/开源仓库地址/);
    const run = screen.getByTestId('launchpad-preflight-run');
    const submit = screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement;
    const name = screen.getByLabelText(/应用名称/) as HTMLInputElement;
    const note = screen.getByLabelText(/一句话自荐语/) as HTMLTextAreaElement;
    fireEvent.change(repo, { target: { value: 'acme/hyper-term' } });
    fireEvent.change(note, { target: { value: '开源 + 工具 & 中文' } });
    return { onClose, unmount, repo, run, submit, name, note };
  }

  it('passes the original form plus resolved provider metadata and accepts Demo null', async () => {
    const { baseIssueUrl, form, target, query } = fixture;
    const onClose = vi.fn();
    api.preflightLaunchpadSubmission.mockResolvedValueOnce({
      ...PASS_RESULT,
      forge: 'codeberg',
      forge_host: target.forgeHost,
      owner: target.owner,
      repo: target.repo,
      canonical_id: 'codeberg:acme/demo',
      resolved_icon_url: target.resolvedIconUrl,
    });
    api.openUrl.mockResolvedValueOnce(null);
    render(<LaunchpadSubmitModal submitIssueUrl={baseIssueUrl} onClose={onClose} />);
    fireEvent.change(screen.getByLabelText(/开源仓库地址/), { target: { value: form.repoUrl } });
    fireEvent.change(screen.getByLabelText(/应用名称/), { target: { value: form.appName } });
    fireEvent.change(screen.getByLabelText(/一句话自荐语/), { target: { value: form.makerNote } });
    fireEvent.change(screen.getByLabelText(/功能分类/), { target: { value: form.category } });
    fireEvent.change(screen.getByLabelText(/上架档位/), { target: { value: form.launchTier } });
    fireEvent.change(screen.getByLabelText(/自定义图标/), { target: { value: form.customIconUrl } });
    await act(async () => { fireEvent.click(screen.getByTestId('launchpad-preflight-run')); });
    expect(api.preflightLaunchpadSubmission).toHaveBeenCalledWith(form.repoUrl, form.customIconUrl);
    const discord = screen.getByLabelText(/Discord/);
    const qq = screen.getByLabelText(/QQ 群/);
    fireEvent.change(discord, { target: { value: 'https://discord.gg/bad?query' } });
    await screen.findByText(/请使用 discord.gg/);
    expect((screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(discord, { target: { value: form.discordInviteUrl } });
    fireEvent.change(qq, { target: { value: form.qqGroupUrl } });
    await waitFor(() => expect((screen.getByTestId('launchpad-submit-confirm') as HTMLButtonElement).disabled).toBe(false));
    await act(async () => { fireEvent.click(screen.getByTestId('launchpad-submit-confirm')); });
    expect(client.tauriInvoke).toHaveBeenCalledWith('build_launchpad_issue_url', {
      baseIssueUrl, form: { ...form, makerNoteEn: '' }, target,
    });
    const url = new URL(api.openUrl.mock.calls[0][0]);
    for (const [key, values] of Object.entries(query)) expect(url.searchParams.getAll(key)).toEqual(values);
    expect(url.hash).toBe('#submit');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('only accepts the latest core invite verdict and skips validation when cleared', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(PASS_RESULT);
    const { run, submit } = wizard();
    await act(async () => { fireEvent.click(run); });
    const qq = screen.getByLabelText(/QQ 群/);
    let finish!: () => void;
    vi.mocked(client.tauriInvoke).mockImplementationOnce(() => new Promise(resolve => {
      finish = () => resolve({ discord_valid: true, qq_valid: true });
    })).mockResolvedValueOnce({ discord_valid: true, qq_valid: false });
    fireEvent.change(qq, { target: { value: 'https://qm.qq.com/q/A' } });
    expect(submit.disabled).toBe(true);
    await waitFor(() => expect(client.tauriInvoke).toHaveBeenCalledWith('validate_launchpad_invites', {
      discordInviteUrl: '', qqGroupUrl: 'https://qm.qq.com/q/A',
    }));
    fireEvent.change(qq, { target: { value: 'https://qm.qq.com/q/B' } });
    await screen.findByText(/请使用 https:\/\/qm.qq.com/);
    await act(async () => { finish(); });
    expect(qq.getAttribute('aria-invalid')).toBe('true');
    expect(submit.disabled).toBe(true);
    fireEvent.change(qq, { target: { value: '' } });
    expect(submit.disabled).toBe(false);
    expect(client.tauriInvoke).toHaveBeenCalledTimes(2);
  });

  it('blocks submission on invite IPC failure and retries without another preflight', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(PASS_RESULT);
    const { run, submit } = wizard();
    await act(async () => { fireEvent.click(run); });
    vi.mocked(client.tauriInvoke).mockRejectedValueOnce(new Error('busy'));
    fireEvent.change(screen.getByLabelText(/Discord/), { target: { value: fixture.form.discordInviteUrl } });
    const notice = await screen.findByRole('alert');
    expect(submit.disabled).toBe(true);
    fireEvent.click(within(notice).getByRole('button', { name: '重试' }));
    await waitFor(() => expect(submit.disabled).toBe(false));
    expect(api.preflightLaunchpadSubmission).toHaveBeenCalledTimes(1);
    expect(api.openUrl).not.toHaveBeenCalled();
  });

  it('discards a successful result before a same-key retry even when IPC rejects', async () => {
    api.preflightLaunchpadSubmission
      .mockResolvedValueOnce(PASS_RESULT)
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce(PASS_RESULT);
    const { run, submit } = wizard();
    await act(async () => { fireEvent.click(run); });
    expect(submit.disabled).toBe(false);
    fireEvent.click(run);
    expect(screen.queryByTestId('launchpad-preflight-checks')).toBeNull();
    await screen.findByText(/offline/);
    expect(submit.disabled).toBe(true);
    expect(screen.queryByTestId('launchpad-card-acme/hyper-term')).toBeNull();
    expect(api.openUrl).not.toHaveBeenCalled();
    await act(async () => { fireEvent.click(run); });
    expect(submit.disabled).toBe(false);
    expect(screen.queryByText(/offline/)).toBeNull();
  });

  it.each([{ expires_at: 1 }, { forge_host: '' }, { forge: 'gitea' }, { owner: 'other' }])(
    'rejects stale or inconsistent receipt metadata %j', async (patch) => {
      api.preflightLaunchpadSubmission.mockResolvedValueOnce({ ...PASS_RESULT, ...patch });
      const { run, submit, name } = wizard();
      await act(async () => { fireEvent.click(run); });
      expect(submit.disabled).toBe(true);
      expect(name.value).toBe('');
      expect(api.openUrl).not.toHaveBeenCalled();
    },
  );

  it('rejects a mismatched preflight even when the request sequence matches', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce({
      ...PASS_RESULT, canonical_id: 'acme/other', repo: 'other', repo_name: 'Other',
    });
    const { run, submit, name } = wizard();
    await act(async () => { fireEvent.click(run); });
    expect(name.value).toBe('');
    expect(submit.disabled).toBe(true);
    expect(screen.queryByTestId('launchpad-preflight-checks')).toBeNull();
    expect(api.openUrl).not.toHaveBeenCalled();
  });

  it('ignores late A after switching to B and requires a fresh check on return', async () => {
    let finish!: (result: LaunchpadPreflightResult) => void;
    api.preflightLaunchpadSubmission.mockImplementationOnce(
      () => new Promise((resolve) => { finish = resolve; }),
    );
    const { run, submit, repo, name } = wizard();
    fireEvent.click(run);
    fireEvent.change(repo, { target: { value: 'cb:acme/b' } });
    await act(async () => { finish(REVIEW_RESULT); });
    expect(name.value).toBe('');
    expect(screen.queryByTestId('launchpad-preflight-checks')).toBeNull();
    fireEvent.change(repo, { target: { value: 'acme/hyper-term' } });
    expect(submit.disabled).toBe(true);
    expect(api.openUrl).not.toHaveBeenCalled();
  });

  it('waits for the opener and retries without losing the form or rechecking', async () => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(PASS_RESULT);
    let rejectOpen!: (err: Error) => void;
    api.openUrl.mockImplementationOnce(() => new Promise((_, reject) => { rejectOpen = reject; }));
    const { run, submit, note, name, onClose } = wizard();
    await act(async () => { fireEvent.click(run); });
    expect(client.tauriInvoke).not.toHaveBeenCalled();
    await act(async () => { fireEvent.click(submit); });
    expect(submit.disabled).toBe(true);
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => { rejectOpen(new Error('opener denied')); });
    const notice = screen.getByRole('alert');
    expect(notice.classList.contains('inline-notice')).toBe(true);
    expect(notice.textContent).toContain('opener denied');
    expect(submit.disabled).toBe(false);
    expect(name.value).toBe('HyperTerm');
    expect(note.value).toBe('开源 + 工具 & 中文');
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => { fireEvent.click(submit); });
    expect(api.openUrl).toHaveBeenCalledTimes(2);
    expect(api.openUrl.mock.calls[1]).toEqual(api.openUrl.mock.calls[0]);
    expect(api.preflightLaunchpadSubmission).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it.each(['edit', 'unmount'])('drops an in-flight Issue link after %s', async (action) => {
    api.preflightLaunchpadSubmission.mockResolvedValueOnce(PASS_RESULT);
    const { run, submit, name, onClose, unmount } = wizard();
    await act(async () => { fireEvent.click(run); });
    let finish!: (url: string) => void;
    vi.mocked(client.tauriInvoke).mockImplementationOnce(() => new Promise<string>((resolve) => {
      finish = resolve;
    }));
    fireEvent.click(submit);
    if (action === 'edit') fireEvent.change(name, { target: { value: 'New' } });
    else unmount();
    await act(async () => { finish('https://github.com/stale'); });
    expect(api.openUrl).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });
});

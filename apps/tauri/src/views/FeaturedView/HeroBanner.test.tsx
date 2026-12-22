/** 测试精选顶部大卡的主操作与卡片共用的安装状态判定。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import React from 'react';
import i18n from '../../i18n';
import { CardTaskProvider } from '../../app/CardTaskStatus';
import { InstallActionButton } from '../../components/InstallActionButton';
import type { DownloadTaskItem } from '../../types';
import phases from '../../../../../tests/fixtures/card_task_phases.json';
import { HeroBanner } from './HeroBanner';
import { makeApp } from '../test-utils/filterFixture';

afterEach(cleanup);

const HERO = makeApp({ id: 'octo/hero', name: 'Hero', category: 'dev', platforms: ['windows'], stars: 100 });

function renderHero(install: React.ComponentProps<typeof HeroBanner>['install'], app = HERO) {
  const onOpenDetail = vi.fn();
  const onQuickInstall = vi.fn();
  render(
    <HeroBanner
      app={app}
      eyebrow="今日为你"
      install={install}
      actions={{ onOpenDetail, onQuickInstall }}
    />,
  );
  return { button: screen.getByTestId('featured-hero-action') as HTMLButtonElement, onOpenDetail, onQuickInstall };
}

describe('HeroBanner primary action', () => {
  it('get installs without opening detail', () => {
    const { button, onOpenDetail, onQuickInstall } = renderHero({ isInstalled: false, isManaged: null });
    expect(button.dataset.action).toBe('get');
    fireEvent.click(button);
    expect(onQuickInstall).toHaveBeenCalledWith(HERO.id);
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('managed opens detail', () => {
    const { button, onOpenDetail, onQuickInstall } = renderHero({ isInstalled: true, isManaged: true });
    expect(button.dataset.action).toBe('managed');
    fireEvent.click(button);
    expect(onOpenDetail).toHaveBeenCalledWith(HERO.id);
    expect(onQuickInstall).not.toHaveBeenCalled();
  });

  it('installed with managed list not loaded is disabled', () => {
    const { button } = renderHero({ isInstalled: true, isManaged: null });
    expect(button.dataset.action).toBe('unknown');
    expect(button.disabled).toBe(true);
  });

  it('no platforms degrades to view details', () => {
    const { button, onOpenDetail, onQuickInstall } = renderHero(
      { isInstalled: false, isManaged: false },
      makeApp({ id: 'octo/bare', name: 'Bare', category: 'dev', platforms: [] }),
    );
    expect(button.dataset.action).toBe('detail');
    fireEvent.click(button);
    expect(onOpenDetail).toHaveBeenCalledWith('octo/bare');
    expect(onQuickInstall).not.toHaveBeenCalled();
  });

  it('Enter on the card opens detail and prevents default; keys on the action button do not', () => {
    const { button, onOpenDetail } = renderHero({ isInstalled: false, isManaged: null });
    fireEvent.keyDown(button, { key: 'Enter' });
    expect(onOpenDetail).not.toHaveBeenCalled();
    const ev = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    screen.getByTestId('featured-hero').dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });
});

it('companion icons are capped, decorative and optional', () => {
  const companions = Array.from({ length: 8 }, (_, i) =>
    makeApp({ id: `octo/c${i}`, name: `C${i}`, category: 'dev', platforms: ['windows'] }));
  const banner = (list?: typeof companions) => (
    <HeroBanner
      app={HERO}
      eyebrow="今日为你"
      companions={list}
      install={{ isInstalled: false, isManaged: null }}
      actions={{ onOpenDetail: vi.fn(), onQuickInstall: vi.fn() }}
    />
  );
  const { container, rerender } = render(banner(companions));
  const visual = container.querySelector('.hero-visual')!;
  expect(visual.getAttribute('aria-hidden')).toBe('true');
  expect(visual.querySelectorAll('.hero-satellite')).toHaveLength(5);
  expect(visual.querySelector('button, a')).toBeNull();
  rerender(banner());
  expect(container.querySelectorAll('.hero-satellite')).toHaveLength(0);
});

it('cards and hero render shared byte/phase receipts and inspect terminal failures instead of quick installing', async () => {
  const language = i18n.language;
  await i18n.changeLanguage('en-US');
  try {
    const actions = { onOpenDetail: vi.fn(), onQuickInstall: vi.fn() };
    const status = { isInstalled: false, isManaged: false };
    const content = (tasks: Map<string, DownloadTaskItem>) => <CardTaskProvider tasks={tasks}>
      <HeroBanner app={HERO} eyebrow="featured" install={status} actions={actions}/>
      <InstallActionButton app={HERO} status={status} actions={actions}/>
    </CardTaskProvider>;
    const { rerender } = render(content(new Map()));
    for (const {state, bytes, total, label, action} of phases) {
      const task: DownloadTaskItem = {
        appId: HERO.id, rawAppId: HERO.id, appName: HERO.name, assetName: 'hero.bin', mode: 'install',
        status: state === 'error' || state === 'tampered' ? 'error' : state === 'installing'
          || state === 'restart_required' || state === 'install_needs_verification' ? state : 'downloading',
        fileVerdict: state === 'verified' || state === 'completed_unverified' ? state : undefined,
        isVerifying: state === 'verifying', isTampered: state === 'tampered',
        downloadedBytes: bytes, totalBytes: total, speedBytesPerSec: 0, startedAt: 1,
      };
      rerender(content(new Map([[HERO.id, task]])));
      const buttons = screen.getAllByRole('button', {name: label}) as HTMLButtonElement[];
      expect(buttons).toHaveLength(2);
      for (const button of buttons) {
        expect(button.disabled).toBe(action === 'installing');
        if (!button.disabled) {
          const calls = actions.onOpenDetail.mock.calls.length;
          fireEvent.click(button);
          expect(actions.onOpenDetail).toHaveBeenCalledTimes(calls + 1);
          expect(actions.onQuickInstall).not.toHaveBeenCalled();
        }
      }
    }
    rerender(content(new Map()));
    expect(screen.getByTestId('featured-hero-action').dataset.action).toBe('get');
  } finally { await i18n.changeLanguage(language); }
});

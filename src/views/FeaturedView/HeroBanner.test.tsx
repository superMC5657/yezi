/** 测试精选顶部大卡：同类小图标的分类匹配口径，以及主操作与卡片共用的安装状态判定。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import React from 'react';
import '../../i18n';
import { HeroBanner, pickHeroPeers } from './HeroBanner';
import { makeApp } from '../test-utils/filterFixture';

afterEach(cleanup);

const HERO = makeApp({ id: 'octo/hero', name: 'Hero', category: 'dev', platforms: ['windows'], stars: 100 });

describe('pickHeroPeers', () => {
  it('matches categories ignoring case and surrounding whitespace, excluding the hero itself', () => {
    const apps = [
      HERO,
      makeApp({ id: 'a/upper', name: 'Upper', category: ' Dev ', stars: 50 }),
      makeApp({ id: 'a/same', name: 'Same', category: 'dev', stars: 80 }),
      makeApp({ id: 'a/other', name: 'Other', category: 'media', stars: 999 }),
    ];
    expect(pickHeroPeers(HERO, apps).map((a) => a.id)).toEqual(['a/same', 'a/upper']);
  });
});

function renderHero(install: React.ComponentProps<typeof HeroBanner>['install'], app = HERO) {
  const onOpenDetail = vi.fn();
  const onQuickInstall = vi.fn();
  render(
    <HeroBanner
      app={app}
      eyebrow="今日为你"
      peers={[]}
      install={install}
      onOpenDetail={onOpenDetail}
      onQuickInstall={onQuickInstall}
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

  it('Enter on the card opens detail and prevents default; keys on the action button do not (F-36)', () => {
    const { button, onOpenDetail } = renderHero({ isInstalled: false, isManaged: null });
    fireEvent.keyDown(button, { key: 'Enter' });
    expect(onOpenDetail).not.toHaveBeenCalled();
    const ev = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    screen.getByTestId('featured-hero').dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });
});

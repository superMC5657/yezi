/** 测试精选顶部大卡的主操作与卡片共用的安装状态判定。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import React from 'react';
import '../../i18n';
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

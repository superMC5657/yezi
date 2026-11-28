/** 测试精选页货架卡片 `ShelfCard`：内容、整卡打开详情、主操作与反馈菜单不冒泡（F-36）。 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import React from 'react';
import '../../i18n';
import { ShelfCard } from './ShelfCard';
import { makeApp } from '../test-utils/filterFixture';

afterEach(cleanup);

const APP = makeApp({
  id: 'octo/tool',
  name: 'Octo Tool',
  owner: 'octo',
  category: 'dev',
  platforms: ['windows'],
  stars: 12345,
});

function renderCard(extra?: Partial<React.ComponentProps<typeof ShelfCard>>) {
  const onOpenDetail = vi.fn();
  const onQuickInstall = vi.fn();
  const onDismiss = vi.fn();
  render(
    <ShelfCard
      app={APP}
      reasonText="因为你收藏了 X"
      install={{ isInstalled: false, isManaged: null }}
      onOpenDetail={onOpenDetail}
      onQuickInstall={onQuickInstall}
      onDismiss={onDismiss}
      {...extra}
    />,
  );
  return { card: screen.getByTestId(`shelf-card-${APP.id}`), onOpenDetail, onQuickInstall, onDismiss };
}

describe('ShelfCard', () => {
  it('renders name, owner · category, description, reason and stars', () => {
    const { card } = renderCard();
    expect(card.querySelector('.app-name')?.textContent).toBe('Octo Tool');
    expect(card.querySelector('.featured-shelf-card-sub')?.textContent).toMatch(/^octo · /);
    expect(card.querySelector('.featured-shelf-card-desc')?.textContent).toBe('Octo Tool desc');
    expect(card.querySelector('.featured-shelf-card-reason')?.textContent).toBe('因为你收藏了 X');
    expect(card.querySelector('.app-tag-star')?.textContent).toContain('12.3k');
  });

  it('omits the reason line when absent', () => {
    const { card } = renderCard({ reasonText: undefined });
    expect(card.querySelector('.featured-shelf-card-reason')).toBeNull();
  });

  it('clicking the card opens detail; the install button installs without opening detail', () => {
    const { card, onOpenDetail, onQuickInstall } = renderCard();
    fireEvent.click(card);
    expect(onOpenDetail).toHaveBeenCalledWith(APP.id);
    onOpenDetail.mockClear();
    fireEvent.click(card.querySelector('.btn-install') as HTMLButtonElement);
    expect(onQuickInstall).toHaveBeenCalledWith(APP.id);
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('managed apps show the installed state shared with AppCard', () => {
    const { card } = renderCard({ install: { isInstalled: true, isManaged: true } });
    expect(card.querySelector('.btn-install')?.getAttribute('data-badge')).toBe('managed');
  });

  it('nested button keys do not open detail; Space on the card does and prevents scrolling (F-36)', () => {
    const { card, onOpenDetail } = renderCard();
    const install = card.querySelector('.btn-install') as HTMLButtonElement;
    fireEvent.keyDown(install, { key: 'Enter' });
    fireEvent.keyDown(install, { key: ' ' });
    const menu = screen.getByTestId(`feedback-menu-${APP.id}`);
    fireEvent.keyDown(menu, { key: 'Enter' });
    expect(onOpenDetail).not.toHaveBeenCalled();

    const ev = new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true });
    card.dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(onOpenDetail).toHaveBeenCalledTimes(1);
  });

  it('feedback menu dismisses without opening detail', () => {
    const { onOpenDetail, onDismiss } = renderCard();
    fireEvent.click(screen.getByTestId(`feedback-menu-${APP.id}`));
    fireEvent.click(screen.getByTestId(`dismiss-app-${APP.id}`));
    expect(onDismiss).toHaveBeenCalledWith(APP, 'app');
    expect(onOpenDetail).not.toHaveBeenCalled();
  });

  it('renders no feedback menu without onDismiss', () => {
    renderCard({ onDismiss: undefined });
    expect(screen.queryByTestId(`feedback-menu-${APP.id}`)).toBeNull();
  });
});

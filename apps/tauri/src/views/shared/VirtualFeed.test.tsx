import { cleanup, fireEvent, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { VirtualFeed } from './VirtualFeed';

const items = Array.from({ length: 200 }, (_, i) => ({ id: `app-${i + 1}` }));
const rowKey = (item: typeof items[number]) => item.id;
const isRoot = (el: HTMLElement) => el.matches('.content-area');
const rect = (height: number): DOMRect => new DOMRect(0, 0, 400, height);

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(function (this: HTMLElement) {
    return isRoot(this) ? 400 : 0;
  });
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (this: HTMLElement) {
    return isRoot(this) ? 400 : 40;
  });
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return rect(isRoot(this) ? 400 : 40);
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

it('mounts only nearby rows for a 200-row feed, opens the visible item and exposes the final row by scrolling', async () => {
  const open = vi.fn();
  const { container, getByRole, queryByRole } = render(
    <main className="content-area">
      <VirtualFeed items={items} rowKey={rowKey} estimateSize={40} gap={0}
        renderRow={(item) => <button onClick={() => open(item.id)}>{item.id}</button>} />
    </main>,
  );
  const cards = () => container.querySelectorAll('[data-feed-index]');
  await waitFor(() => expect(getByRole('button', { name: 'app-1' })).not.toBeNull());
  expect(cards().length).toBeLessThanOrEqual(16);
  expect(queryByRole('button', { name: 'app-200' })).toBeNull();
  fireEvent.click(getByRole('button', { name: 'app-1' }));
  expect(open).toHaveBeenLastCalledWith('app-1');
  fireEvent.scroll(container.querySelector('main')!, { target: { scrollTop: 7600 } });
  await waitFor(() => expect(getByRole('button', { name: 'app-200' })).not.toBeNull());
  expect(cards().length).toBeLessThanOrEqual(16);
  expect(queryByRole('button', { name: 'app-1' })).toBeNull();
  fireEvent.click(getByRole('button', { name: 'app-200' }));
  expect(open).toHaveBeenLastCalledWith('app-200');
});

it.each(['app-1', 'app-40'])('keeps the same focused element (%s) as a new page crosses the threshold', async (name) => {
  const feed = (count: number) => (
    <main className="content-area">
      <VirtualFeed items={items.slice(0, count)} rowKey={rowKey} estimateSize={40} gap={0}
        renderRow={(item) => <button>{item.id}</button>} />
    </main>
  );
  const { getByRole, container, rerender } = render(feed(40));
  const opener = getByRole('button', { name });
  opener.focus();
  expect(container.querySelectorAll('[data-feed-index]').length).toBe(40);
  rerender(feed(41));
  await waitFor(() => expect(container.querySelectorAll('[data-feed-index]').length).toBeLessThan(40));
  expect(getByRole('button', { name })).toBe(opener);
  expect(document.activeElement).toBe(opener);
});

it('renders the viewport when a zoomed, scrolled feed crosses the pagination threshold', () => {
  // The feed starts 880 layout pixels below the scroller, under a positioned section.
  vi.spyOn(HTMLElement.prototype, 'offsetParent', 'get').mockImplementation(function (this: HTMLElement) {
    return this.matches('.virtual-feed, section') ? this.parentElement : null;
  });
  vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (this: HTMLElement) {
    return this.matches('.virtual-feed') ? 80 : this.matches('section') ? 800 : 0;
  });
  vi.mocked(HTMLElement.prototype.getBoundingClientRect).mockImplementation(function (this: HTMLElement) {
    const root = this.closest('main');
    const top = this.matches('.virtual-feed') ? 880 - (root?.scrollTop ?? 0) : 0;
    return new DOMRect(0, top * 1.25, 500, isRoot(this) ? 500 : 50);
  });
  const feed = (count: number) => (
    <main className="content-area" style={{ zoom: 1.25 }}>
      <section>
        <VirtualFeed items={items.slice(0, count)} rowKey={rowKey} estimateSize={40} gap={0}
          renderRow={(item) => item.id} />
      </section>
    </main>
  );
  const { container, rerender, getByText } = render(feed(40));
  container.querySelector('main')!.scrollTop = 2080;
  rerender(feed(60));
  expect(getByText('app-31')).not.toBeNull();
  expect(getByText('app-40')).not.toBeNull();
});

it('reserves the full scroll extent while WebKit replaces virtual rows and spacers', () => {
  const { container } = render(
    <main className="content-area">
      <VirtualFeed items={items} rowKey={rowKey} estimateSize={40} gap={4} keepMountedKeys={['app-1']}
        renderRow={(item) => item.id} />
    </main>,
  );
  const root = container.querySelector('main')!;
  const list = container.querySelector<HTMLElement>('.virtual-feed')!;
  fireEvent.scroll(root, { target: { scrollTop: 2200 } });
  const spacer = list.querySelector('[data-virtual-gap]');
  expect(spacer).not.toBeNull();
  for (const scrollTop of [2640, 7920]) {
    fireEvent.scroll(root, { target: { scrollTop } });
    expect(list.querySelector('[data-virtual-gap]')).toBe(spacer);
    expect(list.style.minHeight).toBe('8796px');
    expect(list.querySelector(`[data-feed-index="${scrollTop / 44}"]`)).not.toBeNull();
  }
});

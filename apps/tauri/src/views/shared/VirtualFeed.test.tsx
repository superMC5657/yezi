import { fireEvent, render, waitFor } from '@testing-library/react';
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
afterEach(() => vi.restoreAllMocks());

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

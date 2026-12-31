// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { AppIcon, IconRevision } from '../src/components';
import { catalog } from '../src/catalog';

const app = { id: 'org/example', name: 'SomeApp', description: '', source: 'remote' };
const data = 'data:image/png;base64,AA==';
const icon = vi.fn<typeof catalog.icon>();

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(catalog, 'icon').mockImplementation(icon.mockReset());
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
    observe() { this.callback([{ isIntersecting: true }]); }
    disconnect() {}
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it.each(['error', 'missing', 'remote', 'decode'])('backs off online %s across mounts for 30 seconds', async failure => {
  const row = { ...app, id: 'org/' + failure };
  if (failure === 'error') icon.mockRejectedValueOnce(Error('offline'));
  if (failure === 'missing') icon.mockResolvedValueOnce(null);
  if (failure === 'remote') icon.mockResolvedValueOnce('https://example.invalid/icon.png');
  icon.mockResolvedValue(data);
  const mount = () => render(<AppIcon app={row} online />);
  const first = mount();
  await act(async () => {});
  if (failure === 'decode') fireEvent.error(first.container.querySelector('img')!);
  expect(first.container.querySelector('img')).toBeNull();
  expect(first.container.textContent).toBe('SA');
  first.unmount();
  vi.advanceTimersByTime(29_999);
  mount().unmount();
  expect(icon).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(1);
  const next = mount();
  await act(async () => {});
  expect(icon).toHaveBeenCalledTimes(2);
  expect(next.container.querySelector('img')?.src).toBe(data);
});

it('keeps local lookups independent of online failures and retries after an offline miss', async () => {
  icon.mockResolvedValueOnce(null).mockRejectedValueOnce(Error('timeout')).mockResolvedValueOnce(data);
  const view = render(<AppIcon app={app} online={false} />);
  await act(async () => {});
  view.rerender(<AppIcon app={app} online />);
  await act(async () => {});
  view.rerender(<AppIcon app={app} online={false} />);
  await act(async () => {});
  expect(icon.mock.calls).toEqual([[app.id, false], [app.id, true], [app.id, false]]);
  expect(view.container.querySelector('img')?.src).toBe(data);
});

it('shares an in-flight lookup and discards its result after changing apps', async () => {
  let finish!: (url: string) => void;
  icon.mockReturnValueOnce(new Promise(resolve => { finish = resolve; })).mockResolvedValue(data);
  const old = { ...app, id: 'org/old' };
  const view = render(<><AppIcon app={old} online /><AppIcon app={old} online /></>);
  expect(icon).toHaveBeenCalledTimes(1);
  view.rerender(<AppIcon app={{ ...app, id: 'org/new' }} online />);
  await act(async () => {});
  expect(view.container.querySelector('img')?.src).toBe(data);
  await act(async () => { finish('data:image/png;base64,AQ=='); });
  expect(icon).toHaveBeenCalledTimes(2);
  expect(view.container.querySelector('img')?.src).toBe(data);
});

it('isolates images, pending lookups and backoff when the same ID changes catalog source', async () => {
  const row = { ...app, id: 'org/changed' };
  const tree = (revision: number) => <IconRevision value={revision}><AppIcon app={row} online /></IconRevision>;
  let finish!: (url: string) => void;
  icon.mockResolvedValueOnce(data).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }))
    .mockResolvedValueOnce(null).mockResolvedValueOnce(data);
  const view = render(tree(1));
  await act(async () => {});
  expect(view.container.querySelector('img')?.src).toBe(data);
  view.rerender(tree(2));
  expect(view.container.querySelector('img')).toBeNull();
  view.rerender(tree(3));
  await act(async () => { finish(data); });
  expect(view.container.querySelector('img')).toBeNull();
  view.rerender(tree(4));
  await act(async () => {});
  expect(icon).toHaveBeenCalledTimes(4);
  expect(view.container.querySelector('img')?.src).toBe(data);
});

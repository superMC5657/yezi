// @vitest-environment jsdom
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { AppIcon } from '../src/components';
import { catalog } from '../src/catalog';
import { chooseIcon } from '../src/icons';
import { project } from '../src/project';
import { Revision } from '../src/revision';

const app = { id: 'org/example', name: 'SomeApp', description: '', source: 'remote' };
const data = 'data:image/png;base64,AA==';
const icon = vi.fn<typeof catalog.icon>();
const stored = vi.fn<typeof project.confirmedIcons>();

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(catalog, 'icon').mockImplementation(icon.mockReset());
  vi.spyOn(project, 'confirmedIcons').mockImplementation(stored.mockReset().mockImplementation(async ids => ids.map(() => null)));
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
  icon.mockRejectedValueOnce(Error('timeout'));
  stored.mockResolvedValueOnce([null]).mockResolvedValueOnce([null]).mockResolvedValueOnce([data]);
  const view = render(<AppIcon app={app} online={false} />);
  await act(async () => {});
  view.rerender(<AppIcon app={app} online />);
  await act(async () => {});
  view.rerender(<AppIcon app={app} online={false} />);
  await act(async () => {});
  expect(icon.mock.calls).toEqual([[app.id, true]]);
  expect(stored.mock.calls).toEqual(Array(3).fill([[app.id]]));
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
  const tree = (revision: number) => <Revision value={String(revision)}><AppIcon app={row} online /></Revision>;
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

it('fills a page of stored icons with one request per 48 rows and no online request offline', async () => {
  stored.mockImplementation(async ids => ids.map(id => id.endsWith('7') ? null : data));
  const rows = Array.from({ length: 50 }, (_, index) => ({ ...app, id: 'page/' + index }));
  const view = render(<>{rows.map(row => <AppIcon key={row.id} app={row} online={false} />)}</>);
  await act(async () => {});
  expect(stored.mock.calls.map(([ids]) => ids.length)).toEqual([48, 2]);
  expect(icon).not.toHaveBeenCalled();
  expect(view.container.querySelectorAll('img')).toHaveLength(45);
  expect(view.container.querySelectorAll('.app-icon-frame')).toHaveLength(50);
});

it('shows the stored icon while checking, and a failed or late answer never brings back an older one', async () => {
  const fresh = 'data:image/png;base64,AQ==';
  let check!: (url: string | null) => void;
  let local!: (urls: string[]) => void;
  stored.mockResolvedValueOnce([data]);
  icon.mockReturnValueOnce(new Promise(resolve => { check = resolve; }));
  const view = render(<AppIcon app={{ ...app, id: 'org/kept' }} online />);
  await act(async () => {});
  expect(view.container.querySelector('img')?.src).toBe(data);
  await act(async () => check(null));
  expect(view.container.querySelector('img')?.src).toBe(data);
  stored.mockReturnValueOnce(new Promise(resolve => { local = resolve; }));
  icon.mockResolvedValueOnce(fresh);
  view.rerender(<AppIcon app={{ ...app, id: 'org/raced' }} online />);
  await act(async () => {});
  await act(async () => local([data]));
  expect(view.container.querySelector('img')?.src).toBe(fresh);
});

it('applies a newly chosen source to every list showing the project, including initials', async () => {
  stored.mockResolvedValue([data, data]);
  const row = { ...app, id: 'wild/project' };
  const view = render(<><AppIcon app={row} online={false} /><AppIcon app={{ ...row, source: 'unknown' }} online={false} />
    <AppIcon app={{ ...row, id: 'wild/other' }} online={false} /></>);
  await act(async () => {});
  act(() => chooseIcon('', 'wild/project', 'data:image/png;base64,AQ=='));
  expect(Array.from(view.container.querySelectorAll('img'), image => image.src.slice(-4))).toEqual(['AQ==', 'AQ==']);
  act(() => chooseIcon('', 'wild/project', null));
  expect(view.container.querySelectorAll('img')).toHaveLength(0);
});

it('keeps a chosen source only for the catalog and account it was made in', async () => {
  const row = { ...app, id: 'wild/scoped' };
  const at = (revision: string) => <Revision.Provider value={revision}><AppIcon app={row} online={false} /></Revision.Provider>;
  const view = render(at('1'));
  await act(async () => {});
  act(() => chooseIcon('1', row.id, 'data:image/png;base64,AQ=='));
  expect(view.container.querySelector('img')).toBeTruthy();
  view.rerender(at('2'));
  await act(async () => {});
  expect(view.container.querySelector('img')).toBeNull();
  // A choice made in the new scope drops the earlier ones, so going back shows nothing either.
  act(() => chooseIcon('2', 'wild/else', null));
  view.rerender(at('1'));
  await act(async () => {});
  expect(view.container.querySelector('img')).toBeNull();
});

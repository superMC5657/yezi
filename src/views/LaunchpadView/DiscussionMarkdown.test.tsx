/** 讨论正文 Markdown 图片收敛测试：真实 Tauri 下远端图片经后端缓存转 data: URI，失败保持占位。 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render } from '@testing-library/react';

const api = vi.hoisted(() => ({
  fetchOrCacheAssetUrl: vi.fn(),
  openUrl: vi.fn(),
}));
vi.mock('../../services/api', () => ({ tauriApi: api }));

import { ASSET_PLACEHOLDER_SRC, __resetAssetCacheForTests } from '../../services/assetCache';
import { DiscussionMarkdown } from './DiscussionMarkdown';

(globalThis as Record<string, unknown>)['IS_REACT_ACT_ENVIRONMENT'] = true;

const w = window as unknown as Record<string, unknown>;
const IMG = 'https://raw.githubusercontent.com/o/r/main/shot.png';
const DATA = 'data:image/png;base64,iVBO';

async function flush(): Promise<void> {
  for (let i = 0; i < 8; i += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

beforeEach(() => {
  __resetAssetCacheForTests();
  api.fetchOrCacheAssetUrl.mockReset();
  api.openUrl.mockReset();
  w['__TAURI_INTERNALS__'] = { invoke: vi.fn() };
});

afterEach(() => {
  cleanup();
  delete w['__TAURI_INTERNALS__'];
  delete w['__YEZI_DEMO_MOCK__'];
});

describe('DiscussionMarkdown 图片收敛', () => {
  it('真实 Tauri：首屏透明占位，后端返回 data: 后回填实图', async () => {
    let resolveImg: (v: string) => void = () => {};
    api.fetchOrCacheAssetUrl.mockImplementation(
      () => new Promise<string>((r) => (resolveImg = r)),
    );

    const { container } = render(<DiscussionMarkdown body={`![shot](${IMG})`} />);
    const imgBefore = container.querySelector('img');
    expect(imgBefore?.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);

    await flush();
    expect(api.fetchOrCacheAssetUrl).toHaveBeenCalledWith(IMG, '');

    await act(async () => resolveImg(DATA));
    await flush();
    const resolvedImg = container.querySelector('img');
    expect(resolvedImg?.getAttribute('src')).toBe(DATA);

    fireEvent.click(resolvedImg!);
    expect(api.openUrl).toHaveBeenCalledWith(IMG);
  });

  it('真实 Tauri：后端失败时保持透明占位，不回落远端 URL', async () => {
    api.fetchOrCacheAssetUrl.mockRejectedValue(new Error('offline'));
    const { container } = render(<DiscussionMarkdown body={`![shot](${IMG})`} />);
    await flush();

    const img = container.querySelector('img');
    expect(img?.getAttribute('src')).toBe(ASSET_PLACEHOLDER_SRC);
    expect(container.innerHTML).not.toContain(IMG);
  });

  it('Demo mock 下原样直出远端图片，不调用后端', async () => {
    w['__YEZI_DEMO_MOCK__'] = true;
    const { container } = render(<DiscussionMarkdown body={`![shot](${IMG})`} />);
    expect(container.querySelector('img')?.getAttribute('src')).toBe(IMG);
    expect(api.fetchOrCacheAssetUrl).not.toHaveBeenCalled();
  });
});

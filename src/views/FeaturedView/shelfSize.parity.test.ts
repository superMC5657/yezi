/** 校验精选页每排货架卡片数 `SHELF_CARD_MAX` 与后端组装器 `SHELF_SIZE` 一致。 */
import { describe, expect, it } from 'vitest';
import { readRustSource, rustNumberConst } from '../../test-utils/rustSource';
import { SHELF_CARD_MAX } from './ShelfCard';

const FEATURED_RS = 'crates/yezi-core/src/recommend/featured.rs';

describe('featured shelf size parity', () => {
  it('SHELF_CARD_MAX equals Rust SHELF_SIZE', () => {
    const shelfSize = rustNumberConst(readRustSource(FEATURED_RS), 'SHELF_SIZE');
    expect(shelfSize, `SHELF_SIZE not found in ${FEATURED_RS}`).not.toBeNull();
    expect(SHELF_CARD_MAX).toBe(shelfSize);
  });
});

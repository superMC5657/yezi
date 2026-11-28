/** 校验精选页每排货架卡片数 `SHELF_CARD_MAX` 与后端组装器 `SHELF_SIZE` 一致。 */
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { SHELF_CARD_MAX } from './ShelfCard';

const here = path.dirname(fileURLToPath(import.meta.url));
const featuredRs = path.resolve(here, '../../../src-tauri/src/github/featured.rs');

describe('featured shelf size parity', () => {
  it('SHELF_CARD_MAX equals Rust SHELF_SIZE', () => {
    const m = fs.readFileSync(featuredRs, 'utf8').match(/pub const SHELF_SIZE\s*:\s*usize\s*=\s*(\d+)\s*;/);
    expect(m, `SHELF_SIZE not found in ${featuredRs}`).not.toBeNull();
    expect(SHELF_CARD_MAX).toBe(Number(m![1]));
  });
});

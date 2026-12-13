import { readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

/** 递归列出目录下的非测试源码（.ts / .tsx / .css），供源码扫描类契约测试使用。 */
export function listSourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) return listSourceFiles(full);
    return /\.(tsx?|css)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [full] : [];
  });
}

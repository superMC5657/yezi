/** 测试辅助：读取 Rust 源文件里的常量字面量，供前后端常量一致性（parity）测试使用。 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../..');

/** 读取仓库内的 Rust 源文件，`relPath` 相对仓库根目录。 */
export function readRustSource(relPath: string): string {
  return fs.readFileSync(path.join(REPO_ROOT, relPath), 'utf8');
}

/** 解析 `const NAME: TYPE = <字面量>;` 的值：字符串去掉引号，其余原样返回；缺失返回 null。 */
export function rustConst(source: string, name: string): string | null {
  const m = source.match(new RegExp(`const\\s+${name}\\s*:\\s*[^=;]+=\\s*([^;]+);`));
  if (!m) return null;
  const literal = m[1].trim();
  return literal.match(/^"([^"]*)"$/)?.[1] ?? literal;
}

/** 数值常量（`f64` / `usize` 等）；缺失或不是数字时返回 null。 */
export function rustNumberConst(source: string, name: string): number | null {
  const literal = rustConst(source, name);
  if (literal === null) return null;
  const value = Number(literal);
  return Number.isFinite(value) ? value : null;
}

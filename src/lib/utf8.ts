/** 计算字符串 UTF-8 字节长度（供持久化载荷体积预检）。 */
export function utf8ByteLength(s: string): number {
  try {
    return new TextEncoder().encode(s).length;
  } catch {
    try {
      const buf = (
        globalThis as unknown as { Buffer?: { byteLength(x: string, e: string): number } }
      ).Buffer;
      if (buf) return buf.byteLength(s, 'utf8');
    } catch {
      // 忽略回退异常，走字符长度近似
    }
    return s.length;
  }
}

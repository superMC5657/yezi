// 首字母缩写徽章（如 RustDesk -> RD，LocalSend -> LS）；名称没有可读字符时返回 `null`。
export function getInitials(name: string): string | null {
  const clean = name.replace(/[^\w\s\u4e00-\u9fa5]/g, '').trim();
  if (!clean) return null;
  const words = clean.split(/\s+/);
  if (words.length >= 2) return (words[0][0] + words[1][0]).toUpperCase();
  const camelParts = clean.match(/[A-Z][a-z0-9]*/g);
  if (camelParts && camelParts.length >= 2) {
    return (camelParts[0][0] + camelParts[1][0]).toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}

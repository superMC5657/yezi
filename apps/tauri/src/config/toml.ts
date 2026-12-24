/** `config/yezi.toml` 的最小解析器，运行时与打包配置共用，不依赖 Vite。 */

function stripTomlComment(line: string): string {
  let inDouble = false;
  let inSingle = false;
  let escaped = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (inDouble) {
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (inSingle) {
      if (ch === "'") inSingle = false;
      continue;
    }
    if (ch === '"') inDouble = true;
    else if (ch === "'") inSingle = true;
    else if (ch === '#') return line.slice(0, i);
  }
  return line;
}

export function unquoteTomlString(raw: string): string | null {
  const s = raw.trim();
  if (s.startsWith('"') && s.endsWith('"') && s.length >= 2) {
    return s
      .slice(1, -1)
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\');
  }
  if (s.startsWith("'") && s.endsWith("'") && s.length >= 2) {
    return s.slice(1, -1);
  }
  return null;
}

/** 按 `[段名]` 拆出键与原始值文本，只支持 `config/yezi.toml` 用到的写法。 */
export function parseTomlSections(toml: string): Record<string, Record<string, string>> {
  const sections: Record<string, Record<string, string>> = {};
  let current = '';
  const lines = toml.split(/\r?\n/);

  for (let i = 0; i < lines.length; i++) {
    const clean = stripTomlComment(lines[i]).trim();
    if (!clean) continue;

    const headerMatch = /^\[([a-zA-Z0-9_.-]+)\]$/.exec(clean);
    if (headerMatch) {
      current = headerMatch[1];
      if (!sections[current]) sections[current] = {};
      continue;
    }

    const eqIdx = clean.indexOf('=');
    if (eqIdx === -1) continue;
    const key = clean.slice(0, eqIdx).trim();
    let val = clean.slice(eqIdx + 1).trim();

    if (val.startsWith('[') && !val.endsWith(']')) {
      while (i + 1 < lines.length && !val.includes(']')) {
        i++;
        const nextClean = stripTomlComment(lines[i]).trim();
        if (nextClean) val += ` ${nextClean}`;
      }
    }

    if (!sections[current]) sections[current] = {};
    sections[current][key] = val;
  }

  return sections;
}

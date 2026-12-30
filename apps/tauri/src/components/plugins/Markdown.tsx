import { Fragment, useMemo, type ReactNode } from 'react';
import { Marked, type Token, type Tokens } from 'marked';

// A separate instance, so extensions registered for the README never apply to plugin output.
const parser = new Marked();
const DEPTH = 32;
const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00A0' };

function decode(text: string) {
  return text.replace(/&(?:#(\d{1,7})|#x([\da-f]{1,6})|(\w+));/gi, (raw, dec?: string, hex?: string, name?: string) => {
    if (name) return Object.prototype.hasOwnProperty.call(ENTITIES, name) ? ENTITIES[name] : raw;
    const code = dec ? parseInt(dec, 10) : parseInt(hex!, 16);
    return code > 0 && code <= 0x10FFFF ? String.fromCodePoint(code) : raw;
  });
}

function children(tokens: Token[] | undefined, depth: number): ReactNode {
  return tokens?.map((token, i) => <Fragment key={i}>{node(token, depth + 1)}</Fragment>);
}

function node(token: Token, depth: number): ReactNode {
  if (depth > DEPTH) return token.raw;
  const inner = 'tokens' in token && token.tokens ? children(token.tokens, depth) : undefined;
  switch (token.type) {
    case 'space': case 'def': return null;
    case 'heading': {
      const Tag = `h${token.depth}` as 'h1';
      return <Tag>{inner}</Tag>;
    }
    case 'paragraph': return <p>{inner}</p>;
    case 'strong': return <strong>{inner}</strong>;
    case 'em': return <em>{inner}</em>;
    case 'del': return <del>{inner}</del>;
    case 'blockquote': return <blockquote>{inner}</blockquote>;
    case 'hr': return <hr />;
    case 'br': return <br />;
    case 'code': return <pre><code>{token.text}</code></pre>;
    case 'codespan': return <code>{token.text}</code>;
    case 'checkbox': return token.checked ? '☑ ' : '☐ ';
    case 'list': {
      const { ordered, start, items } = token as Tokens.List;
      const rows = items.map((item, i) => <li key={i}>{children(item.tokens, depth + 1)}</li>);
      return ordered ? <ol start={Number(start) || undefined}>{rows}</ol> : <ul>{rows}</ul>;
    }
    case 'table': {
      const { header, rows } = token as Tokens.Table;
      const cells = (row: Tokens.TableCell[], Tag: 'th' | 'td') => row.map((cell, i) =>
        <Tag key={i} align={cell.align ?? undefined}>{children(cell.tokens, depth + 1)}</Tag>);
      return <table><thead><tr>{cells(header, 'th')}</tr></thead>
        <tbody>{rows.map((row, i) => <tr key={i}>{cells(row, 'td')}</tr>)}</tbody></table>;
    }
    // The target is dropped on purpose: only the words of a link or image are shown.
    case 'link': case 'image': return inner ?? decode(token.text);
    case 'text': return inner ?? decode(token.text);
    case 'html': return token.block ? <p className="plugin-result">{token.raw}</p> : token.raw;
    case 'escape': return token.text;
    default: return token.raw;
  }
}

/**
 * Plugin output as React elements. HTML stays text, and links and images have no target,
 * so reading a result never opens or requests anything.
 */
export function PluginMarkdown({ source }: { source: string }) {
  const content = useMemo(() => {
    try {
      return children(parser.lexer(source), 0);
    } catch {
      // Nesting beyond what the parser can follow.
      return <p className="plugin-result">{source}</p>;
    }
  }, [source]);
  return <div className="readme-markdown-body">{content}</div>;
}

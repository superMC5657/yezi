import { GFM, parser } from "@lezer/markdown"
import { PluginError } from "@yezi/plugin-sdk/v2"

const markdown = parser.configure(GFM)
const immutable = new Set([
  "FencedCode", "CodeBlock", "LinkReference", "HTMLBlock", "HTMLTag", "Comment", "CommentBlock",
  "ProcessingInstruction", "ProcessingInstructionBlock",
  "HorizontalRule", "HeaderMark", "ListMark", "QuoteMark", "TableDelimiter", "TaskMarker", "Escape", "Entity",
  "LinkMark", "LinkTitle", "LinkLabel", "URL", "Autolink", "EmphasisMark", "StrikethroughMark", "HardBreak",
])
type Range = { from: number, to: number }
type Fragment = Range & { text: string, literals: string[] }

const literal = new RegExp([
  /⟦|⟧|\{\{[^{}\n]+\}\}|\$?\{[^{}\n]+\}|\$[A-Za-z_]\w*|%(?:\d+\$)?[sdif]|%[A-Za-z_]\w*%/,
  /(?:https?|ftp):\/\/[^\s<>]+|www\.[^\s<>]+/,
  /(?:^|\b)(?:Windows|macOS|Ubuntu|Android|iOS) (?:Server )?\d+(?:\.\d+)*/,
  /\bv?\d+(?:\.\d+)+(?:-[\w-]+(?:\.[\w-]+)*)?(?:\+[\w-]+(?:\.[\w-]+)*)?\b/,
  /(?<![\w.-])(?:[A-Za-z]:)?(?:\.{0,2}[\\/])?(?:[\w.-]+[\\/])*[\w-]+(?:\.[A-Za-z][A-Za-z0-9_-]{0,15})+\b/,
  // In prose, treat a conjunction or preposition as the end of an unfenced command.
  /\b(?:npm|npx|bun|pnpm|yarn|cargo|git|pip3?|python3?|docker|brew|winget|sudo|curl|sh|bash|powershell|yezi-demo)[ \t]+[A-Za-z0-9@%_:./\\=+-]+(?:[ \t]+(?!(?:and|or|then|so|before|after|once|when|while|if|for|with|without|on|to|from|in|as|until|but|instead|again|first|now|every|during|only|using|where)\b)[A-Za-z0-9@%_:./\\=+-]+)*(?<!\.)/,
  /(?:^|\s)\$ [^\n]+|--[a-zA-Z][\w-]*(?:=[\w.-]+)?/,
].map(r => r.source).join("|"), "gu")

function syntax(text: string) {
  const fixed: Range[] = []
  const inline: Range[] = []
  const structure: string[] = []
  markdown.parse(text).iterate({
    enter(node) {
      const { name, from, to } = node
      structure.push(name)
      if (name === "InlineCode" && !/[\n\r]/.test(text.slice(from, to))) {
        inline.push({ from, to })
        structure.push(text.slice(from, to))
        return false
      }
      // A shortcut or collapsed reference also uses its display text as the destination key.
      const shortcut = (name === "Link" || name === "Image") &&
        !node.node.getChild("URL") && (!node.node.getChild("LinkLabel") || text.slice(from, to).endsWith("[]"))
      if (immutable.has(name) || name === "InlineCode" || shortcut) {
        fixed.push({ from, to })
        structure.push(text.slice(from, to))
        return false
      }
    },
    leave() { structure.push("/") },
  })
  return { fixed, inline, shape: JSON.stringify(structure) }
}

function invalid(): never { throw new PluginError("invalid_output") }

/** Only prose crosses the gateway. Spans and all original line endings stay local. */
export function plan(source: string) {
  const { fixed, inline, shape } = syntax(source)
  const fragments: Fragment[] = []
  let nextCode = 0
  function unit(from: number, to: number) {
    const raw = source.slice(from, to)
    if (!raw.trim()) return
    from += raw.length - raw.trimStart().length
    to -= raw.length - raw.trimEnd().length
    const literals: string[] = []
    const protect = (s: string) => "⟦" + (literals.push(s) - 1) + "⟧"
    let cursor = from
    let text = ""
    while (nextCode < inline.length && inline[nextCode].from < to) {
      const code = inline[nextCode++]
      text += source.slice(cursor, code.from).replace(literal, protect) + protect(source.slice(code.from, code.to))
      cursor = code.to
    }
    text += source.slice(cursor, to).replace(literal, protect)
    if (/\p{L}/u.test(text)) fragments.push({ from, to, text, literals })
  }
  let start = 0
  for (const { from, to } of [...fixed, { from: source.length, to: source.length }]) {
    for (const line of source.slice(start, from).matchAll(/[^\r\n]+/g)) {
      unit(start + line.index!, start + line.index! + line[0].length)
    }
    start = to
  }
  if (!fragments.length) throw new PluginError("invalid_input")
  return {
    payload: JSON.stringify(fragments.map(({ text }, id) => ({ id, text }))),
    restore(answer: unknown) {
      if (!Array.isArray(answer) || answer.length !== fragments.length) invalid()
      let at = 0
      let output = ""
      for (const [id, fragment] of fragments.entries()) {
        const item = answer[id]
        if (item?.id !== id || typeof item.text !== "string" || Object.keys(item).length !== 2) invalid()
        const translated: string = item.text.trim()
        if (!/\p{L}/u.test(translated) || /\p{Cc}|[<>]|(?:javascript|vbscript|data|https?|file)\s*:|www\./iu.test(item.text)) invalid()
        let n = 0
        const restored = translated.replace(/⟦\d+⟧|[⟦⟧]/g, tag => {
          if (tag !== "⟦" + n + "⟧" || n >= fragment.literals.length) invalid()
          return fragment.literals[n++]
        })
        if (n !== fragment.literals.length) invalid()
        output += source.slice(at, fragment.from) + restored
        at = fragment.to
      }
      output += source.slice(at)
      if (syntax(output).shape !== shape) invalid()
      return output
    },
  }
}

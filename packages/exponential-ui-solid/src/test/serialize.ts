// FEED-128: the canonical DOM string both parity harnesses compare
// (src/test/parity.ts for surfaces, src/test/element-parity.ts for the
// primitive sets): attributes SORTED, the framework-generated ids (Radix
// `radix-…`, React `:r0:`/`«r0»`/`_r_0_`, Solid `cl-…`) renamed in order of
// appearance (references to them — `aria-controls`, `aria-labelledby`,
// `aria-describedby`, `for`, … — follow the rename). The id rules are the
// browser gate's (@exponential_app/eui/conformance/parity-compare.ts), one
// list.

import { ID_ATTRIBUTES, isGeneratedId } from "../../../exponential-ui/conformance/parity-compare"

/** The browser gate's generated-id rule (parity-compare.ts) PLUS the
 *  jsdom-only forms: a token STARTING with one of the generated prefixes
 *  (natives/inputs-parity.ts folds React's `_r_1_` into `cl-r1`) and a bare
 *  `r<n>`. */
const JSDOM_GENERATED_ID = /^(radix-|cl-|:r|«r|_r_|r[0-9a-z]+$)/
const generatedId = (token: string) => isGeneratedId(token) || JSDOM_GENERATED_ID.test(token)

const escapeAttr = (v: string) => v.replace(/&/g, `&amp;`).replace(/"/g, `&quot;`).replace(/</g, `&lt;`)
const escapeText = (v: string) => v.replace(/&/g, `&amp;`).replace(/</g, `&lt;`).replace(/>/g, `&gt;`)

/** An element as a canonical string: attributes sorted by name, generated
 *  ids renamed (`$id1`, `$id2`… in document order), adjacent text merged,
 *  comments and `<script>` dropped. */
export function serializeDom(el: Element): string {
  const ids = new Map<string, string>()
  const rename = (token: string) => {
    if (!generatedId(token)) return token
    let hit = ids.get(token)
    if (!hit) {
      hit = `$id${ids.size + 1}`
      ids.set(token, hit)
    }
    return hit
  }
  // One element per line, indented: a parity diff names the element.
  const walk = (node: Node, depth: number): string => {
    const pad = `  `.repeat(depth)
    if (node.nodeType === 3) return node.nodeValue ? `${pad}${JSON.stringify(escapeText(node.nodeValue))}\n` : ``
    if (node.nodeType !== 1) return ``
    const e = node as Element
    const attrs = Array.from(e.attributes)
      .map((a) => [a.name, ID_ATTRIBUTES.has(a.name) ? a.value.split(/\s+/).map(rename).join(` `) : a.value] as const)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([n, v]) => ` ${n}="${escapeAttr(v)}"`)
      .join(``)
    // Adjacent text nodes merge (React and Solid split text differently).
    const kids: Node[] = []
    for (const c of Array.from(e.childNodes)) {
      const prev = kids[kids.length - 1]
      if (c.nodeType === 3 && prev?.nodeType === 3) kids[kids.length - 1] = document.createTextNode(`${prev.nodeValue ?? ``}${c.nodeValue ?? ``}`)
      else if ((c.nodeType === 1 && (c as Element).localName !== `script`) || c.nodeType === 3) kids.push(c)
    }
    if (e.localName === `style`) return `${pad}<style${attrs}>${escapeText(e.textContent ?? ``)}</style>\n`
    return `${pad}<${e.localName}${attrs}>\n${kids.map((k) => walk(k, depth + 1)).join(``)}${pad}</${e.localName}>\n`
  }
  return walk(el, 0)
}

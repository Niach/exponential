import { describe, expect, it } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"

// #EXP-2440: the standing review rule "no nested cards". One card level only: a card's content is rows,
// sections or a plain block, never another bordered or filled box. Every genUI tree any fixture pins
// (the `*-view.json` builders' trees, results, design-system pages…) is walked: a card node has no card
// (or boxed CodeBlock) descendant.

type Node = Record<string, unknown>

const dir = join(import.meta.dir, `..`, `fixtures`)

const isNode = (v: unknown): v is Node => typeof v === `object` && v !== null && !Array.isArray(v)

const props = (n: Node): Node => (isNode(n.props) ? n.props : n)

/** A bordered or filled card: Card and its kin, a card-surface Row, a Box styled as a card. */
const isCard = (n: Node): boolean => {
  const c = n.component
  if (c === `Card` || c === `MediaCard` || c === `DockCard`) return true
  if (c === `Row`) return props(n).surface === `card`
  if (c === `Box`) {
    const style = isNode(n.style) ? n.style : isNode(props(n).style) ? (props(n).style as Node) : null
    return !!style && style.borderRadius != null && (style.borderWidth != null || style.backgroundColor != null)
  }
  return false
}

/** What may not sit inside a card: another card, or a CodeBlock (its own bordered box, #EXP-2451). */
const isBox = (n: Node): boolean => isCard(n) || n.component === `CodeBlock`

const nestedCards = (v: unknown, path: string, outer: string | null, out: string[]): void => {
  if (Array.isArray(v)) {
    v.forEach((c, i) => nestedCards(c, `${path}[${i}]`, outer, out))
    return
  }
  if (!isNode(v)) return
  let inside = outer
  if (typeof v.component === `string`) {
    const label = `${v.component}(${typeof v.id === `string` ? v.id : `?`})`
    if (outer && isBox(v)) out.push(`${outer} > ${label} at ${path}`)
    if (isCard(v)) inside = label
  }
  for (const [k, c] of Object.entries(v)) nestedCards(c, `${path}.${k}`, inside, out)
}

const files = readdirSync(dir).filter((f) => f.endsWith(`.json`))

describe(`no nested cards (#EXP-2440)`, () => {
  it(`walks the fixtures`, () => expect(files.length).toBeGreaterThan(0))

  it.each(files)(`%s: no card holds a card`, (file) => {
    const out: string[] = []
    nestedCards(JSON.parse(readFileSync(join(dir, file), `utf8`)), file, null, out)
    expect(out).toEqual([])
  })

  it(`flags a card in a card`, () => {
    const out: string[] = []
    const tree = {
      id: `a`,
      component: `Card`,
      children: [
        { id: `b`, component: `Stack`, children: [{ id: `c`, component: `Row`, props: { title: `x`, surface: `card` } }] },
        { id: `d`, component: `CodeBlock`, props: { code: `` } },
      ],
    }
    nestedCards(tree, `t`, null, out)
    expect(out).toHaveLength(2)
    nestedCards({ id: `e`, component: `Card`, children: [{ id: `f`, component: `Row`, props: { title: `x` } }] }, `t`, null, out)
    expect(out).toHaveLength(2)
  })
})

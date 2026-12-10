import { afterAll, beforeAll } from "vitest"

// #EXP-2612/2613/2614/2662: jsdom parses every `<style>` it attaches
// (@acemir/cssom), and genUI's sheet rides inline: each surface mounts
// BASE_CSS + the theme (~310 KB, its longest line ~160 KB) and AppMarkdown
// puts the same into the head. The parser's at-rule check scans back with a
// `{(?!.*{)|…` regex, quadratic on a long line: ~150 ms per mount warm, 300+
// cold, and 5-10x that on a loaded CI shard (where these tests passed 5 s).
// Getting computed styles then walks those rules too.
//
// A test that pins the DOM (text, roles, classes, test ids), never the
// cascade, calls this at module scope: genUI's sheets (`data-xui-style`, the
// `xui-*` head sheet) keep their text but are not parsed (`sheet` = null);
// every other `<style>` parses as before. Restored after the file.

type StyleImpl = {
  sheet: unknown
  getAttributeNS(namespace: string | null, name: string): string | null
  _updateAStyleBlock(): void
}

function isGenUiSheet(style: StyleImpl): boolean {
  return style.getAttributeNS(null, `data-xui-style`) !== null || (style.getAttributeNS(null, `id`) ?? ``).startsWith(`xui-`)
}

/** jsdom's HTMLStyleElement implementation prototype (behind the wrapper's
 *  `Symbol(impl)`), or null when the environment is not jsdom. */
function styleImplPrototype(): { _updateAStyleBlock(this: StyleImpl): void } | null {
  if (typeof document === `undefined`) return null
  const probe = document.createElement(`style`) as unknown as Record<symbol, unknown>
  const key = Object.getOwnPropertySymbols(probe).find((symbol) => symbol.description === `impl`)
  let proto = key ? Object.getPrototypeOf(probe[key]) : null
  while (proto && !Object.prototype.hasOwnProperty.call(proto, `_updateAStyleBlock`)) proto = Object.getPrototypeOf(proto)
  return proto
}

export function skipGenUiSheetParsing(): void {
  let restore: (() => void) | null = null
  beforeAll(() => {
    const proto = styleImplPrototype()
    if (!proto) return
    const original = proto._updateAStyleBlock
    proto._updateAStyleBlock = function (this: StyleImpl) {
      if (!this.sheet && isGenUiSheet(this)) return
      original.call(this)
    }
    restore = () => {
      proto._updateAStyleBlock = original
    }
  })
  afterAll(() => {
    restore?.()
    restore = null
  })
}

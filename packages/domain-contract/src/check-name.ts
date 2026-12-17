/** #EXP-2857 / #EXP-2875: a check's name as DATA in a line a session reads.
 *  The name comes from a workflow the branch's author writes, so nothing
 *  invisible or reordering survives (controls, format chars incl. bidi,
 *  zero-width and tag characters, line/paragraph separators, private-use,
 *  unassigned, variation selectors), no backticks, whitespace collapsed,
 *  cut at `max` code points, wrapped in backticks. */
export function checkNameAsData(name: string, max = 80): string {
  const clean = name
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Co}\p{Cn}\p{Variation_Selector}]/gu, ` `)
    .replaceAll(`\``, ``)
    .replace(/\s+/gu, ` `)
    .trim()
  const points = Array.from(clean)
  return `\`${points.length > max ? `${points.slice(0, max - 1).join(``)}…` : clean}\``
}

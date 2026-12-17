// #EDE-297: advisory checks over a surface. Never refusals: a warning names
// what a person would miss (an icon-only Button nobody can read without a
// tooltip), the document still applies. eDE's `exponential-ui validate` runs
// the same rule (apps/ede/crates/ede-ui `lint`).

import type { NestedNode } from "./types"

export interface LintWarning {
  /** The node's authored id. */
  id: string
  code: `ICON_BUTTON_NO_TOOLTIP`
  message: string
}

const ICON_SIZES: ReadonlySet<string> = new Set([`icon`, `icon-xs`])

/** An icon-only Button: an icon and either an icon size or no label. */
export function isIconOnlyButton(node: NestedNode): boolean {
  if (node.component !== `Button`) return false
  const props = node.props ?? {}
  if (props.icon === undefined || props.icon === null || props.icon === ``) return false
  const label = props.label
  return (typeof props.size === `string` && ICON_SIZES.has(props.size)) || label === undefined || label === null || label === ``
}

/** The warnings of a nested tree: every icon-only Button with no Tooltip
 *  around it (a Tooltip ancestor, at any depth: around its Menu, its Row). */
export function lintSurface(root: NestedNode): LintWarning[] {
  const out: LintWarning[] = []
  const walk = (n: NestedNode, tipped: boolean): void => {
    const inside = tipped || n.component === `Tooltip`
    if (!inside && isIconOnlyButton(n))
      out.push({ id: n.id, code: `ICON_BUTTON_NO_TOOLTIP`, message: `an icon-only Button needs a Tooltip around it (content = what it does)` })
    for (const c of n.children ?? []) walk(c, inside)
    for (const s of Object.values(n.slots ?? {})) walk(s, inside)
  }
  walk(root, false)
  return out
}

// FEED-316 (catalog `menuItemKind` `switch`): a Menu switch entry = a
// checkbox entry (role menuitemcheckbox, the same `select {value, checked}`,
// the menu stays open) drawn with THE compact Switch at the row's end
// instead of the leading check mark. The picture IS the Switch's own
// `Switch/track` + `Switch/thumb` recipe parts at `size: compact`, so a
// theme's Switch rules reach it; it is a picture of the state, not a second
// control (the ROW toggles): aria-hidden, no id. React and Solid share it.

import { partClass, propAttribute } from "./theme-css"

export interface MenuSwitchPart {
  class: string
  attrs: Record<string, string>
}

/** The track and thumb attributes of a menu row's compact Switch. `states`
 *  = the surface's forced interaction states (the recipe sheet's). The row
 *  dims a disabled entry, so the Switch itself never reads `disabled`. */
export function menuSwitchParts(scope: string, checked: boolean, states: readonly string[] = []): { track: MenuSwitchPart; thumb: MenuSwitchPart } {
  const recipe: Record<string, string> = {
    [propAttribute(false, `checked`)]: String(checked),
    [propAttribute(false, `disabled`)]: `false`,
    [propAttribute(false, `size`)]: `compact`,
  }
  const xs = [...new Set([...states, ...(checked ? [`checked`] : [])])]
  const attrs = (part: string): MenuSwitchPart => ({
    class: `${scope} ${partClass(`Switch`, part)}`,
    attrs: {
      "data-xui-part": `Switch/${part}`,
      ...recipe,
      ...(xs.length ? { "data-xs": xs.join(` `) } : {}),
      "data-state": checked ? `checked` : `unchecked`,
    },
  })
  const track = attrs(`track`)
  track.attrs[`aria-hidden`] = `true`
  return { track, thumb: attrs(`thumb`) }
}

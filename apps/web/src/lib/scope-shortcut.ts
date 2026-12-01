import { SCOPE_SHORTCUT } from "@exp/domain-contract/scope-picker"

// #EXP-2273 (scope-picker.json `shortcut`): ⌘⇧E opens the focused surface's
// ScopePicker. Every enabled pill of a pointer layout registers here.

interface ScopeShortcutTarget {
  element: () => HTMLElement | null
  open: (returnFocus: HTMLElement | null) => void
}

const targets: ScopeShortcutTarget[] = []

/** The surface with the focus: the nearest common ancestor wins, the last
 *  mounted on a tie; a modal's focus never reaches what is behind it. */
function focusedTarget(): ScopeShortcutTarget | null {
  const active = document.activeElement
  const modal = active?.closest(`[role="dialog"],[role="alertdialog"],[role="menu"]`)
  let best: ScopeShortcutTarget | null = null
  let nearest = Infinity
  for (const target of targets) {
    const element = target.element()
    if (!element?.isConnected || element.checkVisibility?.() === false) continue
    if (modal && !modal.contains(element)) continue
    let distance = 0
    let shared: Element | null = active
    while (shared && !shared.contains(element)) {
      shared = shared.parentElement
      distance += 1
    }
    if (distance <= nearest) {
      nearest = distance
      best = target
    }
  }
  return best
}

function onKeyDown(event: KeyboardEvent) {
  const { key, mod, shift } = SCOPE_SHORTCUT
  if (
    event.key.toLowerCase() !== key ||
    (event.metaKey || event.ctrlKey) !== mod ||
    event.shiftKey !== shift ||
    event.altKey
  ) {
    return
  }
  const target = focusedTarget()
  if (!target) return
  event.preventDefault()
  event.stopPropagation()
  const active = document.activeElement
  target.open(active instanceof HTMLElement && active !== document.body ? active : null)
}

export function registerScopeShortcut(target: ScopeShortcutTarget): () => void {
  if (targets.length === 0) window.addEventListener(`keydown`, onKeyDown, true)
  targets.push(target)
  return () => {
    const at = targets.indexOf(target)
    if (at >= 0) targets.splice(at, 1)
    if (targets.length === 0) window.removeEventListener(`keydown`, onKeyDown, true)
  }
}

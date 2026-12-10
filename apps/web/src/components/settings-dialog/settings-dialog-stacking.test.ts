import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"
import { describe, expect, it } from "vitest"
import {
  ALERT_DIALOG_CLASSES,
  DIALOG_CLASSES,
  DROPDOWN_MENU_CLASSES,
  POPOVER_CLASSES,
  SELECT_CLASSES,
  SHEET_CLASSES,
  TOOLTIP_CLASSES,
} from "@exponential_app/eui/web/primitives"

// FEED-366 / EXP-2615: the settings dialog's genUI overlay layer must never
// outrank the app overlays its pages open (Prompt, Dialog, Sheet, Picker
// popover, menus, selects, tooltips), and it must stack by opening order with
// them, as a <body> portal of its own (settings-dialog-overlays.spec.ts
// checks the painted result in a browser).

const here = dirname(fileURLToPath(import.meta.url))
const styles = readFileSync(join(here, `..`, `..`, `styles.css`), `utf8`)
const source = readFileSync(join(here, `settings-dialog.tsx`), `utf8`)

function layerZ(): number {
  const match = /\.settings-dialog-surface \.xui-layer\s*\{[^}]*z-index:\s*(\d+)/.exec(styles)
  if (!match) throw new Error(`styles.css lost the settings dialog layer rule`)
  return Number(match[1])
}

const OVERLAYS: Record<string, string> = {
  "alert-dialog overlay": ALERT_DIALOG_CLASSES.overlay,
  "alert-dialog content": ALERT_DIALOG_CLASSES.content,
  "dialog overlay": DIALOG_CLASSES.overlay,
  "dialog content": DIALOG_CLASSES.content,
  "sheet overlay": SHEET_CLASSES.overlay,
  "sheet content": SHEET_CLASSES.content,
  "popover content": POPOVER_CLASSES.content,
  "menu content": DROPDOWN_MENU_CLASSES.content,
  "select content": SELECT_CLASSES.content,
  "tooltip content": TOOLTIP_CLASSES.content,
}

describe(`settings dialog stacking`, () => {
  it.each(Object.entries(OVERLAYS))(`the %s recipe is not under the settings layer`, (_, classes) => {
    const z = /(?:^|\s)z-(\d+)(?:\s|$)/.exec(classes)
    expect(z, classes).not.toBeNull()
    expect(Number(z![1])).toBeGreaterThanOrEqual(layerZ())
  })

  it(`the settings surface is a <body> portal`, () => {
    expect(source).toMatch(/createPortal\(\s*<SettingsSurface\b[^]*?,\s*document\.body\s*\)/)
  })
})

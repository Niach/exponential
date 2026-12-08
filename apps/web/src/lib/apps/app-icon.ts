import { SEMANTIC_ICONS } from "@exp/icons"
import { boardIconValues, type BoardIcon } from "@exp/db-schema/domain"

// #VAPP-334: a format 7 envelope names its icon as a genUI glyph
// (`{glyph: "ui-clock", color?}`), but every client's nav draws an app from
// its row's `icon`, a name of the curated board set (`getAppIcon`, desktop
// `icons::app_icon`, iOS `AppsModel.glyph`, Android `AppGlyph`). Publishing
// fills an EMPTY row from the envelope (a person's pick always wins), so a
// published format 7 app shows its own glyph ×4 instead of the Apps glyph.

const PICKABLE = new Set<string>(boardIconValues)
const HEX = /^#[0-9a-fA-F]{6}$/

/** The curated icon a glyph draws as: the glyph itself, the Lucide art it
 *  names, else that art's base form (`building-2` → `building`,
 *  `calendar-days` → `calendar`, `images` → `image`); null = none fits. */
export function boardIconOfGlyph(glyph: unknown): BoardIcon | null {
  if (typeof glyph !== `string` || glyph === ``) return null
  const lucide = (SEMANTIC_ICONS as Record<string, string>)[glyph] ?? glyph
  const base = lucide.replace(/-\d+$/, ``)
  const head = lucide.split(`-`)[0]!
  for (const name of [glyph, lucide, base, head, lucide.replace(/s$/, ``)]) if (PICKABLE.has(name)) return name as BoardIcon
  return null
}

/** The row fields a published envelope fills: only those still empty. */
export function appRowIconFill(row: { icon: string | null; color: string | null }, envelope: unknown): { icon?: BoardIcon; color?: string } {
  const icon = envelope && typeof envelope === `object` ? (envelope as { icon?: unknown }).icon : null
  if (!icon || typeof icon !== `object`) return {}
  const { glyph, color } = icon as { glyph?: unknown; color?: unknown }
  const out: { icon?: BoardIcon; color?: string } = {}
  const fit = row.icon ? null : boardIconOfGlyph(glyph)
  if (fit) out.icon = fit
  if (!row.color && typeof color === `string` && HEX.test(color)) out.color = color
  return out
}

// #EXP-2767 + FEED-390 (fixtures/renames.json): renaming a team's slug and a
// board's slug and prefix; the old ones stay aliases. The pure rules ×4.
import fixture from "../fixtures-runtime/renames.json" with { type: "json" }

export const RENAMES_COPY = fixture.copy
export const SLUG_MAX = fixture.slugMax

/** The slug a name suggests (`suggestCases`); `""` when it has none. */
export function slugSuggestion(name: string): string {
  return name
    .toLowerCase()
    .normalize(`NFKD`)
    .replace(/[̀-ͯ]/g, ``)
    .replace(/[^a-z0-9]+/g, `-`)
    .replace(/^-+|-+$/g, ``)
    .slice(0, SLUG_MAX)
    .replace(/-+$/g, ``)
}

export interface SlugDraftInput {
  savedName: string
  savedSlug: string
  /** The name as typed now. */
  name: string
  /** The URL row's text as it stands. */
  slug: string
  /** The person typed into the URL row. */
  edited: boolean
}

/** The URL row's draft (`draftCases`). */
export function slugDraft(input: SlugDraftInput): string {
  if (input.edited) return input.slug
  if (input.name.trim() === input.savedName.trim()) return input.savedSlug
  return slugSuggestion(input.name) || input.savedSlug
}

const SLUG_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/

/** A slug teams and boards may take (`slugCases`). */
export function validSlug(slug: string): boolean {
  return slug.length <= SLUG_MAX && SLUG_RE.test(slug) && !fixture.reservedSlugs.includes(slug)
}

/** The stored form of a typed prefix, null = invalid (`prefixCases`). */
export function normalizePrefix(input: string): string | null {
  const prefix = input.trim().toUpperCase()
  return /^[A-Z][A-Z0-9]{0,3}$/.test(prefix) ? prefix : null
}

export interface SlugHolder {
  id: string
  slug: string
  previousSlugs?: readonly string[] | null
}

/** The board a link's slug names: the one holding it now, else the one that
 *  held it before (`boardSlugCases`). */
export function boardForSlug<T extends SlugHolder>(slug: string, boards: readonly T[]): T | null {
  return boards.find((board) => board.slug === slug) ?? boards.find((board) => board.previousSlugs?.includes(slug)) ?? null
}

export interface PrefixHolder {
  prefix: string
  previousPrefixes?: readonly string[] | null
}

const IDENTIFIER_RE = /^([A-Z][A-Z0-9]*)-(\d+)$/

/** An identifier as the boards of ONE team read it today: a previous
 *  prefix becomes the board's current one (`identifierCases`). */
export function currentIdentifier(identifier: string, boards: readonly PrefixHolder[]): string {
  const upper = identifier.toUpperCase()
  const match = IDENTIFIER_RE.exec(upper)
  if (!match) return upper
  const [, prefix, number] = match
  if (boards.some((board) => board.prefix === prefix)) return upper
  const board = boards.find((candidate) => candidate.previousPrefixes?.includes(prefix!))
  return board ? `${board.prefix}-${number}` : upper
}

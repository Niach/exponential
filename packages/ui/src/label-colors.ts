import { designTokens } from "@exp/design-tokens"

// #EXP-2426: every user-pickable colour comes from design-tokens' `swatch`
// group, the one list iOS, Android and the desktop generate theirs from.
export const LABEL_COLORS: string[] = designTokens.swatch.label

// The status picker's palette: the label palette plus white (EXP-685 — the
// retired builtin Todo was the one white status; a team that wants it back
// recreates it byte-identical). Status-only on purpose: labels and boards
// keep LABEL_COLORS, and the mobile palettes never manage statuses.
export const STATUS_COLORS: string[] = [
  ...LABEL_COLORS,
  designTokens.swatch.statusWhite,
]

/** The colour a board whose own colour is missing is painted in (×4). */
export const BOARD_FALLBACK_COLOR: string = designTokens.swatch.boardFallback

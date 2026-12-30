// EXP-962 — the COUNT badge: a 16px capsule carrying a number, the smallest
// chip there is. `Pill size="sm"` is 24 tall, which is a chip beside a label;
// this rides a nav entry's corner (the sidebar rail's drafts count) or a
// row's trailing edge, and says "how many", never what. Zero renders NOTHING:
// a badge is a signal, and an empty signal is noise. Past `max` it reads
// `99+`. PLACEMENT stays at the call site (the rail positions it absolutely
// at a row's right edge or an icon's corner) — the badge owns only its shape.
//
//   tone  muted     — plain unread / a resting count, muted fill
//         attention — the count holds something WAITING ON you (#FEED-232,
//                     domain-contract nav-badges.json): the needs-you yellow
//                     with black figures, in light the dark gold with
//                     white ones
//         primary   — legacy accent fill (no nav destination uses it)
import { countBadgeLabel } from "../../count-badge"

export type BadgeTone = `muted` | `attention` | `primary`

export const BADGE_CLASSES = {
  root: `pointer-events-none inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full px-1 text-[10px] leading-none font-semibold tabular-nums`,
  tones: {
    attention: `bg-[#A16207] text-white dark:bg-yellow-400 dark:text-black`,
    primary: `bg-primary text-primary-foreground`,
    muted: `bg-muted text-muted-foreground`,
  },
} as const

/** What the badge prints for `count` (zero and below render nothing): the
 *  core's `countBadgeLabel`, the CountBadge native's rule too. */
export function badgeLabel(count: number, max = 99): string {
  return countBadgeLabel(count, max)
}

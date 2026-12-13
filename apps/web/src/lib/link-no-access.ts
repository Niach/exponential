/** The toast of a link the viewer cannot open (app-link.json `copy.noAccess`).
 *  #EXP-2422: its own module: the root's link toast reads it on every page,
 *  and `app-link.ts` carries the genUI host runtime (≈1.3 MB). */
export const LINK_NO_ACCESS = `Not found or no access`

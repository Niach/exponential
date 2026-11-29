// FEED-131: the core's `search_matches` (the Menu's searchable submenu) and
// #EXP-2224 `search_matches_fuzzy` (SearchList): pure.

import { fuzzyRanges } from "@exponential_app/eui"
import { str } from "@exponential_app/eui/web"

/** Does a row match the query (case-insensitive, label or identifier)?
 *  The core's `search_matches`. */
export function searchMatches(item: { label?: unknown; identifier?: unknown }, query: string): boolean {
  const needle = query.trim().toLowerCase()
  return needle === `` || str(item.label).toLowerCase().includes(needle) || str(item.identifier).toLowerCase().includes(needle)
}

/** #EXP-2224 (fixtures/search-match.json): does a SearchList row match the
 *  query FUZZILY (label or identifier)? The core's `search_matches_fuzzy`. */
export function searchMatchesFuzzy(item: { label?: unknown; identifier?: unknown }, query: string): boolean {
  return fuzzyRanges(str(item.label), query) !== null || (str(item.identifier) !== `` && fuzzyRanges(str(item.identifier), query) !== null)
}

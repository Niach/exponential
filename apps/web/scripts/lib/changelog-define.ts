import { latestChangelogEntry } from "../../src/lib/changelog"

/** #EXP-2422: the head changelog entry, inlined as `__EXP_CHANGELOG_LATEST__`
 *  (`src/lib/changelog-latest.ts`) by the build and the tests alike, so the
 *  sidebar card never loads every entry. */
export function changelogDefine(): Record<string, string> {
  return { __EXP_CHANGELOG_LATEST__: JSON.stringify(latestChangelogEntry()) }
}

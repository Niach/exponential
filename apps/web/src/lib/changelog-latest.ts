import type { ChangelogEntry } from "@/lib/changelog"

// #EXP-2422: the sidebar's "What's new" card reads only the head entry, and
// it renders on every page; `lib/changelog.ts` (every entry, ~600 KB) loads
// only with the sheet. The build inlines `CHANGELOG[0]` here (`define` in
// vite.config.ts and vitest.config.ts), so the authoring convention stays:
// prepend ONE entry to `CHANGELOG`, nothing else. (A dev server picks a new
// entry up on restart.)
declare const __EXP_CHANGELOG_LATEST__: ChangelogEntry | null

export const LATEST_CHANGELOG: ChangelogEntry | null = __EXP_CHANGELOG_LATEST__

import { githubFetch } from "@/lib/integrations/github-client"
import { githubApiHeaders } from "@/lib/integrations/github-app"
import { lineMatches } from "@/lib/ecode/code/line-diff"

// EXP-1315 → #EXP-2631: the UI picture rule. The changed paths name the
// UI platforms they touch; each touched platform needs ONE result picture
// whose label starts with that platform word (`web-mobile` counts for web).
// `pr open` only warns (`missingPicturesMessage`); the merge train holds the
// PR at `pictures` until each one has its picture (merge-train.json
// READINESS). `notRun` never counts: it only notes a screen in the body.
// Pure helpers + the one compare read; a compare failure never blocks.

export const UI_PLATFORMS = [`web`, `ios`, `android`, `desktop`] as const
export type UiPlatform = (typeof UI_PLATFORMS)[number]

const PLATFORM_ROOTS: readonly [string, UiPlatform][] = [
  [`apps/web/src/`, `web`],
  [`packages/ui/`, `web`],
  [`packages/exponential-ui-react/`, `web`],
  [`apps/ios/`, `ios`],
  [`apps/android/`, `android`],
  [`apps/desktop/crates/ui/`, `desktop`],
  [`apps/desktop/crates/eui-gpui/`, `desktop`],
]

// #EXP-2631: now that the train enforces it, a path that draws nothing
// never asks for a picture: tests, the web app's non-component code (only
// its .tsx and .css draw), iOS's ExpCore (the domain layer) and the
// desktop's session pickup host (#FEED-370: plumbing that runs
// `coding::pickup`, no element).
const DRAWS_NOTHING = [
  /(^|\/)(tests?|Tests|androidTest)\//,
  /\.test\.[a-z]+$/,
  /Tests\.swift$/,
  /^apps\/ios\/ExpCore\//,
  /^apps\/desktop\/crates\/ui\/src\/session_pickup\.rs$/,
  // #EXP-2717: Android's genUI-model domain mirror (ExpCore's twin, constants + the clamp; no Compose).
  /^apps\/android\/app\/src\/main\/java\/com\/exponential\/app\/domain\/GenuiModel\.kt$/,
  // #EXP-2725: store listings (Play changelogs, App Store release notes,
  // descriptions, store screenshots) ship to the stores, never into an app.
  /^apps\/(android|ios)\/fastlane\//,
]
const WEB_APP_DRAWS = /\.(tsx|css)$/

// #EXP-2725: a release bump touches files that also draw (the Android
// build script, the iOS project, the desktop's "What's new" mirror). Such a
// file draws nothing when EVERY changed line of its patch is one of these
// lines; a file without a patch (binary, too big) still counts.
const QUIET_LINES: readonly [RegExp, RegExp][] = [
  [/^apps\/android\/app\/build\.gradle\.kts$/, /^\s*(versionCode\s*=\s*\d+|versionName\s*=\s*"[^"\\]*")\s*$/],
  [
    /^apps\/ios\/Project\.swift$/,
    /^\s*(let\s+(appMarketingVersion|appBuildVersion)\s*=\s*"[^"\\]*"|"(MARKETING_VERSION|CURRENT_PROJECT_VERSION)"\s*:\s*(\.string\()?"[^"\\]*"\)?\s*,?)\s*$/,
  ],
  // The `LATEST` entry's fields and its GFM body's bullets (#EXP-2406).
  [
    /^apps\/desktop\/crates\/ui\/src\/changelog\.rs$/,
    /^(\s*(id|date|title|summary):\s*"([^"\\]|\\.)*",|\s*body:\s*r##".*|- .*|.*"##,|\s*)$/,
  ],
]

/** One changed file: its path, where a rename came from, its unified patch. */
export interface ChangedFile {
  path: string
  previousPath?: string | null
  patch?: string | null
}

/** The `+`/`-` lines of a unified patch (file headers skipped). */
function changedLines(patch: string): string[] {
  const lines: string[] = []
  let inHunk = false
  for (const line of patch.split(`\n`)) {
    if (line.startsWith(`@@`)) inHunk = true
    else if (inHunk && (line.startsWith(`+`) || line.startsWith(`-`))) lines.push(line.slice(1))
  }
  return lines
}

/** A file whose patch only changes lines that draw nothing (#EXP-2725). */
function quietPatch(file: ChangedFile): boolean {
  const rule = QUIET_LINES.find(([path]) => path.test(file.path))
  if (!rule || !file.patch || (file.previousPath && file.previousPath !== file.path)) return false
  const lines = changedLines(file.patch)
  return lines.length > 0 && lines.every((line) => rule[1].test(line))
}

/** A one-hunk patch of `before` → `after`: their changed lines only. */
export function patchOfTexts(before: string, after: string): string {
  const a = before.split(`\n`)
  const b = after.split(`\n`)
  const matches = lineMatches(a, b)
  const kept = new Set<number>()
  for (const index of matches) if (index >= 0) kept.add(index)
  const removed = a.filter((_, index) => !kept.has(index)).map((line) => `-${line}`)
  const added = b.filter((_, index) => matches[index] < 0).map((line) => `+${line}`)
  return [`@@`, ...removed, ...added].join(`\n`)
}

/** The files with a patch for each one whose patch decides it (a forge
 *  that lists files without patches, eCode's): `read` = its text at the
 *  base and at the head (null = absent); unreadable keeps it patchless. */
export async function withDecidingPatches(
  files: readonly ChangedFile[],
  read: (path: string, side: `base` | `head`) => Promise<string | null>
): Promise<ChangedFile[]> {
  return Promise.all(
    files.map(async (file) => {
      if (file.patch || (file.previousPath && file.previousPath !== file.path)) return file
      if (!QUIET_LINES.some(([path]) => path.test(file.path))) return file
      try {
        const [before, after] = await Promise.all([read(file.path, `base`), read(file.path, `head`)])
        return before === null || after === null ? file : { ...file, patch: patchOfTexts(before, after) }
      } catch (err) {
        console.warn(`[pr-ui-guard] ${file.path} unreadable, it counts as drawing`, err)
        return file
      }
    })
  )
}

/** The UI platforms a diff touches, reading each file's patch where a
 *  path alone cannot tell (a release's version bump draws nothing). */
export function uiPlatformsOfFiles(files: readonly ChangedFile[]): UiPlatform[] {
  return uiPlatformsOfPaths(
    files.flatMap((file) => (quietPatch(file) ? [] : file.previousPath ? [file.path, file.previousPath] : [file.path]))
  )
}

/** The UI platforms a diff touches, in `UI_PLATFORMS` order. */
export function uiPlatformsOfPaths(paths: readonly string[]): UiPlatform[] {
  const hit = new Set<UiPlatform>()
  for (const raw of paths) {
    const path = raw.replace(/^\.?\//, ``)
    if (DRAWS_NOTHING.some((pattern) => pattern.test(path))) continue
    if (path.startsWith(`apps/web/src/`) && !WEB_APP_DRAWS.test(path)) continue
    for (const [root, platform] of PLATFORM_ROOTS) {
      if (path.startsWith(root)) hit.add(platform)
    }
  }
  return UI_PLATFORMS.filter((platform) => hit.has(platform))
}

const startsWithWord = (text: string, word: string) =>
  new RegExp(`^${word}(?![a-z0-9])`, `i`).test(text.trim())

/** The touched platforms without a labelled result picture. */
export function missingPlatformPictures(
  platforms: readonly UiPlatform[],
  pictures: readonly { label?: string | null; attachmentId?: string | null }[] | null
): UiPlatform[] {
  const labels = (pictures ?? [])
    .filter((entry) => entry.attachmentId && entry.label)
    .map((entry) => entry.label as string)
  return platforms.filter((platform) => !labels.some((label) => startsWithWord(label, platform)))
}

/** `pr open`'s warning, naming the platforms and the call that fixes it. */
export function missingPicturesMessage(missing: readonly UiPlatform[]): string {
  return `This diff changes UI on ${missing.join(`, `)} but your session has no picture labelled ${missing
    .map((platform) => `'${platform}-…'`)
    .join(` / `)}: the merge train holds the PR until it has one per platform. Capture the screen, then exponential_show {surface, pictures: [{label: '<platform>-<screen>'}]} (letters, digits, '.', '_', '-'; no spaces) and run the returned curl line.`
}

/** The changed files of base...head (GitHub caps a compare at 300 files). */
export async function compareChangedFiles(opts: {
  repo: string
  base: string
  head: string
  token: string
}): Promise<ChangedFile[]> {
  const res = await githubFetch(`https://api.github.com/repos/${opts.repo}/compare/${encodeURIComponent(opts.base)}...${encodeURIComponent(opts.head)}`,
    { headers: githubApiHeaders(opts.token) }
  )
  if (!res.ok) throw new Error(`GitHub returned ${res.status} comparing ${opts.base}...${opts.head}`)
  const data = (await res.json()) as {
    files?: { filename?: string; previous_filename?: string; patch?: string }[]
  }
  return (data.files ?? []).flatMap((file) =>
    file.filename ? [{ path: file.filename, previousPath: file.previous_filename ?? null, patch: file.patch ?? null }] : []
  )
}

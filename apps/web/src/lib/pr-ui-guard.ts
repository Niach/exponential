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
  /(^|\/)(tests?|Tests|androidTest|testFixtures)\//,
  /\.test\.[a-z]+$/,
  // #FEED-428: the test runner's config (`vitest.config.ts`, `vitest.browser.config.ts`).
  /(^|\/)vitest(\.[a-z]+)?\.config\.[a-z]+$/,
  /Tests\.swift$/,
  // #FEED-389: the desktop's `#[cfg(test)]` test and bench modules.
  /^apps\/desktop\/crates\/(ui|eui-gpui)\/src\/(.+\/)?[a-z0-9_]+_(tests?|bench)\.rs$/,
  // #FEED-389: Android's build tooling (properties, wrapper, R8 rules, the
  // macrobenchmark module, fastlane's Gemfile); its build scripts are QUIET_LINES.
  /^apps\/android\/(gradle\.properties|gradle\/wrapper\/|gradlew(\.bat)?$|Gemfile|macrobenchmark\/|(.+\/)?proguard-rules\.pro$)/,
  /^apps\/ios\/Gemfile/,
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
// #FEED-389: build scripts and the desktop's plumbing modules draw only
// through a few kinds of lines, so every OTHER line is quiet there.
const QUIET_LINES: readonly [RegExp, RegExp][] = [
  // An Android build script draws through what it ships (a dependency of the
  // app, not of its tests) or a resource value; config, test options, the
  // version and the SDK levels draw nothing.
  [
    /^apps\/android\/(.+\/)?[^/]+\.gradle\.kts$/,
    /^(?!\s*(implementation|api|compileOnly|runtimeOnly|debugImplementation|releaseImplementation)\s*\()(?!.*\bresValue\s*\().*$/,
  ],
  // The desktop's plumbing (session bootstrap, sync and steer wiring,
  // watchdogs, outboxes, registries): a line that builds no element.
  [
    /^apps\/desktop\/crates\/ui\/src\/(.+\/)?([a-z0-9_]+_(wiring|sync|watchdog|outbox|registry)|session|session_bus)\.rs$/,
    /^(?!.*(IntoElement|AnyElement|impl\s+Render|RenderOnce|Styled|ParentElement|into_any|into_element|\b[hv]_flex\(|\bdiv\(|\.child(ren)?\(|\bsvg\(|\bimg\(|uniform_list|\bcanvas\(|\.text_|\.bg\(|\bpx\(|\brems\(|\btheme\b|\bcolors?\(|\bh(sl|sla)\(|\brgba?\()).*$/,
  ],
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

/** One changed file: its path, where a rename came from, its unified patch;
 *  `drawsNothing` = read from both sides, its change is test code only. */
export interface ChangedFile {
  path: string
  previousPath?: string | null
  patch?: string | null
  drawsNothing?: boolean
}

// #FEED-389 (#413): a desktop source file carries its unit tests inline, in
// a trailing `#[cfg(test)] mod tests { … }`. A change only inside that
// module draws nothing; telling needs both sides' texts.
const DESKTOP_RUST = /^apps\/desktop\/crates\/(ui|eui-gpui)\/src\/.+\.rs$/

const IDENT = /[A-Za-z0-9_]/

/** The `r` at `i` starts a raw string (or a raw identifier): `r"`, `r#`,
 *  also prefixed `br"` / `cr"`. */
function rawStart(chars: readonly string[], i: number): boolean {
  const before = chars[i - 1] ?? ``
  if (!IDENT.test(before)) return true
  return (before === `b` || before === `c`) && !IDENT.test(chars[i - 2] ?? ``)
}

/** Per line of Rust `text`: the brace depth at its start and whether it
 *  starts in code (not inside a string or a comment); plus where depth 0
 *  is reached after the last open brace. null = the lexer cannot be sure
 *  (a raw string, unbalanced braces, the end inside a string or comment):
 *  such a file draws. Skips `//` and nested block comments, strings with
 *  escapes, and char literals (told from lifetimes). */
function rustLines(text: string): { depth: number[]; code: boolean[]; closes: number[] } | null {
  const chars = Array.from(text)
  const depth: number[] = [0]
  const code: boolean[] = [true]
  /** Line indices where depth returned to 0. */
  const closes: number[] = []
  let line = 0
  let level = 0
  let i = 0
  const newline = (inCode: boolean) => {
    line++
    depth[line] = level
    code[line] = inCode
  }
  while (i < chars.length) {
    const c = chars[i]!
    const next = chars[i + 1]
    if (c === `\n`) {
      newline(true)
      i++
    } else if (c === `/` && next === `/`) {
      while (i < chars.length && chars[i] !== `\n`) i++
    } else if (c === `/` && next === `*`) {
      let nest = 1
      i += 2
      while (i < chars.length && nest > 0) {
        if (chars[i] === `/` && chars[i + 1] === `*`) (nest++, (i += 2))
        else if (chars[i] === `*` && chars[i + 1] === `/`) (nest--, (i += 2))
        else {
          if (chars[i] === `\n`) newline(false)
          i++
        }
      }
      if (nest > 0) return null
    } else if (c === `r` && (next === `"` || next === `#`) && rawStart(chars, i)) {
      return null
    } else if (c === `"`) {
      i++
      while (i < chars.length && chars[i] !== `"`) {
        if (chars[i] === `\\`) i++
        if (chars[i] === `\n`) newline(false)
        i++
      }
      if (i >= chars.length) return null
      i++
    } else if (c === `'`) {
      if (next === `\\`) {
        // Past the quote, the backslash and the escaped char (`'\''`).
        i += 3
        while (i < chars.length && chars[i] !== `'` && chars[i] !== `\n`) i++
        if (chars[i] !== `'`) return null
        i++
      } else if (chars[i + 2] === `'`) {
        i += 3
      } else {
        i++
      }
    } else {
      if (c === `{`) level++
      else if (c === `}`) {
        level--
        if (level < 0) return null
        if (level === 0) closes.push(line)
      }
      i++
    }
  }
  if (level !== 0) return null
  return { depth, code, closes }
}

/** Where Rust `text`'s trailing top-level test module starts (its
 *  `#[cfg(test)]` line), or -1. By braces, never by indentation: the
 *  `#[cfg(test)]` line and its `mod x {` start in code at depth 0, and the
 *  module's brace closes on the file's last line with text, and not before. */
export function testTailStart(text: string): number {
  const lines = text.split(`\n`)
  let last = lines.length - 1
  while (last >= 0 && lines[last]!.trim() === ``) last--
  if (last < 0 || lines[last]!.trim() !== `}`) return -1
  const lexed = rustLines(text)
  if (!lexed) return -1
  const top = (index: number) => lexed.depth[index] === 0 && lexed.code[index] === true
  for (let i = 0; i < last; i++) {
    if (lines[i]!.trimEnd() !== `#[cfg(test)]` || !top(i)) continue
    let j = i + 1
    while (j < last && lines[j]!.startsWith(`#[`) && lines[j]!.trimEnd().endsWith(`]`) && top(j)) j++
    if (!top(j) || !/^(pub(\([a-z]+\))?\s+)?mod\s+[a-z0-9_]+\s*\{\s*$/.test(lines[j] ?? ``)) continue
    // The module's brace closes first on the last line: depth stays above 0 till then.
    const closed = lexed.closes.find((at) => at >= j)
    return closed === last ? i : -1
  }
  return -1
}

/** Every changed line of `before` → `after` lies inside both sides'
 *  trailing test module. */
export function onlyTestTailChanged(before: string, after: string): boolean {
  const startA = testTailStart(before)
  const startB = testTailStart(after)
  if (startA < 0 || startB < 0) return false
  const a = before.split(`\n`)
  const b = after.split(`\n`)
  const matches = lineMatches(a, b)
  const kept = new Set<number>()
  for (const index of matches) if (index >= 0) kept.add(index)
  for (let i = 0; i < a.length; i++) if (!kept.has(i) && i <= startA) return false
  for (let i = 0; i < b.length; i++) if (matches[i]! < 0 && i <= startB) return false
  return true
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
 *  merge base and at the head (null = absent); unreadable keeps it patchless. */
export async function withDecidingPatches(
  files: readonly ChangedFile[],
  read: (path: string, side: `base` | `head`) => Promise<string | null>
): Promise<ChangedFile[]> {
  return Promise.all(
    files.map(async (file) => {
      if (file.previousPath && file.previousPath !== file.path) return file
      if (DESKTOP_RUST.test(file.path)) {
        try {
          const [before, after] = await Promise.all([read(file.path, `base`), read(file.path, `head`)])
          if (before !== null && after !== null && onlyTestTailChanged(before, after)) return { ...file, drawsNothing: true }
        } catch (err) {
          console.warn(`[pr-ui-guard] ${file.path} unreadable, it counts as drawing`, err)
        }
      }
      if (file.patch) return file
      if (!QUIET_LINES.some(([path]) => path.test(file.path))) return file
      try {
        const [before, after] = await Promise.all([read(file.path, `base`), read(file.path, `head`)])
        // #FEED-389: absent on one side = added or deleted: every line changed.
        if (before === null && after === null) return file
        return { ...file, patch: patchOfTexts(before ?? ``, after ?? ``) }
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
    files.flatMap((file) => (file.drawsNothing || quietPatch(file) ? [] : file.previousPath ? [file.path, file.previousPath] : [file.path]))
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

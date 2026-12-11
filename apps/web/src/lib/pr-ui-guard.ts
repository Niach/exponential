import { githubFetch } from "@/lib/integrations/github-client"
import { githubApiHeaders } from "@/lib/integrations/github-app"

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
]
const WEB_APP_DRAWS = /\.(tsx|css)$/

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

/** The changed paths of base...head (GitHub caps a compare at 300 files). */
export async function compareChangedPaths(opts: {
  repo: string
  base: string
  head: string
  token: string
}): Promise<string[]> {
  const res = await githubFetch(`https://api.github.com/repos/${opts.repo}/compare/${encodeURIComponent(opts.base)}...${encodeURIComponent(opts.head)}`,
    { headers: githubApiHeaders(opts.token) }
  )
  if (!res.ok) throw new Error(`GitHub returned ${res.status} comparing ${opts.base}...${opts.head}`)
  const data = (await res.json()) as {
    files?: { filename?: string; previous_filename?: string }[]
  }
  return (data.files ?? []).flatMap((file) =>
    [file.filename, file.previous_filename].filter((path): path is string => Boolean(path))
  )
}

import { describe, expect, it } from "vitest"
import {
  missingPicturesMessage,
  missingPlatformPictures,
  patchOfTexts,
  uiPlatformsOfFiles,
  uiPlatformsOfPaths,
  withDecidingPatches,
} from "./pr-ui-guard"

// EXP-1315: pr_open's UI picture guard, the pure half.
describe(`uiPlatformsOfPaths`, () => {
  it(`maps every UI root onto its platform, in platform order`, () => {
    expect(
      uiPlatformsOfPaths([
        `apps/desktop/crates/eui-gpui/src/lib.rs`,
        `apps/android/app/src/main/kotlin/A.kt`,
        `packages/exponential-ui-react/src/button.tsx`,
        `apps/ios/Sources/A.swift`,
      ])
    ).toEqual([`web`, `ios`, `android`, `desktop`])
    expect(uiPlatformsOfPaths([`packages/ui/src/menu.tsx`])).toEqual([`web`])
    expect(uiPlatformsOfPaths([`apps/desktop/crates/ui/src/sidebar.rs`])).toEqual([`desktop`])
  })

  it(`server, contract and engine paths touch no UI`, () => {
    expect(
      uiPlatformsOfPaths([
        `apps/web/server-bun.ts`,
        `apps/desktop/crates/engine/src/session.rs`,
        `packages/domain-contract/fixtures/session-chat.json`,
        `apps/desktop/crates/ui-extra/src/a.rs`,
        `CLAUDE.md`,
      ])
    ).toEqual([])
  })

  // #EXP-2631: the train enforces it, so only paths that draw count.
  it(`tests, the web app's .ts code and iOS's ExpCore draw nothing`, () => {
    expect(
      uiPlatformsOfPaths([
        `apps/web/src/lib/sessions/send.ts`,
        `apps/web/src/components/nav.test.tsx`,
        `apps/ios/ExpCore/Sources/Domain/MergeTrain.swift`,
        `apps/ios/Exponential/Tests/NavTests.swift`,
        `apps/android/app/src/test/java/A.kt`,
        `apps/desktop/crates/ui/tests/sidebar.rs`,
        `apps/desktop/crates/ui/src/session_pickup.rs`,
        `apps/android/app/src/main/java/com/exponential/app/domain/GenuiModel.kt`,
        `packages/ui/src/menu.test.tsx`,
      ])
    ).toEqual([])
    expect(uiPlatformsOfPaths([`apps/web/src/styles.css`, `apps/web/src/routes/chats.tsx`])).toEqual([`web`])
  })
})

describe(`missingPlatformPictures`, () => {
  const picture = (label: string) => ({ label, attachmentId: `a-${label}` })

  it(`a picture labelled with the platform word covers it; web-mobile counts for web`, () => {
    expect(missingPlatformPictures([`web`, `ios`], [picture(`web-mobile chat`), picture(`iOS chat`)])).toEqual([])
  })

  it(`a text entry, an unlabelled one or a mere prefix never counts`, () => {
    expect(
      missingPlatformPictures(
        [`web`, `ios`, `desktop`],
        [{ label: null, attachmentId: null }, picture(`website hero`), picture(`the ios chat`)]
      )
    ).toEqual([`web`, `ios`, `desktop`])
  })

  // #EXP-2631: notRun was the way past the gate in 94 % of its refusals.
  it(`a Not run note never counts as a picture`, () => {
    const notRun = (text: string) => ({ topic: `Not run`, label: null, attachmentId: null, text })
    expect(missingPlatformPictures([`ios`, `desktop`], [notRun(`ios: the share sheet; desktop: settings`)])).toEqual([
      `ios`,
      `desktop`,
    ])
  })

  it(`the warning names the platforms, the train hold and the next step`, () => {
    const message = missingPicturesMessage([`ios`, `android`])
    expect(message).toMatch(/ios, android/)
    expect(message).toMatch(/exponential_show \{surface, pictures: \[\{label: '<platform>-<screen>'\}\]\}/)
    expect(message).toMatch(/'ios-…' \/ 'android-…'/)
    expect(message).toMatch(/merge train holds the PR/)
    expect(message).not.toMatch(/notRun/)
  })
})

// #EXP-2725: release #124's own files (desktop/CLI 0.14.205, Android
// 0.14.176, iOS 0.14.157) drew nothing, yet the train held it for pictures.
describe(`uiPlatformsOfFiles: a release bump draws nothing`, () => {
  const gradleBump = [
    `@@ -254,8 +254,8 @@ android {`,
    `         applicationId = "at.exponential"`,
    `         minSdk = 26`,
    `         targetSdk = 36`,
    `-        versionCode = 258`,
    `-        versionName = "0.14.175"`,
    `+        versionCode = 259`,
    `+        versionName = "0.14.176"`,
    ` `,
  ].join(`\n`)
  const projectBump = [
    `@@ -292,8 +292,8 @@ let shareExtensionConditions = "$(inherited) SHARE_EXTENSION"`,
    ` // the extension's CFBundleVersion never drifts from the parent app.`,
    `-let appMarketingVersion = "0.14.156"`,
    `-let appBuildVersion = "367"`,
    `+let appMarketingVersion = "0.14.157"`,
    `+let appBuildVersion = "369"`,
    ` // Staging always runs one build AHEAD of prod (EXP-405): the staging apps have`,
  ].join(`\n`)
  const changelogMirror = [
    `@@ -50,16 +50,15 @@ pub(crate) struct ChangelogEntry {`,
    ` pub(crate) const LATEST: ChangelogEntry = ChangelogEntry {`,
    `-    id: "2026-12-11-steadier-under-load",`,
    `-    date: "2026-12-11",`,
    `-    title: "A steadier desktop under load, live apps, and MCP events",`,
    `-    summary: "Desktop and CLI 0.14.204: the desktop \\"stays\\" responsive.",`,
    `-    body: r##"- **Steadier desktop**: under load the desktop redraws only what changed.`,
    `-- **Fix**: the CI badge reads only running jobs."##,`,
    `+    id: "2026-12-12-board-chip-webhooks",`,
    `+    date: "2026-12-12",`,
    `+    title: "New issues start from their board",`,
    `+    summary: "Desktop and CLI 0.14.205.",`,
    `+    body: r##"- **New issue**: the board is the first property chip, on every platform.`,
    `+`,
    `+- **Faster board switch**: switching boards on the desktop updates only the rows that change."##,`,
    ` };`,
  ].join(`\n`)
  const release = [
    { path: `apps/android/app/build.gradle.kts`, patch: gradleBump },
    { path: `apps/android/fastlane/metadata/android/en-US/changelogs/259.txt`, patch: `@@ -0,0 +1,1 @@\n+Faster.` },
    { path: `apps/desktop/Cargo.toml`, patch: `@@ -1 +1 @@\n-version = "0.14.204"\n+version = "0.14.205"` },
    { path: `apps/desktop/crates/ui/src/changelog.rs`, patch: changelogMirror },
    { path: `apps/ios/Project.swift`, patch: projectBump },
    { path: `apps/ios/fastlane/metadata/en-US/release_notes.txt`, patch: `@@ -0,0 +1 @@\n+Faster.` },
    { path: `apps/web/src/lib/changelog.ts`, patch: `@@ -1 +1 @@\n+x` },
  ]

  it(`the whole release passes with no picture`, () => {
    expect(uiPlatformsOfFiles(release)).toEqual([])
  })

  it(`store listings draw nothing by path alone`, () => {
    expect(
      uiPlatformsOfPaths([
        `apps/android/fastlane/metadata/android/en-US/changelogs/259.txt`,
        `apps/ios/fastlane/metadata/en-US/release_notes.txt`,
        `apps/ios/fastlane/metadata/de-DE/release_notes.txt`,
      ])
    ).toEqual([])
  })

  it(`a version line next to any other change still draws`, () => {
    const withSdk = `${gradleBump}\n-        minSdk = 26\n+        minSdk = 28`
    expect(uiPlatformsOfFiles([{ path: `apps/android/app/build.gradle.kts`, patch: withSdk }])).toEqual([`android`])
    const withTarget = `${projectBump}\n+let hasEnetPush = true`
    expect(uiPlatformsOfFiles([{ path: `apps/ios/Project.swift`, patch: withTarget }])).toEqual([`ios`])
    const withRender = `${changelogMirror}\n-                div().pt_2().text_sm()\n+                div().pt_4().text_sm()`
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/changelog.rs`, patch: withRender }])).toEqual([`desktop`])
  })

  it(`a bump file without a patch, renamed, or another file with the same lines still draws`, () => {
    expect(uiPlatformsOfFiles([{ path: `apps/android/app/build.gradle.kts`, patch: null }])).toEqual([`android`])
    expect(
      uiPlatformsOfFiles([{ path: `apps/ios/Project.swift`, previousPath: `apps/ios/Old.swift`, patch: projectBump }])
    ).toEqual([`ios`])
    expect(uiPlatformsOfFiles([{ path: `apps/android/app/src/main/java/A.kt`, patch: gradleBump }])).toEqual([`android`])
  })
})

// #EXP-2725: eCode's forge lists files without patches: the gate reads the
// few files whose patch decides them at the base and the head.
describe(`withDecidingPatches`, () => {
  const gradle = (code: number, name: string, minSdk = 26) =>
    [`android {`, `    defaultConfig {`, `        minSdk = ${minSdk}`, `        versionCode = ${code}`, `        versionName = "${name}"`, `    }`, `}`].join(`\n`)

  it(`a patchless version bump is read and passes; a patchless real change still draws`, async () => {
    const texts: Record<string, string> = { base: gradle(258, `0.14.175`), head: gradle(259, `0.14.176`) }
    const read = async (_path: string, side: `base` | `head`) => texts[side]
    const files = [{ path: `apps/android/app/build.gradle.kts`, previousPath: null, patch: null }]
    expect(uiPlatformsOfFiles(files)).toEqual([`android`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, read))).toEqual([])
    texts.head = gradle(259, `0.14.176`, 28)
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, read))).toEqual([`android`])
  })

  it(`reads only the deciding files, and an unreadable one keeps drawing`, async () => {
    const reads: string[] = []
    const read = async (path: string) => {
      reads.push(path)
      throw new Error(`device offline`)
    }
    const files = [
      { path: `apps/web/src/components/nav.tsx`, patch: null },
      { path: `apps/ios/Project.swift`, patch: null },
    ]
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, read))).toEqual([`web`, `ios`])
    expect(reads).toEqual([`apps/ios/Project.swift`, `apps/ios/Project.swift`])
  })

  it(`patchOfTexts lists only the changed lines`, () => {
    expect(patchOfTexts(`a\nb\nc`, `a\nB\nc\nd`)).toBe(`@@\n-b\n+B\n+d`)
  })
})

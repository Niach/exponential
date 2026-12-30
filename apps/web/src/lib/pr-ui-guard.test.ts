import { describe, expect, it } from "vitest"
import {
  missingPicturesMessage,
  missingPlatformPictures,
  patchOfTexts,
  uiPlatformsOfFiles,
  uiPlatformsOfPaths,
  withDecidingPatches,
  testTailStart,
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

  it(`#FEED-428: a test runner's config draws nothing; a change beside it still does`, () => {
    const configs = [`packages/ui/vitest.config.ts`, `packages/exponential-ui-react/vitest.config.ts`, `packages/exponential-ui-react/vitest.browser.config.ts`]
    expect(uiPlatformsOfPaths(configs)).toEqual([])
    expect(uiPlatformsOfPaths([...configs, `packages/ui/src/button.tsx`])).toEqual([`web`])
    expect(uiPlatformsOfPaths([`packages/ui/src/vitest-config.tsx`])).toEqual([`web`])
  })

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
    const withDependency = `${gradleBump}\n+    implementation(libs.androidx.compose.material3)`
    expect(uiPlatformsOfFiles([{ path: `apps/android/app/build.gradle.kts`, patch: withDependency }])).toEqual([`android`])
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
  const gradle = (code: number, name: string, dependency = ``) =>
    [`android {`, `    defaultConfig {`, `        minSdk = 26`, `        versionCode = ${code}`, `        versionName = "${name}"`, `    }`, `}`, `dependencies {`, dependency, `}`].join(`\n`)

  it(`a patchless version bump is read and passes; a patchless real change still draws`, async () => {
    const texts: Record<string, string> = { base: gradle(258, `0.14.175`), head: gradle(259, `0.14.176`) }
    const read = async (_path: string, side: `base` | `head`) => texts[side]
    const files = [{ path: `apps/android/app/build.gradle.kts`, previousPath: null, patch: null }]
    expect(uiPlatformsOfFiles(files)).toEqual([`android`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, read))).toEqual([])
    texts.head = gradle(259, `0.14.176`, `    implementation(libs.androidx.compose.material3)`)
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

  // #FEED-389: #210 on eCode: a new plumbing module, absent at the base.
  it(`an added file is read whole: a new plumbing module passes, a new view in its place draws`, async () => {
    const watchdog = [`use std::thread;`, `pub fn spawn() {`, `    thread::spawn(|| loop { tick() });`, `}`].join(`\n`)
    const files = [{ path: `apps/desktop/crates/ui/src/connection_watchdog.rs`, patch: null }]
    const added = (text: string) => async (_path: string, side: `base` | `head`) => (side === `base` ? null : text)
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, added(watchdog)))).toEqual([])
    const view = `${watchdog}\nfn render() -> impl IntoElement { div().child("offline") }`
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, added(view)))).toEqual([`desktop`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, async () => null))).toEqual([`desktop`])
  })

  it(`patchOfTexts lists only the changed lines`, () => {
    expect(patchOfTexts(`a\nb\nc`, `a\nB\nc\nd`)).toBe(`@@\n-b\n+B\n+d`)
  })
})

// #FEED-389: #129 (Android tests + testLogging) and #210 (the desktop's
// device sync, a connection watchdog, the steer wiring) drew nothing, yet
// the train held both for pictures.
describe(`uiPlatformsOfFiles: tests, build scripts and plumbing draw nothing`, () => {
  const testLogging = [
    `@@ -300,6 +300,14 @@ android {`,
    `     testOptions {`,
    `         unitTests.isIncludeAndroidResources = true`,
    `+        unitTests.all {`,
    `+            it.testLogging {`,
    `+                events("failed")`,
    `+                exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL`,
    `+            }`,
    `+        }`,
    `     }`,
  ].join(`\n`)

  it(`#129: Android test sources plus a test-only build script change`, () => {
    expect(
      uiPlatformsOfFiles([
        { path: `apps/android/app/src/test/java/com/exponential/app/MemoryTest.kt`, patch: `@@ -1 +1 @@\n+x` },
        { path: `apps/android/app/src/test/java/com/exponential/app/support/TestHelper.kt`, patch: `@@ -0,0 +1 @@\n+x` },
        { path: `apps/android/app/build.gradle.kts`, patch: testLogging },
      ])
    ).toEqual([])
  })

  it(`a test dependency, minSdk or a plugin line is quiet; an app dependency or a resValue draws`, () => {
    const gradle = (lines: string[]) => [{ path: `apps/android/app/build.gradle.kts`, patch: [`@@ -1 +1 @@`, ...lines].join(`\n`) }]
    expect(uiPlatformsOfFiles(gradle([`+    testImplementation(libs.robolectric)`, `+    androidTestImplementation(libs.junit)`, `-        minSdk = 26`, `+        minSdk = 28`]))).toEqual([])
    expect(uiPlatformsOfFiles([{ path: `apps/android/build.gradle.kts`, patch: `@@ -1 +1 @@\n+    alias(libs.plugins.ksp) apply false` }])).toEqual([])
    expect(uiPlatformsOfFiles(gradle([`+    implementation(libs.androidx.compose.material3)`]))).toEqual([`android`])
    expect(uiPlatformsOfFiles(gradle([`-    debugImplementation(libs.compose.ui.tooling)`]))).toEqual([`android`])
    expect(uiPlatformsOfFiles(gradle([`+        resValue("string", "app_name", "Exponential")`]))).toEqual([`android`])
    expect(uiPlatformsOfFiles([{ path: `apps/android/app/build.gradle.kts`, patch: null }])).toEqual([`android`])
  })

  it(`Android build tooling draws nothing by path; the version catalog and main sources still draw`, () => {
    expect(
      uiPlatformsOfPaths([
        `apps/android/gradle.properties`,
        `apps/android/gradle/wrapper/gradle-wrapper.properties`,
        `apps/android/gradlew`,
        `apps/android/app/proguard-rules.pro`,
        `apps/android/macrobenchmark/src/main/java/StartupBenchmark.kt`,
        `apps/android/app/src/testFixtures/java/Fake.kt`,
        `apps/android/Gemfile.lock`,
      ])
    ).toEqual([])
    expect(uiPlatformsOfPaths([`apps/android/gradle/libs.versions.toml`])).toEqual([`android`])
    expect(uiPlatformsOfPaths([`apps/android/app/src/main/res/values/strings.xml`])).toEqual([`android`])
    expect(uiPlatformsOfPaths([`apps/android/app/src/main/java/com/exponential/app/ui/Board.kt`])).toEqual([`android`])
  })

  it(`#210: the desktop's sync, watchdog and steer plumbing passes; a render line in it draws`, () => {
    const heartbeat = [`@@ -10,3 +10,5 @@`, `-    let interval = Duration::from_secs(30);`, `+    let interval = Duration::from_secs(10);`, `+    watchdog.beat();`].join(`\n`)
    const plumbing = [
      `apps/desktop/crates/ui/src/device_sync.rs`,
      `apps/desktop/crates/ui/src/connection_watchdog.rs`,
      `apps/desktop/crates/ui/src/steer_wiring.rs`,
      `apps/desktop/crates/ui/src/session.rs`,
    ].map((path) => ({ path, patch: heartbeat }))
    expect(
      uiPlatformsOfFiles([
        ...plumbing,
        { path: `apps/desktop/crates/coding/src/pickup.rs`, patch: heartbeat },
        { path: `apps/desktop/crates/steer/src/lib.rs`, patch: heartbeat },
      ])
    ).toEqual([])
    const render = `${heartbeat}\n+        div().child(Label::new("Offline")).text_sm()`
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/device_sync.rs`, patch: render }])).toEqual([`desktop`])
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/session_bus.rs`, patch: `@@ -1 +1 @@\n+fn view() -> impl IntoElement {` }])).toEqual([`desktop`])
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/device_sync.rs`, patch: null }])).toEqual([`desktop`])
  })

  it(`the same plumbing lines in a view file still draw; test and bench modules never do`, () => {
    const heartbeat = `@@ -1 +1 @@\n+    watchdog.beat();`
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/sidebar.rs`, patch: heartbeat }])).toEqual([`desktop`])
    expect(uiPlatformsOfFiles([{ path: `apps/desktop/crates/ui/src/device_page.rs`, patch: heartbeat }])).toEqual([`desktop`])
    expect(
      uiPlatformsOfPaths([
        `apps/desktop/crates/ui/src/caret_tests.rs`,
        `apps/desktop/crates/ui/src/rail_bench.rs`,
        `apps/desktop/crates/ui/src/deep_link_test.rs`,
        `apps/desktop/crates/eui-gpui/src/button_tests.rs`,
      ])
    ).toEqual([])
  })
})

// #FEED-389 (#413): a desktop file's change only inside its trailing
// `#[cfg(test)] mod tests` (a flake fix) draws nothing; read from both sides.
describe(`withDecidingPatches: a desktop change inside the test module only`, () => {
  const source = (body: string, test: string) =>
    [`use gpui::div;`, ``, `pub fn view() -> impl IntoElement {`, `    div().child("${body}")`, `}`, ``, `#[cfg(test)]`, `mod tests {`, `    use super::*;`, ``, `    #[test]`, `    fn it_works() {`, `        ${test}`, `    }`, `}`, ``].join(`\n`)
  const path = `apps/desktop/crates/ui/src/coding_flow.rs`
  const files = [{ path, patch: `@@ -13 +13 @@\n-        a\n+        b` }]
  const reading = (base: string, head: string) => async (_path: string, side: `base` | `head`) => (side === `base` ? base : head)

  it(`#413: only test lines changed → no picture; a drawing line changed → desktop`, async () => {
    expect(uiPlatformsOfFiles(files)).toEqual([`desktop`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, reading(source(`Hi`, `assert!(true);`), source(`Hi`, `assert_eq!(1, 1);`))))).toEqual([])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, reading(source(`Hi`, `a();`), source(`Ho`, `b();`))))).toEqual([`desktop`])
  })

  it(`a module that is not the file's tail, a new file or an unreadable side still draws`, async () => {
    const notTail = (test: string) => `${source(`Hi`, test)}\npub fn more() {}\n`
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, reading(notTail(`a();`), notTail(`b();`))))).toEqual([`desktop`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, async (_p, side) => (side === `base` ? null : source(`Hi`, `a();`))))).toEqual([`desktop`])
    expect(uiPlatformsOfFiles(await withDecidingPatches(files, async () => { throw new Error(`offline`) }))).toEqual([`desktop`])
  })

  it(`testTailStart finds the trailing module only`, () => {
    expect(testTailStart(source(`Hi`, `a();`))).toBe(6)
    expect(testTailStart(`fn a() {}\n`)).toBe(-1)
    expect(testTailStart(`#[cfg(test)]\nmod tests {\n}\nfn b() {}\n`)).toBe(-1)
  })
})

// #438's independent read: the module's end is found by braces, not by
// indentation, and a module head inside a string literal is no head.
describe(`testTailStart: braces, not formatting`, () => {
  it(`a module closed early by an indented brace draws`, () => {
    const text = [`use gpui::div;`, ``, `#[cfg(test)]`, `mod tests {`, `    #[test] fn t() {}`, `    }`, `    pub fn view() -> impl IntoElement { div().child("changed") }`, `    pub fn other() {`, `}`, ``].join(`\n`)
    expect(testTailStart(text)).toBe(-1)
  })

  it(`a module head inside an earlier string literal is not the module`, () => {
    const text = [`const S: &str = "`, `#[cfg(test)]`, `mod x {`, `";`, `pub fn view() {`, `    let _ = '{';`, `}`, ``].join(`\n`)
    expect(testTailStart(text)).toBe(-1)
  })

  it(`strings, chars, lifetimes and comments with braces don't count`, () => {
    const text = [`fn a<'a>(s: &'a str) -> char { let _ = "}{"; /* { /* } */ */ '}' } // {`, ``, `#[cfg(test)]`, `#[allow(unused)]`, `mod tests {`, `    fn b() { let _ = '\\''; let _ = "\\"{"; }`, `}`, ``].join(`\n`)
    expect(testTailStart(text)).toBe(2)
  })

  it(`a raw string or unbalanced braces: unsure, so it draws`, () => {
    expect(testTailStart([`const S: &str = r#"}"#;`, `#[cfg(test)]`, `mod tests {`, `}`, ``].join(`\n`))).toBe(-1)
    expect(testTailStart([`fn a() {`, `#[cfg(test)]`, `mod tests {`, `}`, ``].join(`\n`))).toBe(-1)
  })
})

describe(`testTailStart: prefixed raw strings and escaped chars`, () => {
  const tail = [`#[cfg(test)]`, `mod tests {`, `    fn t() {}`, `}`, ``]
  it(`a byte or C raw string is unsure, so it draws`, () => {
    expect(testTailStart([`fn a() { let s = br"\\"; {`, `}`, ...tail].join(`\n`))).toBe(-1)
    expect(testTailStart([`fn a() { let s = cr#"}"#; }`, ...tail].join(`\n`))).toBe(-1)
  })
  it(`escaped char literals end where Rust ends them`, () => {
    expect(testTailStart([`fn a() { let q = '\\''; let b = '{'; let c = '\\\\'; let d = '\\u{7b}'; let e = b'\\''; }`, ...tail].join(`\n`))).toBe(1)
  })
})

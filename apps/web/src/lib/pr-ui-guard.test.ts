import { describe, expect, it } from "vitest"
import {
  missingPicturesMessage,
  missingPlatformPictures,
  uiPlatformsOfPaths,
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

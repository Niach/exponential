import { TEAM_SETUP_COPY } from "@exp/domain-contract/team-setup"

// EXP-725: the first-run wizard runs the SAME steps in the SAME order with the
// SAME words on all four clients (team -> board -> invite -> devices), so the
// copy for steps 2-4 is ONE table and `onboarding-copy.test.ts` reads the
// native sources off disk to prove they still say the same thing:
//
//   desktop  crates/ui/src/onboarding.rs                     (ONBOARDING_COPY)
//   iOS      UI/Onboarding/OnboardingCopy.swift              (both tables)
//   Android  ui/onboarding/OnboardingCopy.kt                 (both tables)
//
// Step 1 (name the team / join) keeps its two style families on purpose: the
// web card is the desktop reference and the iOS TeamSetup sheet the mobile
// one (EXP-698), so those strings stay out of here. The devices step's two
// sub-cards reuse the getting-started `desktop` and `server` entries, which
// are already gated the same way. Keep every string free of quotes,
// apostrophes, backslashes and non-ASCII punctuation (no ellipsis, no em
// dash): the drift test matches them as literals inside Swift/Kotlin/Rust
// source, and in-flight labels like "Creating…" therefore stay inline.
// #EXP-2277: the step strings ARE team-setup.json's `copy` (the fixture is the
// source now); this table keeps the EXP-725 shape the drift test and the
// device-setup block read.
const C = TEAM_SETUP_COPY

export const ONBOARDING_COPY = {
  board: {
    title: C.board.title,
    subtitle: C.board.subtitle,
    create: C.board.create,
  },
  invite: {
    title: C.people.title,
    subtitle: C.people.subtitle,
    generate: C.people.generate,
    copy: C.people.copy,
    copied: C.people.copied,
  },
  devices: {
    title: C.devices.title,
    yours: C.devices.yours,
    none: C.devices.none,
  },
  nav: {
    skip: C.skip,
    continue: C.continue,
  },
} as const

/** Strings only the phones render: their wizard has a welcome page before
 * the team step and a done page after the devices step, and a persistent
 * sign-out escape. Gated against the two mobile copy files only. */
export const MOBILE_ONBOARDING_COPY = {
  share: `Share`,
  doneTitle: `All set`,
  doneBody: `Your first board is ready.`,
  doneButton: `Open Exponential`,
  retry: `Try again`,
  signOut: `Sign out`,
} as const

/** Every leaf string of a copy table, for the drift test. */
export function onboardingCopyStrings(
  table: Record<string, string | Record<string, string>>
): string[] {
  return Object.values(table).flatMap((value) =>
    typeof value === `string` ? [value] : Object.values(value)
  )
}

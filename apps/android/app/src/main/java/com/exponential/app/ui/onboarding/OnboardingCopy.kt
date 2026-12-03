package com.exponential.app.ui.onboarding

/**
 * The first-run wizard's drift table (EXP-725): web owns the canonical tables
 * in `apps/web/src/components/onboarding/onboarding-copy.ts` and its
 * `onboarding-copy.test.ts` reads THIS file, asserting every string appears
 * here verbatim, so each value stays a plain, single-line, double-quoted
 * literal with no escapes and no non-ASCII punctuation.
 *
 * #EXP-2277: the whole team setup flow's copy is [com.exponential.app.domain.TeamSetup.Copy]
 * (compared whole against team-setup.json by `TeamSetupTest`); this table
 * stays the drift set the shared components (invite link card, device
 * setup block) still read.
 */
object OnboardingCopy {
    const val BOARD_TITLE = "Create your first board"
    const val BOARD_SUBTITLE =
        "Boards hold your issues. Connect a GitHub repository to code on them. Everything can be changed later."
    const val BOARD_CREATE = "Create board"

    const val INVITE_TITLE = "Invite your teammates"
    const val INVITE_SUBTITLE =
        "Teammates share boards, reviews and the inbox. You can also invite people later from team settings."
    const val INVITE_GENERATE = "Generate invite link"
    const val INVITE_COPY = "Copy link"
    const val INVITE_COPIED = "Copied"

    const val DEVICES_TITLE = "Set up your devices"
    const val DEVICES_YOURS = "Your devices"
    const val DEVICES_NONE =
        "No devices yet. Sign in on the desktop app or a server and it shows up here."

    const val SKIP = "Skip for now"
    const val CONTINUE = "Continue"

    // ── Mobile-only: the phones' wizard has a welcome page before the team
    // step, a done page after the devices step, and a persistent sign-out. ──

    const val SHARE = "Share"
    const val DONE_TITLE = "All set"
    const val DONE_BODY = "Your first board is ready."
    const val DONE_BUTTON = "Open Exponential"
    const val RETRY = "Try again"
    const val SIGN_OUT = "Sign out"
}

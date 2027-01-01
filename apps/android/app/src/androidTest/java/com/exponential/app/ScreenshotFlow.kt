package com.exponential.app

import android.Manifest
import android.os.Build
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.test.espresso.Espresso
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.rule.GrantPermissionRule
import com.exponential.app.data.steer.SteerTestHooks
import java.net.URI
import java.util.TimeZone
import tools.fastlane.screengrab.Screengrab
import tools.fastlane.screengrab.UiAutomatorScreenshotStrategy

/**
 * Shared driving machinery for the screengrab capture suites
 * ([StoreScreenshotsTest] and [StyleguideScreenshotsTest]).
 *
 * Both suites drive the REAL app UI end-to-end against a locally seeded backend
 * (apps/web/scripts/seed-screenshots.ts), so they share the instance picker →
 * password login flow, the polling helpers and the diff expansion.
 *
 * Synchronization notes:
 * - [waitFor] polls semantics, gating on content appearing rather than on
 *   waitForIdle. With an auto-advancing clock every query still waits for
 *   idleness, which an infinite animation never grants; [pauseClock] hands
 *   time to the flow so it cannot hang (EXP-1154).
 * - Screenshots use [UiAutomatorScreenshotStrategy]: the default reflection
 *   -based strategy renders a blank window for Compose surfaces.
 */
class ScreenshotFlow(private val composeRule: ComposeTestRule) {

    companion object {
        const val DEFAULT_INSTANCE_URL = "http://10.0.2.2:5173"

        /** The host loopback alias, from inside the emulator (EXP-812). */
        const val DEFAULT_STEER_RELAY_URL = "ws://10.0.2.2:4002"

        const val DEMO_EMAIL = "demo@exponential.at"
        const val DEMO_PASSWORD = "screenshots-demo"

        /**
         * The seed's SECOND identity (EXP-627): verified, member of nothing,
         * with a null `onboardingCompletedAt`. Signing in as them is the only
         * way to photograph the first-run wizard — the demo user finished it
         * long ago and is bounced straight to a board. Accounts are keyed per
         * (instance, userId) — `ServerAccount.makeId` — so "Add server" pointed
         * at the SAME instance adds the newcomer ALONGSIDE the demo account
         * rather than replacing it (and `AccountDeduplicator` only prunes
         * TOKENLESS duplicates, so the signed-in demo row survives). Keep in
         * lockstep with `apps/web/scripts/screenshot-demo.ts`.
         */
        const val NEWCOMER_EMAIL = "newcomer@exponential.at"
        const val NEWCOMER_PASSWORD = "screenshots-newcomer"

        /**
         * The seed's THIRD identity (EXP-725): verified, owner of a BOARD-LESS
         * team of one, and still a null `onboardingCompletedAt` (a board would
         * let the server backfill the flag and the wizard would never resume)
         * — the only account that can be dropped on the wizard's invite and
         * devices steps, which both need a team to exist. The newcomer above has none, so signing in as THEM lands on
         * the team step and stays there.
         *
         * Keep in lockstep with `apps/web/scripts/screenshot-demo.ts`.
         */
        const val STARTER_EMAIL = "starter@exponential.at"
        const val STARTER_PASSWORD = "screenshots-starter"

        /** APP-5 — the seeded showcase issue (description + the only comment list). */
        const val SHOWCASE_ISSUE_TITLE = "Reduce cold start below 800 ms"

        /**
         * EXP-1309: the zone the seed's pinned instants are printed in
         * (`DEMO_TIMEZONE`, `apps/web/scripts/screenshot-demo.ts`): message
         * rows print a TIME OF DAY (`09:14`), which web and iOS read in the
         * capture host's zone. Keep in lockstep.
         */
        const val DEMO_TIME_ZONE = "Europe/Berlin"

        /** InstanceScreen's demoted self-hosting entry (EXP-14). */
        const val SELF_HOST_LINK = "Use a self-hosted instance"

        /** One [pump] step: a few frames of the paused main clock. */
        const val FRAME_PUMP_MS = 64L

        /** Real-time pause between polls (and between [settle]'s pumps). */
        const val POLL_SLEEP_MS = 50L

        /** Tries for one picture (see [screenshot]). */
        const val SCREENSHOT_TRIES = 4

        /*
         * How long a step may take before the run FAILS (EXP-1267). A missing
         * node must cost seconds, not minutes; pick the class by what the node
         * waits ON. The failure names the matcher (see [pollUntil]).
         */

        /** A cold launch reaching its first screen. */
        const val LAUNCH_TIMEOUT = 20_000L

        /** UI navigation: a push, a sheet, a tab, a control on a screen already up. */
        const val NAV_TIMEOUT = 8_000L

        /**
         * Synced content AFTER the first sync landed — every shape starts at
         * sign-in, so once the board's rows are in the rest follow within
         * seconds (and a reused session resumes from its local cache).
         */
        const val SYNC_TIMEOUT = 15_000L

        /** The FIRST sync after sign-in, gated once on the board's showcase row. */
        const val FIRST_SYNC_TIMEOUT = 60_000L

        /**
         * Loads beyond the local backend: PR files from GitHub, the relay
         * replaying a transcript, the stand-in desktop's device + readiness.
         */
        const val NETWORK_TIMEOUT = 30_000L

        /** An OPTIONAL node that renders together with one already on screen. */
        const val SIBLING_TIMEOUT = 2_000L

        /**
         * Backend the emulator talks to. `instanceUrl` is passed through by the
         * fastlane lanes from SCREENGRAB_INSTANCE_URL.
         */
        fun instanceUrl(): String =
            InstrumentationRegistry.getArguments().getString("instanceUrl") ?: DEFAULT_INSTANCE_URL

        /**
         * Relay authority the emulator dials (EXP-812). The server mints the
         * dial URL from its own STEER_RELAY_URL — `ws://localhost:4002` on a
         * capture host, which inside the emulator is the emulator — so the
         * suite rewrites the authority to the host alias. `steerRelayUrl` is
         * passed through by the fastlane lanes from SCREENGRAB_STEER_RELAY_URL.
         */
        fun steerRelayUrl(): String =
            InstrumentationRegistry.getArguments().getString("steerRelayUrl")
                ?: DEFAULT_STEER_RELAY_URL

        /**
         * Applied ONLY against a host-local backend: a run pointed at a real
         * instance (cloud or a LAN server) must dial the relay that instance
         * actually minted, untouched.
         */
        fun applySteerRelayOverride() {
            val host = runCatching { URI(instanceUrl()).host }.getOrNull()
            if (host == "10.0.2.2" || host == "localhost" || host == "127.0.0.1") {
                SteerTestHooks.relayAuthority = steerRelayUrl()
            }
        }

        /**
         * Pre-grant POST_NOTIFICATIONS (SDK 33+) so MainActivity's permission
         * request never shows a system dialog over the screenshots. Must be
         * chained OUTSIDE the compose rule so the grant lands before the
         * activity (and its permission request) launches.
         */
        fun permissionRule(): GrantPermissionRule =
            if (Build.VERSION.SDK_INT >= 33) {
                GrantPermissionRule.grant(Manifest.permission.POST_NOTIFICATIONS)
            } else {
                GrantPermissionRule.grant()
            }

        /**
         * Pins THIS process's default zone to [DEMO_TIME_ZONE] (the app runs
         * in the instrumentation's process, and every clock it prints reads
         * `ZoneId.systemDefault()`), so a shot never depends on the emulator's
         * zone. Returns the previous zone for [restoreTimeZone].
         */
        fun pinDemoTimeZone(): TimeZone {
            val previous = TimeZone.getDefault()
            TimeZone.setDefault(TimeZone.getTimeZone(DEMO_TIME_ZONE))
            return previous
        }

        fun restoreTimeZone(previous: TimeZone) {
            TimeZone.setDefault(previous)
        }

        /** Compose surfaces only render into a screenshot via UiAutomator. */
        fun useUiAutomatorScreenshots() {
            Screengrab.setDefaultScreenshotStrategy(UiAutomatorScreenshotStrategy())
        }

        /**
         * The optional per-run shot allowlist (EXP-642).
         *
         * `bundle exec fastlane screenshots shots:1_board,2_issue-detail`
         * appends `shots <ids>` to screengrab's launch arguments, which arrive
         * here as the `shots` instrumentation argument. Unset = capture
         * everything, which is what a plain lane run does.
         *
         * Only the CAPTURE is skipped, never the navigation: the suites are one
         * long scripted walk through the app, and skipping a tap would strand
         * every later shot on the wrong screen. A subset run is therefore not
         * faster, only narrower — exactly what the automation needs when a diff
         * touched two views.
         */
        private val requestedShots: Set<String>? by lazy {
            InstrumentationRegistry.getArguments().getString("shots")
                ?.split(',', ' ', '\n')
                ?.map { it.trim() }
                ?.filter { it.isNotEmpty() }
                ?.toSet()
                ?.takeIf { it.isNotEmpty() }
        }

        /** Every id a suite actually reached — the typo check compares it. */
        private val offeredShots = mutableSetOf<String>()

        /** Whether a scoped run asked for any of [names] (unscoped = yes). */
        fun anyRequested(vararg names: String): Boolean =
            requestedShots?.let { requested -> names.any { it in requested } } ?: true

        /** Records [name] as reached and reports whether to capture it. */
        fun isShotWanted(name: String): Boolean {
            offeredShots += name
            return requestedShots?.contains(name) ?: true
        }

        /**
         * Requested ids the suite never reached — a misspelt `shots:` value, or
         * a name from the other lane. Almost always a typo, which would
         * otherwise look like a perfectly green empty run.
         */
        fun unreachedShots(): List<String> =
            requestedShots?.minus(offeredShots)?.sorted() ?: emptyList()

        /** Whether a SCOPED run asked only for ids among [names] (unscoped = no):
         *  a suite owning none of them can skip its whole walk. */
        fun requestedOnlyAmong(names: Set<String>): Boolean =
            requestedShots?.let { names.containsAll(it) } ?: false
    }

    /**
     * Capture [name] — unless it is outside this run's `shots` allowlist, in
     * which case nothing is written.
     *
     * Every capture in both suites goes through this wrapper rather than
     * `Screengrab.screenshot` directly, so the allowlist can never be bypassed
     * by accident. The literal `screenshot("…"` at each call site is
     * load-bearing: `packages/view-catalog/src/views.test.ts` greps for it to
     * prove the suites and the catalog list the same shots.
     *
     * [popRects] additionally writes the store compositor's pop-out rect
     * sidecar for this shot (EXP-627, see [PopRects]) — the store lane only.
     */
    fun screenshot(name: String, popRects: Boolean = false) {
        if (!isShotWanted(name)) {
            android.util.Log.i("EXP-642", "shots: skipping $name — not in the `shots` allowlist")
            return
        }
        pump()
        if (popRects) PopRects.dump(composeRule, name)
        // A loaded emulator sometimes hands back no bitmap: take it again.
        for (attempt in 1..SCREENSHOT_TRIES) {
            try {
                Screengrab.screenshot(name)
                return
            } catch (failure: RuntimeException) {
                if (attempt == SCREENSHOT_TRIES) throw failure
                android.util.Log.w("EXP-642", "shots: $name came back empty (try $attempt)", failure)
                Thread.sleep(3_000)
            }
        }
    }

    /**
     * Waits out the cold launch until the instance picker is on screen,
     * touching NOTHING. Split out of [chooseInstance] (EXP-566) so the
     * styleguide suite can photograph the untouched picker before the sign-in
     * flow starts driving it.
     */
    fun awaitInstancePicker() {
        waitFor(hasText(SELF_HOST_LINK), LAUNCH_TIMEOUT)
    }

    /**
     * Instance picker: cloud is the primary path (EXP-14), so reveal the
     * self-hosted URL field, then point the app at the seeded backend.
     */
    fun chooseInstance(instanceUrl: String) {
        awaitInstancePicker()
        composeRule.onNode(hasText(SELF_HOST_LINK)).performClick()
        waitFor(hasTestTag("instance-url-field"), NAV_TIMEOUT)
        composeRule.onNode(hasTestTag("instance-url-field")).apply {
            performTextClearance()
            performTextInput(instanceUrl)
        }
        composeRule.onNode(hasText("Continue")).performClick()
    }

    /**
     * Waits for the login screen to finish resolving /api/auth-config, then
     * opens the email step. EXP-857 hides the email form behind "Continue with
     * email", so that button is what proves the config resolved; the field only
     * exists after the tap.
     */
    fun awaitLoginScreen() {
        // /api/auth-config is a request to the backend.
        waitFor(hasTestTag("login-continue-with-email"), SYNC_TIMEOUT)
        composeRule.onNode(hasTestTag("login-continue-with-email")).performClick()
        waitFor(hasTestTag("login-email-field"), NAV_TIMEOUT)
    }

    /** Fills in the demo credentials and submits. */
    fun submitLogin(email: String = DEMO_EMAIL, password: String = DEMO_PASSWORD) {
        // An instance that can mail leads with the one-time code form
        // (EXP-857); the screenshot run has no inbox, so take the password
        // branch whenever it is offered.
        if (exists(hasTestTag("login-use-password"))) {
            composeRule.onNode(hasTestTag("login-use-password")).performClick()
            waitFor(hasTestTag("login-password-field"), NAV_TIMEOUT)
        }
        composeRule.onNode(hasTestTag("login-email-field")).performTextInput(email)
        composeRule.onNode(hasTestTag("login-password-field")).performTextInput(password)
        Espresso.closeSoftKeyboard()
        composeRule.onNode(hasTestTag("login-submit-button")).performClick()
    }

    /** Instance picker → login → submit, i.e. the whole cold-start sign-in. */
    fun signIn(instanceUrl: String) {
        chooseInstance(instanceUrl)
        awaitLoginScreen()
        submitLogin()
    }

    /**
     * Hands the main test clock to the flow (EXP-1154): `autoAdvance = false`.
     *
     * With the clock auto-advancing, Compose only reports idle once nothing
     * awaits a frame, so ANY infinite animation on screen (or on a composed
     * neighbour page, e.g. the Work screen's pager keeps the Run face beside
     * Issue/Changes, with its spinners and working marks) times out every
     * semantics query and click with ComposeNotIdleException. With the clock
     * paused, idleness ignores frame awaiters and the flow drives time itself:
     * [waitFor], [waitForGone], [exists], [settle] and [screenshot] each
     * [pump] frames, so the UI still advances between steps. Product code is
     * untouched.
     */
    fun pauseClock() {
        composeRule.mainClock.autoAdvance = false
    }

    /**
     * Advances the main clock by [millis] of frames. Harmless with an
     * auto-advancing clock; essential after [pauseClock], where nothing else
     * moves time (recomposition, layout and animations all wait on it).
     */
    fun pump(millis: Long = FRAME_PUMP_MS) {
        composeRule.mainClock.advanceTimeBy(millis)
    }

    /** Poll (pumping frames, never requiring idleness) until [matcher] matches a node. */
    fun waitFor(matcher: SemanticsMatcher, timeoutMillis: Long, useUnmergedTree: Boolean = false) {
        pollUntil(timeoutMillis, "no node matching ${matcher.description}") {
            composeRule.onAllNodes(matcher, useUnmergedTree).fetchSemanticsNodes().isNotEmpty()
        }
    }

    /** #EXP-1561: swipe the lazy [list] back to its end (a drag at the end
     *  re-arms its follow mode, which pins the newest row). */
    fun scrollListToEnd(list: SemanticsMatcher, swipes: Int = 8) {
        repeat(swipes) {
            composeRule.onNode(list).performTouchInput { swipeUp() }
            pump()
        }
    }

    /**
     * #EXP-1561: poll until [matcher] exists in the lazy [list], swiping it
     * DOWN (towards older rows) between checks, so a row the list has not
     * composed above the viewport still counts.
     */
    fun waitForInList(list: SemanticsMatcher, matcher: SemanticsMatcher, timeoutMillis: Long) {
        pollUntil(timeoutMillis, "no node matching ${matcher.description} in ${list.description}") {
            composeRule.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty() ||
                run {
                    composeRule.onNode(list).performTouchInput { swipeDown() }
                    false
                }
        }
    }

    /**
     * The one poll loop: pump, check, sleep. Own loop rather than
     * `composeRule.waitUntil`, which only moves time on an auto-advancing
     * clock and so would spin on a frozen UI after [pauseClock].
     */
    private fun pollUntil(timeoutMillis: Long, what: String, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMillis
        while (true) {
            pump()
            if (condition()) return
            if (System.currentTimeMillis() > deadline) {
                throw androidx.compose.ui.test.ComposeTimeoutException(
                    "Missing after ${timeoutMillis / 1000}s — $what",
                )
            }
            Thread.sleep(POLL_SLEEP_MS)
        }
    }

    /**
     * Like [waitFor], but REPORTS the timeout instead of failing the run — for
     * the handful of gates whose content is optional (a seed that predates the
     * shot, an empty state that is itself worth photographing).
     */
    fun waitForOptional(matcher: SemanticsMatcher, timeoutMillis: Long): Boolean =
        runCatching { waitFor(matcher, timeoutMillis) }.isSuccess

    /** Poll until no node matches [matcher] anymore. */
    fun waitForGone(matcher: SemanticsMatcher, timeoutMillis: Long) {
        pollUntil(timeoutMillis, "a node matching ${matcher.description} never went away") {
            composeRule.onAllNodes(matcher).fetchSemanticsNodes().isEmpty()
        }
    }

    /** True if [matcher] currently matches at least one node (no waiting). */
    fun exists(matcher: SemanticsMatcher): Boolean {
        pump()
        return composeRule.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()
    }

    /**
     * Let animations / async images finish before capturing: real time passes
     * (images decode, sync lands) while frames are pumped in step with it.
     */
    fun settle(longer: Boolean = false) {
        val until = System.currentTimeMillis() + if (longer) 2_000 else 1_000
        while (System.currentTimeMillis() < until) {
            pump()
            Thread.sleep(POLL_SLEEP_MS)
        }
    }
}

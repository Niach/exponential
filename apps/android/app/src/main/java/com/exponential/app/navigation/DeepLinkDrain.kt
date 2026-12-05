package com.exponential.app.navigation

import androidx.navigation.NavHostController
import kotlinx.coroutines.flow.first

/**
 * #ERR-44: THE deep-link drain's gate. Every way in from outside the app (a
 * notification tap, an App Link, a home widget, an app shortcut, a share)
 * lands in DeepLinkBus from MainActivity's onCreate (cold start) or
 * onNewIntent (warm start), and AppNavHost drains it here.
 *
 * A link can arrive before the NavHost has set its graph: a cold start's
 * first frames, a recreated activity's fresh controller, the update-required
 * screen (no NavHost at all). Navigating then threw "Cannot navigate to
 * chats. Navigation graph has not been set for NavController". So the link
 * stays in the bus until [ready] (the authenticated NavHost is the one on
 * screen) and this controller's graph is set, then [apply] runs ONCE and
 * [consume] clears it. Never dropped: a drain cancelled before [apply] (the
 * keys changed) leaves the target in the bus for the next one; [consume]
 * follows [apply] with no suspension point between them, so a link is never
 * applied twice.
 */
suspend fun <T : Any> NavHostController.drainDeepLink(
    target: T?,
    ready: Boolean,
    consume: () -> Unit,
    apply: suspend (T) -> Unit,
) {
    if (target == null || !ready) return
    awaitGraph()
    apply(target)
    consume()
}

/** #ERR-44: suspends until this controller's NavHost has set its graph (its
 *  start destination is on the back stack). The public entry flow, not
 *  `currentBackStack` (restricted to the navigation library group: lint
 *  RestrictedApi). It replays the current entry and emits none before the
 *  graph is set. */
suspend fun NavHostController.awaitGraph() {
    currentBackStackEntryFlow.first()
}

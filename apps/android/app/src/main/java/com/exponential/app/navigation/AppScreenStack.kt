package com.exponential.app.navigation

import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import com.exponential.app.domain.Apps

// #FEED-421 (apps.json THE RUN VIEW): an app's own screens are nav entries,
// so Back (the button, the gesture and its preview) returns through them and
// leaves the app only from the first.

/** The screen an entry showed when another opened over it, as its route (a
 *  tab tap moves it past the entry's own arguments). */
private const val SHOWN_KEY = "appShown"

private fun NavBackStackEntry.runningApp(): String? =
    if (destination.route == Routes.APP_RUN_PATTERN) arguments?.getString("appId") else null

/** An `app_navigate` on [from]'s screen ([Apps.screenStep]). */
fun NavController.openAppScreen(
    from: NavBackStackEntry,
    shown: Pair<String, Map<String, String>>,
    target: Pair<String, Map<String, String>>,
) {
    // A second press while the first one's screen slides in.
    if (currentBackStackEntry?.id != from.id) return
    val appId = from.runningApp() ?: return
    val beneath = previousBackStackEntry?.takeIf { it.runningApp() == appId }?.savedStateHandle
    val previous = beneath?.get<String>(SHOWN_KEY)
    val route = Routes.appScreen(appId, target.first, target.second.toSortedMap())
    when (Apps.screenStep(shown, target.takeIf { previous == route }, target)) {
        Apps.ScreenStep.Stay -> Unit
        Apps.ScreenStep.Back -> popBackStack()
        Apps.ScreenStep.Push -> {
            from.savedStateHandle[SHOWN_KEY] = Routes.appScreen(appId, shown.first, shown.second.toSortedMap())
            navigate(route)
        }
    }
}

/** Out of the app [from] runs, past every screen of it. */
fun NavController.leaveApp(from: NavBackStackEntry) {
    val appId = from.runningApp() ?: return
    while (currentBackStackEntry?.runningApp() == appId) if (!popBackStack()) return
}

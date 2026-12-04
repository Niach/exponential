package com.exponential.app.navigation

import androidx.navigation.NavHostController

/**
 * The authenticated graph's start: the onboarding wizard for a not-yet-
 * onboarded account, else Chats (the stack root).
 *
 * #EXP-2346: HELD per account. NavHost rebuilds its whole graph when its
 * start changes, which resets the back stack to the new start. Finishing
 * the wizard flips the onboarding flag a frame AFTER its Open navigated
 * (the account state is collected off the main thread), so a start read
 * live from the flag dropped that navigation: the joined team's `Open`
 * landed on Chats. Within one account the start never changes; an account
 * switch re-reads it (and AuthenticatedNav re-routes into the wizard).
 */
class AuthenticatedStart {
    private var heldAccountId: String? = null
    private var heldRoute: String? = null

    fun route(accountId: String?, needsOnboarding: Boolean): String {
        val held = heldRoute
        if (held != null && heldAccountId == accountId) return held
        return (if (needsOnboarding) ONBOARDING else MainTabs.CHATS).also {
            heldAccountId = accountId
            heldRoute = it
        }
    }

    companion object {
        const val ONBOARDING = "onboarding"
    }
}

/** The wizard's done step: Chats as the root, then [teamId]'s Teams landing. */
fun NavHostController.landAfterOnboarding(teamId: String?, marker: TabSwitchMarker? = null) {
    navigate(MainTabs.CHATS) { popUpTo(AuthenticatedStart.ONBOARDING) { inclusive = true } }
    // #EXP-2277: the done step's `Open {team}` lands on that team.
    teamId?.let { openTeam(it, marker) }
}

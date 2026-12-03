package com.exponential.app.ui.invite

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.TeamSetup
import com.exponential.app.ui.onboarding.TeamSetupFlow
import com.exponential.app.ui.onboarding.TeamSetupStart
import com.exponential.app.ui.onboarding.rememberSignedInAccount

/**
 * The invite landing page (#EXP-1632, web `/invite/$token`), since #EXP-2277
 * the team setup flow's `join` entry (team-setup.json): the invite preview
 * and `Join {team}`, then the devices step (a joiner who owns a server shares
 * it here, one who owns none gets the device setup block), then done.
 * Nothing is accepted until the Join press; an expired or used invite says so
 * in place of it. Opened mid-wizard, its done step finishes onboarding too.
 */
@Composable
fun InviteAcceptScreen(
    token: String,
    onAccepted: (teamId: String?) -> Unit,
) {
    val account = rememberSignedInAccount()
    val accountId by account.accountId.collectAsStateWithLifecycle()
    val email by account.userEmail.collectAsStateWithLifecycle()
    val start = remember(token) { TeamSetupStart(entry = TeamSetup.Entry.Join, inviteToken = token) }
    accountId?.let { id ->
        TeamSetupFlow(
            accountId = id,
            start = start,
            onFinish = onAccepted,
            userEmail = email,
        )
    }
}

package com.exponential.app.ui.onboarding

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.TeamSetup
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.SkeletonRows

/**
 * First-run onboarding: since #EXP-2277 THE team setup flow
 * ([TeamSetupFlow], team-setup.json) on its `first` entry (welcome → team →
 * board → people → devices → done) or its `join` entry (join → devices →
 * done) for an invitee whose sign-in claimed an email invite.
 * [OnboardingViewModel] resolves which and where; the done step's Open
 * stamps onboarding complete (server + local flag) and [onDone] leaves.
 */
@Composable
fun OnboardingScreen(
    /** [teamId] = the team the done step's Open names (null = none). */
    onDone: (teamId: String?) -> Unit,
    viewModel: OnboardingViewModel = hiltViewModel(),
) {
    val accountId by viewModel.accountId.collectAsStateWithLifecycle()
    val start by viewModel.start.collectAsStateWithLifecycle()
    val loadFailed by viewModel.loadFailed.collectAsStateWithLifecycle()
    val done by viewModel.done.collectAsStateWithLifecycle()
    val userEmail by viewModel.userEmail.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)

    // Keyed on the account: signing in as someone else restarts the wizard.
    LaunchedEffect(accountId) { viewModel.start(accountId) }
    // Reconcile self-heal: an account that already onboarded elsewhere skips the wizard.
    LaunchedEffect(done) { if (done) onDone(null) }

    val id = accountId
    val flow = start
    when {
        id != null && flow != null -> TeamSetupFlow(
            accountId = id,
            start = flow,
            onFinish = onDone,
            userEmail = userEmail,
        )
        // FEED-79: the failure itself is the Retry's toast; the screen keeps
        // only its way forward and the sign-out escape.
        loadFailed -> Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.Center) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(24.dp),
                modifier = Modifier.padding(32.dp),
            ) {
                TextButton(onClick = viewModel::retry) { Text(OnboardingCopy.RETRY) }
                SignedInFooter(email = userEmail, onSignOut = viewModel::signOut)
            }
        }
        // EXP-1275: still resolving = skeleton rows, never a spinner.
        else -> Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.TopCenter) {
            SkeletonRows(
                modifier = Modifier.widthIn(max = TeamSetup.MAX_WIDTH.dp).fillMaxWidth().padding(TeamSetup.PHONE_PADDING.dp),
                dot = false,
            )
        }
    }
}

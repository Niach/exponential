package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.Chats
import com.exponential.app.ui.theme.AppBackground
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.data.enet.EnetNodeManager
import com.exponential.app.data.sealed.InstallTrustSnapshot
import com.exponential.app.data.sealed.TrustRow
import com.exponential.app.domain.InstallApprovalView
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive

// #EXP-1950 (fixtures/install-trust.json, decisions a1 + b1; web
// `components/devices/install-approval.tsx`, iOS `InstallApproval.swift`): the
// approval of a new install and a team-mate's reset, drawn ONLY from core
// genUI parts ([InstallApprovalView]: Section, Stack, Row, Badge, Button,
// EmptyState) through [CiSurface], so the four platforms paint the same tree.
// Rows: Needs you, the phone's Devices too. Only rows `InstallTrust.reconcile`
// yields, never the server's word. A failed action = the toast
// (feedback-states.json). Approve / Remove only on a person's press.

/**
 * This install's trust, for the views (the keeper's snapshot). #EXP-2782 (no
 * active account): a screen of one server (its route's) reads that server's;
 * a tab root (Chats, Needs you, Devices) every signed-in server's together
 * ([mergeTrustSnapshots]), each row approved or removed on its own server.
 */
@HiltViewModel
class InstallTrustViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val nodes: EnetNodeManager,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    private val listAccounts: StateFlow<List<String>> = listedAccounts(auth, screenHandle)
        .stateIn(viewModelScope, SharingStarted.Eagerly, listedAccountsNow(auth, screenHandle))

    private val merged: StateFlow<AccountTrust> = combine(listAccounts, nodes.trust.snapshots) { ids, snapshots ->
        mergeTrustSnapshots(ids.mapNotNull { id -> snapshots[id]?.let { id to it } })
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), AccountTrust(InstallTrustSnapshot.NONE))

    val snapshot: StateFlow<InstallTrustSnapshot> = merged.map { it.snapshot }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), InstallTrustSnapshot.NONE)

    /** A team-mate's name by user id (a Reset row's title leads with it), every listed server's. */
    val memberNames: StateFlow<Map<String, String>> =
        perAccount(listAccounts) { id ->
            accountDatabaseFlow(kotlinx.coroutines.flow.flowOf(id), holder).scopedQuery(emptyList()) { it.userDao().observeAll() }
        }
            .map { parts -> parts.flatMap { it.second }.mapNotNull { user -> user.name?.let { user.id to it } }.toMap() }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure

    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    fun approve(row: TrustRow) = run(row, "approve") { accountId -> nodes.trust.approve(accountId, row) }

    fun remove(row: TrustRow) = run(row, "remove") { accountId -> nodes.trust.remove(accountId, row) }

    private fun run(row: TrustRow, verb: String, body: suspend (String) -> Unit) {
        val accountId = merged.value.accounts[row.installId] ?: listAccounts.value.firstOrNull() ?: return
        viewModelScope.launch(Dispatchers.IO) {
            try {
                body(accountId)
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                _failure.value = FailedAction(verb, "the install", trpcErrorMessage(err, ""))
            }
        }
    }
}

/** Every server's trust as one, with the server of each row. */
data class AccountTrust(val snapshot: InstallTrustSnapshot, val accounts: Map<String, String> = emptyMap())

/**
 * #EXP-2782: [parts] (account, snapshot) in the servers' order, the default
 * first: this install's own state and code are the first server's (where it
 * waits, the waiting page shows); the rows are every server's, an install id
 * once (the first server's), each mapped to its server.
 */
fun mergeTrustSnapshots(parts: List<Pair<String, InstallTrustSnapshot>>): AccountTrust {
    val first = parts.firstOrNull()?.second ?: return AccountTrust(InstallTrustSnapshot.NONE)
    val accounts = LinkedHashMap<String, String>()
    val rows = ArrayList<TrustRow>()
    for ((account, snapshot) in parts) {
        for (row in snapshot.rows) {
            if (accounts.putIfAbsent(row.installId, account) == null) rows += row
        }
    }
    return AccountTrust(first.copy(rows = rows), accounts)
}

/** The band of installs waiting for this install's approval (nothing when none). */
@Composable
fun PendingInstalls(
    rows: List<TrustRow>,
    modifier: Modifier = Modifier,
    memberName: (String) -> String? = { null },
    onApprove: (TrustRow) -> Unit,
    onRemove: (TrustRow) -> Unit,
) {
    if (rows.isEmpty()) return
    CiSurface(
        surfaceId = InstallApprovalView.TestIds.PENDING,
        tree = InstallApprovalView.pendingTree(rows.map { it to InstallApprovalView.title(it, memberName(it.userId)) }),
        modifier = modifier.fillMaxWidth().testTag(InstallApprovalView.TestIds.PENDING),
    ) { name, context, _ ->
        val id = (context?.get("id") as? JsonPrimitive)?.content ?: return@CiSurface
        val row = rows.firstOrNull { it.installId == id } ?: return@CiSurface
        when (name) {
            InstallApprovalView.Events.APPROVE -> onApprove(row)
            InstallApprovalView.Events.REMOVE -> onRemove(row)
        }
    }
}

/** This install, not approved yet: THE page EmptyState with its own code,
 *  where install-trust.json `waiting` stands it (web `max-w-md pt-[20vh]`). */
@Composable
fun InstallWaiting(code: String, modifier: Modifier = Modifier) {
    val top = with(LocalDensity.current) {
        (LocalWindowInfo.current.containerSize.height * InstallApprovalView.Waiting.TOP_OFFSET).toDp()
    }
    Box(modifier.fillMaxWidth().padding(top = top), contentAlignment = Alignment.TopCenter) {
        CiSurface(
            surfaceId = InstallApprovalView.TestIds.WAITING,
            tree = InstallApprovalView.waitingTree(code),
            modifier = Modifier
                .widthIn(max = InstallApprovalView.Waiting.MAX_WIDTH.dp)
                .fillMaxWidth()
                .testTag(InstallApprovalView.TestIds.WAITING),
        )
    }
}

/** The live band: the active account's rows, Approve / Remove through the keeper. */
@Composable
fun LivePendingInstalls(modifier: Modifier = Modifier, viewModel: InstallTrustViewModel = hiltViewModel()) {
    val snapshot by viewModel.snapshot.collectAsStateWithLifecycle()
    val names by viewModel.memberNames.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(failure, viewModel::claimFailure)
    PendingInstalls(
        rows = snapshot.rows,
        modifier = modifier,
        memberName = { names[it] },
        onApprove = viewModel::approve,
        onRemove = viewModel::remove,
    )
}

/**
 * Where an encrypted chat would open on an install that waits for approval
 * and holds no key of it: the waiting state instead of locked rows.
 */
@Composable
fun InstallWaitingGate(sealed: Boolean, holdsKey: Boolean, viewModel: InstallTrustViewModel = hiltViewModel()) {
    val snapshot by viewModel.snapshot.collectAsStateWithLifecycle()
    val code = snapshot.code
    if (!sealed || holdsKey || !snapshot.waiting || code == null) return
    // Under the chat header (its back stays), over the locked transcript.
    AppBackground(Modifier.statusBarsPadding().padding(top = Chats.Shell.ChatHeader.ROW.dp)) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
            InstallWaiting(code)
        }
    }
}

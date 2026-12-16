package com.exponential.app.data.intents

import android.content.Context
import android.widget.Toast
import com.exponential.app.data.api.CreateIssueInput
import com.exponential.app.data.api.IssuesApi
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.push.DeepLinkBus
import com.exponential.app.data.scope.ScopeStore
import com.exponential.app.data.scope.ScopeSurface
import com.exponential.app.domain.AppIntents
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.SessionTree
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * #EXP-1640 (app-intents.json): an App Action (Gemini / Assistant) on the
 * ACTIVE account. `create-issue` files the title through THE issues.create
 * path the New issue page uses (no other field: status = the board default)
 * on [AppIntents.intentBoard], answers `copy.created` and opens THE issue
 * page; no ScopePicker default = THE New issue page unboarded with the title
 * (`copy.askBoard`, #EXP-2279). `ask-agent` sends the text to the matched agent's conversation
 * through THE composer's send path ([SessionsApi.send]: sealed on the phone
 * when the tree has a key) and opens that conversation. Signed out =
 * `copy.signedOut`, nothing runs. A failed call = the toast the app's
 * failed actions use, nothing else.
 */
@Singleton
class AppIntentRunner @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val dbs: DatabaseHolder,
    private val scopes: ScopeStore,
    private val issuesApi: IssuesApi,
    private val sessionsApi: SessionsApi,
    private val deepLinks: DeepLinkBus,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun createIssue(spokenTitle: String?) = run("create", "the issue") {
        val accountId = signedInAccount() ?: return@run toast(AppIntents.SIGNED_OUT)
        val title = AppIntents.intentIssueTitle(spokenTitle.orEmpty()) ?: return@run toast(AppIntents.ASK_TITLE)
        val db = dbs.database(accountId)
        val boardIds = db.boardDao().observeAll().first().filter { it.deletedAt == null }.map { it.id }
        // #EXP-2279: THE ScopePicker default of the `issue` surface; none =
        // ask "Which board?" on THE New issue page, never the first board.
        val default = scopes.resolve(db, accountId, auth.userId.value, ScopePicker.Mode.TEAM_BOARD, ScopeSurface.Issue)
        val pick = AppIntents.intentBoard(boardIds, defaultBoardId = default.boardId, pickedId = null)
        val boardId = pick.boardId ?: return@run if (pick.ask) {
            toast(AppIntents.ASK_BOARD)
            deepLinks.openIssueDraft(title)
        } else {
            toast(AppIntents.NO_BOARD)
        }
        val created = issuesApi.create(accountId, CreateIssueInput(boardId = boardId, title = title))
        runCatching { db.issueDao().upsert(created) }
        toast(AppIntents.created(created.identifier))
        deepLinks.openIssue(created.id, rooted = true)
    }

    fun askAgent(spokenAgent: String?, text: String?) = run("send", "the message") {
        val default = signedInAccount() ?: return@run toast(AppIntents.SIGNED_OUT)
        val message = text?.trim()?.takeIf { it.isNotEmpty() } ?: return@run
        val spoken = spokenAgent.orEmpty()
        // #EXP-2782: every signed-in server's agents in ONE match (an exact
        // name anywhere beats a prefix on the default server), the default's
        // first; each server's own Assistant counts as the viewer's. The
        // message goes to the server of the agent the words name.
        val accounts = auth.accounts.value.filter { it.token != null }
            .sortedBy { if (it.id == default) 0 else 1 }
        val owner = HashMap<String, String>()
        val agents = ArrayList<AppIntents.Agent>()
        for (account in accounts) {
            val me = account.userId
            SessionTree.listAgents(
                dbs.database(account.id).agentDefinitionDao().observeAll().first().map(SessionTree::agentDefinition),
                emptyList(),
                teamId = null,
                me = me,
            ).forEach { a ->
                if (owner.putIfAbsent(a.agentId, account.id) != null) return@forEach
                agents += AppIntents.Agent(
                    id = a.agentId,
                    name = a.name,
                    sortOrder = agents.size,
                    role = if (a.assistant) DomainContract.agentRoleAssistant else DomainContract.agentRoleAgent,
                    ownerId = if (a.assistant) VIEWER else null,
                )
            }
        }
        val agentId = AppIntents.matchIntentAgent(agents, VIEWER, spoken)
            ?: return@run toast(AppIntents.noAgent(spoken.trim()))
        val account = owner.getValue(agentId)
        val result = sessionsApi.send(account, SessionsSendInput.toAgent(agentId, message))
        toast(AppIntents.sent(agents.first { it.id == agentId }.name))
        deepLinks.openSession(result.sessionId, rooted = true, account = account)
    }

    /** #EXP-2782: every server's own Assistant as the viewer's (user ids differ per server). */
    private val VIEWER = "\u0000viewer"

    /** The active account when it holds a session, else null (signed out). */
    private fun signedInAccount(): String? {
        val id = auth.defaultAccountId.value ?: return null
        return id.takeIf { auth.token.value != null && auth.accounts.value.any { it.id == id && it.token != null } }
    }

    /** feedback-states.json: a failed action = the `Couldn't {verb} {thing}` toast. */
    private fun run(verb: String, thing: String, block: suspend () -> Unit) {
        scope.launch {
            try {
                block()
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                toast(FeedbackStates.errorTitle(verb, thing))
            }
        }
    }

    private suspend fun toast(text: String) = withContext(Dispatchers.Main) {
        Toast.makeText(context, text, Toast.LENGTH_LONG).show()
    }

    companion object {
        /** The capability intents' actions (res/xml/shortcuts.xml). */
        const val ACTION_CREATE_ISSUE = "com.exponential.app.action.CREATE_ISSUE"
        const val ACTION_ASK_AGENT = "com.exponential.app.action.ASK_AGENT"
        const val EXTRA_TITLE = "title"
        const val EXTRA_AGENT = "agent"
        const val EXTRA_TEXT = "text"
    }
}

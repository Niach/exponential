package com.exponential.app.ui.agent

import android.content.Context
import android.net.Uri
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.SCREEN_ACCOUNT_KEY
import com.exponential.app.data.crossTeamOrder
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.agentAccount
import com.exponential.app.data.db.boardAccount
import com.exponential.app.data.db.isClosedDatabase
import com.exponential.app.data.db.issueAccount
import com.exponential.app.data.db.sessionAccount
import com.exponential.app.data.db.teamAccount
import com.exponential.app.domain.AgentComposerSeed
import com.exponential.app.domain.NewComposer
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.steer.steerDeviceFlow
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/**
 * #EXP-2782 (Danny: "we dont want any account switchers anywhere. NO ACTIVE
 * TEAM."): the New composer is not bound to the default server. It works on
 * ONE server at a time (its drafts, uploads, sends and creates are that
 * server's), and that server follows what the composer holds, never a mode:
 *
 * - opened from a screen that shows a server (a pushed page): that server;
 * - else the server the opener's seed names (a team, a board, a chat, an
 *   agent tab, an issue): a team's New › Chat on the Teams tab files there;
 * - else the server the composer was last used on, else the default.
 *
 * Its tabs and team filter also list the OTHER signed-in servers' agents,
 * online coding devices and teams ([Elsewhere]); picking one moves the
 * composer to that server, the text, title and files carried over. Another
 * server's Assistant is not listed (two tabs would both read "Assistant"
 * with nothing to tell them apart): each server's Assistant shows while the
 * composer is on that server (and on the Assistant tab).
 */
object ComposerAccounts {
    /** The account the composer opens on (see the object's comment). */
    fun resolve(
        route: String?,
        seeded: String?,
        lastUsed: String?,
        signedIn: List<String>,
        default: String?,
    ): String? = route?.takeIf { it in signedIn }
        ?: seeded?.takeIf { it in signedIn }
        ?: lastUsed?.takeIf { it in signedIn }
        ?: default?.takeIf { it in signedIn }
        ?: signedIn.firstOrNull()

    /** Whether the composer's server must be (re)resolved: none yet, or it
     *  was signed out; never while nothing is signed in. */
    fun needsResolve(current: String?, signedIn: List<String>): Boolean =
        signedIn.isNotEmpty() && (current == null || current !in signedIn)

    /** Whether the composer on [account] was MOVED there (it then never
     *  applies the opener's seed): it opened on another server. */
    fun moved(origin: String?, account: String?): Boolean = origin != null && account != null && origin != account

    /** One other server's options. */
    data class Server(
        val account: String,
        val agents: List<SessionTree.AgentRow>,
        val devices: List<SteerDevice>,
        val teams: List<TeamEntity>,
    )

    /** The other signed-in servers' options, in the accounts' order. */
    data class Elsewhere(val servers: List<Server> = emptyList()) {
        /** The other servers' agents (never their Assistant: see [ComposerAccounts]). */
        val agents: List<SessionTree.AgentRow> get() = servers.flatMap { s -> s.agents.filter { !it.assistant } }
        val devices: List<SteerDevice> get() = servers.flatMap { it.devices }
        val teams: List<TeamEntity> get() = servers.flatMap { it.teams }

        /** The server a tab value (`agent:<id>`, `device:<id>`) lives on; null = this one's. */
        fun accountOfTab(value: String, local: Set<String>): String? {
            if (value in local) return null
            val id = value.substringAfter(':', "").takeIf { it.isNotEmpty() } ?: return null
            return when {
                value == NewComposer.agentTab(id) -> servers.firstOrNull { s -> s.agents.any { !it.assistant && it.agentId == id } }?.account
                value == NewComposer.deviceTab(id) -> servers.firstOrNull { s -> s.devices.any { it.deviceId == id } }?.account
                else -> null
            }
        }

        /** The server holding the team [teamId] (null = none of the others). */
        fun accountOfTeam(teamId: String): String? = servers.firstOrNull { s -> s.teams.any { it.id == teamId } }?.account

        companion object {
            val NONE = Elsewhere()
        }
    }

    /** What a team filter press means: stay ([Local]) or go to another server ([Move]). */
    sealed interface TeamPress {
        data class Local(val filter: List<String>?) : TeamPress
        data class Move(val account: String, val teamId: String) : TeamPress
    }

    /**
     * The team filter lists this server's teams and the others'. A press on
     * another server's team moves the composer there with JUST that team
     * checked (a filter never spans servers); any other press is THE
     * filter's own rule ([teamFilterChange]) over this server's teams.
     */
    fun teamPress(current: List<String>?, raw: String, localTeamIds: List<String>, elsewhere: Elsewhere): TeamPress {
        val before = current?.toSet() ?: setOf(NewComposer.ALL)
        val after = raw.split(',').filter { it.isNotEmpty() }.toSet()
        val added = after - before
        added.firstOrNull { it !in localTeamIds && it != NewComposer.ALL }?.let { team ->
            elsewhere.accountOfTeam(team)?.let { return TeamPress.Move(it, team) }
        }
        val localRaw = after.filter { it == NewComposer.ALL || it in localTeamIds }.joinToString(",")
        return TeamPress.Local(teamFilterChange(current, localRaw, localTeamIds))
    }
}

/** A move to another server: the tab and team filter it lands on. */
data class ComposerMove(val account: String, val tab: String? = null, val teams: List<String>? = null)

/** What a move carries to the other server's composer. */
data class ComposerCarry(
    val account: String,
    val tab: String?,
    val teams: List<String>?,
    val text: String,
    val title: String?,
    val files: List<CarriedFile>,
) {
    data class CarriedFile(val uri: Uri, val bytes: ByteArray, val filename: String, val contentType: String)
}

/**
 * The New composer's server (see [ComposerAccounts]) and the other servers'
 * options. Made on the composer's nav entry (outside any server's scope).
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class ComposerAccountViewModel @Inject constructor(
    @ApplicationContext private val context: Context,
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val handle: SavedStateHandle,
) : ViewModel() {
    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private val _account = MutableStateFlow(handle.get<String>(KEY_ACCOUNT))
    /** The server the composer works on; null until resolved. */
    val account: StateFlow<String?> = _account

    private val _origin = MutableStateFlow(handle.get<String>(KEY_ORIGIN))
    /** The server the composer OPENED on: only its composer applies the
     *  opener's seed (a moved-to one starts from the carry alone). */
    val origin: StateFlow<String?> = _origin

    private val _carry = MutableStateFlow(restoredCarry())
    /** What the last move carries, until the moved-to composer took it. */
    val carry: StateFlow<ComposerCarry?> = _carry

    init {
        // Resolved once something is signed in, and again whenever the
        // composer's server is signed out under it (never while it stays).
        viewModelScope.launch {
            auth.accounts.map { accounts -> accounts.filter { it.token != null }.map { it.id } }
                .distinctUntilChanged()
                .collect { signedIn ->
                    if (!ComposerAccounts.needsResolve(_account.value, signedIn)) return@collect
                    val seeded = runCatching { seededAccount(AgentComposerSeed.fromArgs(handle)) }.getOrNull()
                    val resolved = ComposerAccounts.resolve(
                        route = handle.get<String>(SCREEN_ACCOUNT_KEY)?.takeIf { it.isNotBlank() },
                        seeded = seeded,
                        lastUsed = prefs.getString(KEY_LAST, null),
                        signedIn = signedIn,
                        default = auth.defaultAccountId.value,
                    )
                    if (_origin.value == null || _origin.value !in signedIn) {
                        _origin.value = resolved
                        handle[KEY_ORIGIN] = resolved
                    }
                    set(resolved)
                }
        }
    }

    private suspend fun seededAccount(seed: AgentComposerSeed): String? {
        seed.chatId?.let { id -> sessionAccount(auth, holder, id)?.let { return it } }
        seed.teamId?.let { id -> teamAccount(auth, holder, id)?.let { return it } }
        seed.boardId?.let { id -> boardAccount(auth, holder, id)?.let { return it } }
        seed.tab?.takeIf { it.startsWith("agent:") }?.substringAfter(':')?.let { id -> agentAccount(auth, holder, id)?.let { return it } }
        (seed.effectiveIssueIds.firstOrNull() ?: seed.prIssueId)?.let { id -> issueAccount(auth, holder, id)?.let { return it } }
        return null
    }

    private fun set(account: String?) {
        _account.value = account
        handle[KEY_ACCOUNT] = account
    }

    /** A pick of another server's tab or team: the composer moves there. */
    fun move(carry: ComposerCarry) {
        _carry.value = carry
        saveCarry(carry)
        set(carry.account)
        used(carry.account)
    }

    /** The moved-to composer took [carry]. */
    fun carried() {
        _carry.value = null
        saveCarry(null)
    }

    // The carry's text survives process death until the moved-to composer
    // took it (the files do not: their bytes stay in memory only).
    private fun saveCarry(carry: ComposerCarry?) {
        handle[KEY_CARRY_ACCOUNT] = carry?.account
        handle[KEY_CARRY_TAB] = carry?.tab
        handle[KEY_CARRY_TEAMS] = carry?.teams?.joinToString(",")
        handle[KEY_CARRY_TEXT] = carry?.text
        handle[KEY_CARRY_TITLE] = carry?.title
    }

    private fun restoredCarry(): ComposerCarry? {
        val account = handle.get<String>(KEY_CARRY_ACCOUNT) ?: return null
        return ComposerCarry(
            account = account,
            tab = handle.get<String>(KEY_CARRY_TAB),
            teams = handle.get<String>(KEY_CARRY_TEAMS)?.split(',')?.filter { it.isNotEmpty() },
            text = handle.get<String>(KEY_CARRY_TEXT).orEmpty(),
            title = handle.get<String>(KEY_CARRY_TITLE),
            files = emptyList(),
        )
    }

    /** A send or a Create on [account]: the composer opens there next time. */
    fun used(account: String?) {
        account ?: return
        prefs.edit().putString(KEY_LAST, account).apply()
    }

    /** The other signed-in servers' agents, online coding devices and teams. */
    val elsewhere: StateFlow<ComposerAccounts.Elsewhere> = combine(
        _account,
        auth.accounts.map { accounts -> accounts.filter { it.token != null && it.userId != null }.map { it.id to it.userId!! } }.distinctUntilChanged(),
    ) { current, servers -> if (current == null) emptyList() else servers.filter { it.first != current } }
        .distinctUntilChanged()
        .flatMapLatest { others ->
            if (others.isEmpty()) flowOf(ComposerAccounts.Elsewhere.NONE)
            else combine(others.map { (account, me) -> server(account, me) }) { ComposerAccounts.Elsewhere(it.toList()) }
        }
        .flowOn(Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), ComposerAccounts.Elsewhere.NONE)

    private fun server(account: String, me: String): Flow<ComposerAccounts.Server> {
        val db = holder.database(forAccountId = account)
        val empty = ComposerAccounts.Server(account, emptyList(), emptyList(), emptyList())
        return combine(
            db.agentDefinitionDao().observeAll(),
            db.teamDao().observeAll(),
            steerDeviceFlow(flowOf(db), flowOf(null), flowOf(me)),
        ) { definitions, teams, devices ->
            ComposerAccounts.Server(
                account = account,
                agents = SessionTree.listAgents(definitions.map(SessionTree::agentDefinition), emptyList(), teamId = null, me = me),
                // The tab row's own filter (online + coding) runs on these.
                devices = devices.orEmpty().filter { it.pickable },
                teams = crossTeamOrder(teams),
            )
        }.catch { e -> if (isClosedDatabase(db, e)) emit(empty) else throw e }
    }

    private companion object {
        const val PREFS = "exp.composer"
        const val KEY_LAST = "lastAccount"
        const val KEY_ACCOUNT = "exp.composerAccount"
        const val KEY_ORIGIN = "exp.composerOrigin"
        const val KEY_CARRY_ACCOUNT = "exp.composerCarry.account"
        const val KEY_CARRY_TAB = "exp.composerCarry.tab"
        const val KEY_CARRY_TEAMS = "exp.composerCarry.teams"
        const val KEY_CARRY_TEXT = "exp.composerCarry.text"
        const val KEY_CARRY_TITLE = "exp.composerCarry.title"
    }
}

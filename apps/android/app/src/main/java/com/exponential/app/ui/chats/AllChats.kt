package com.exponential.app.ui.chats

import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.hilt.navigation.compose.hiltViewModel
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.domain.Chats
import com.exponential.app.domain.NavBadges
import com.exponential.app.domain.SessionTree
import com.exponential.app.navigation.AccountScope
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.markdown.IssueRefTarget
import java.net.URI
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn

/**
 * #EXP-2782 (Danny: "we dont want any account switchers anywhere. NO ACTIVE
 * TEAM."): what the Chats list, Needs you, the Teams tab and the dock read.
 * [ChatsViewModel] is ONE server's; [AllChats] is every signed-in server's
 * together (one view model per server, merged): a row opens, and an action
 * runs, on the server it came from ([accountOf]).
 */
interface ChatsModel {
    val newDraft: StateFlow<Boolean>
    val chatsBadge: StateFlow<NavBadges.Badge>
    val agents: StateFlow<List<SessionTree.AgentRow>>
    val needsYou: StateFlow<NeedsYouRead>
    val rowBadges: StateFlow<Map<String, NavBadges.Badge>>
    val needsYouEntries: StateFlow<List<NeedsYouEntry>?>
    val issueRefs: StateFlow<List<IssueRefTarget>>
    val members: StateFlow<List<UserEntity>>
    val chatList: StateFlow<Chats.ChatList>
    val agentRows: StateFlow<List<Chats.AgentChatRow>>
    val appRows: StateFlow<List<Chats.AppChatRow>>
    val rootFacts: StateFlow<Map<String, ChatsViewModel.RootFacts>>
    val owned: StateFlow<Set<String>>
    val rowTeams: StateFlow<Map<String, TeamEntity>>
    val failure: StateFlow<FailedAction?>
    val notice: StateFlow<String?>
    val conversations: StateFlow<Map<String, String>>
    val teams: StateFlow<List<TeamEntity>>

    fun ensureAssistant()
    fun setView(view: Chats.ChatListView)
    fun answerCard(input: AnswerInput, thing: String, settled: (Boolean) -> Unit)
    fun clearFailure()
    fun clearNotice()
    fun setRead(rootIds: List<String>, read: Boolean)
    fun setArchived(rootIds: List<String>, archived: Boolean)
    fun deleteChats(rootIds: List<String>)
    fun sendToAgent(agentId: String, text: String)

    /** The server a row's id (a chat root, an agent, an app, a team, a
     *  waiting card's message) lives on; null = the default. */
    fun accountOf(id: String): String? = null
}

/** Every signed-in server's [ChatsViewModel], each under its own account;
 *  [serverNames] = each one's name ([serverLabels]). */
@Composable
fun rememberAllChats(accountIds: List<String>, serverNames: Map<String, String> = emptyMap()): ChatsModel {
    val parts = accountIds.map { id ->
        key(id) {
            var vm: ChatsViewModel? = null
            AccountScope(id) { vm = hiltViewModel<ChatsViewModel>(key = "chats:$id") }
            id to vm!!
        }
    }
    val scope = rememberCoroutineScope()
    return remember(parts, serverNames) { if (parts.size == 1) parts.single().second else AllChats(parts, scope, serverNames) }
}

/**
 * #EXP-2782: each signed-in account's server name for a row: its
 * [ServerAccount.displayName]; where two share it, the host with its port;
 * where two still share it (two people on one server), the email after it.
 */
fun serverLabels(accounts: List<ServerAccount>): Map<String, String> {
    fun authority(a: ServerAccount) = runCatching { URI(a.instanceUrl).authority }.getOrNull() ?: a.instanceUrl
    val byName = accounts.groupBy { it.displayName }
    val first = accounts.associate { a -> a.id to if (byName.getValue(a.displayName).size > 1) authority(a) else a.displayName }
    val byLabel = accounts.groupBy { first.getValue(it.id) }
    return accounts.associate { a ->
        val label = first.getValue(a.id)
        a.id to if (byLabel.getValue(label).size > 1 && !a.userEmail.isNullOrBlank()) "$label (${a.userEmail})" else label
    }
}

/**
 * #EXP-2782 (two servers' Assistant rows looked identical): with two or more
 * servers each pinning an Assistant row, every Assistant row carries its
 * server's name ([Chats.AgentChatRow.server], read in the row's subtitle);
 * with one such server nothing changes. [perServer] = (server name, rows).
 */
fun withAssistantServers(perServer: List<Pair<String?, List<Chats.AgentChatRow>>>): List<Chats.AgentChatRow> {
    val servers = perServer.count { (_, rows) -> rows.any { it.assistant } }
    if (servers < 2) return perServer.flatMap { it.second }
    return perServer.flatMap { (name, rows) -> rows.map { if (it.assistant && name != null) it.copy(server = name) else it } }
}

/** [ChatsModel] over several servers: lists concatenated (the chats by
 *  activity), maps united, badges summed. */
class AllChats(
    private val parts: List<Pair<String, ChatsViewModel>>,
    private val scope: CoroutineScope,
    private val serverNames: Map<String, String> = emptyMap(),
) : ChatsModel {
    private val models = parts.map { it.second }

    private fun <T, R> merged(pick: (ChatsViewModel) -> StateFlow<T>, merge: (List<T>) -> R): StateFlow<R> {
        val flows = models.map(pick)
        @Suppress("UNCHECKED_CAST")
        return combine(flows.map { it as kotlinx.coroutines.flow.Flow<Any?> }) { all -> merge(all.map { it as T }) }
            .stateIn(scope, SharingStarted.WhileSubscribed(5_000), merge(flows.map { it.value }))
    }

    private fun <T> lists(pick: (ChatsViewModel) -> StateFlow<List<T>>): StateFlow<List<T>> = merged(pick) { it.flatten() }

    private fun <K, V> maps(pick: (ChatsViewModel) -> StateFlow<Map<K, V>>): StateFlow<Map<K, V>> =
        merged(pick) { all -> all.fold(emptyMap()) { acc, m -> acc + m } }

    override val newDraft = merged({ it.newDraft }) { all -> all.any { it } }
    override val chatsBadge = merged({ it.chatsBadge }) { NavBadges.sumBadges(it) }
    override val agents = lists { it.agents }
    override val needsYou = merged({ it.needsYou }) { all ->
        NeedsYouRead(
            rows = all.flatMap { it.rows }.sortedByDescending { it.createdAt },
            teamOf = all.fold(emptyMap()) { acc, read -> acc + read.teamOf },
            teams = all.flatMap { it.teams },
            ready = all.all { it.ready },
        )
    }
    override val rowBadges = maps { it.rowBadges }
    override val needsYouEntries = merged({ it.needsYouEntries }) { all ->
        if (all.any { it == null }) null else all.flatMap { it.orEmpty() }.sortedByDescending { it.row.createdAt }
    }
    override val issueRefs = lists { it.issueRefs }
    override val members = lists { it.members }
    override val chatList = merged({ it.chatList }) { all ->
        Chats.ChatList(all.flatMap { it.rows }.sortedByDescending { it.activityAt }, archived = all.sumOf { it.archived })
    }
    override val agentRows = merged({ it.agentRows }) { all ->
        withAssistantServers(all.mapIndexed { i, rows -> serverNames[parts[i].first] to rows })
    }
    override val appRows = lists { it.appRows }
    override val rootFacts = maps { it.rootFacts }
    override val owned = merged<Set<String>, Set<String>>({ it.owned }) { all -> all.fold(emptySet()) { acc, s -> acc + s } }
    override val rowTeams = maps { it.rowTeams }
    override val failure = merged({ it.failure }) { all -> all.firstOrNull { it != null } }
    override val notice = merged({ it.notice }) { all -> all.firstOrNull { it != null } }
    override val conversations = maps { it.conversations }
    override val teams = lists { it.teams }

    /** The part holding [id] (a root, agent, app, team or waiting card). */
    private fun partOf(id: String): ChatsViewModel? = models.firstOrNull { vm ->
        id in vm.rootFacts.value ||
            vm.agents.value.any { it.agentId == id } ||
            vm.appRows.value.any { it.appId == id || it.sessionId == id } ||
            vm.teams.value.any { it.id == id } ||
            vm.needsYou.value.rows.any { it.messageId == id || it.rootId == id || it.sessionId == id }
    }

    override fun accountOf(id: String): String? = partOf(id)?.let { vm -> parts.first { it.second === vm }.first }

    /** [ids] split by the part that holds each (an unknown id stays with the first). */
    private fun byPart(ids: List<String>): Map<ChatsViewModel, List<String>> =
        ids.groupBy { partOf(it) ?: models.first() }

    override fun ensureAssistant() = models.forEach { it.ensureAssistant() }
    override fun setView(view: Chats.ChatListView) = models.forEach { it.setView(view) }
    override fun answerCard(input: AnswerInput, thing: String, settled: (Boolean) -> Unit) =
        (partOf(input.messageId) ?: models.first()).answerCard(input, thing, settled)
    override fun clearFailure() = models.forEach { it.clearFailure() }
    override fun clearNotice() = models.forEach { it.clearNotice() }
    override fun setRead(rootIds: List<String>, read: Boolean) = byPart(rootIds).forEach { (vm, ids) -> vm.setRead(ids, read) }
    override fun setArchived(rootIds: List<String>, archived: Boolean) = byPart(rootIds).forEach { (vm, ids) -> vm.setArchived(ids, archived) }
    override fun deleteChats(rootIds: List<String>) = byPart(rootIds).forEach { (vm, ids) -> vm.deleteChats(ids) }
    override fun sendToAgent(agentId: String, text: String) = (partOf(agentId) ?: models.first()).sendToAgent(agentId, text)
}

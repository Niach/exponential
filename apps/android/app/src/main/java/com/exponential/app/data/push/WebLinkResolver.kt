package com.exponential.app.data.push

import com.exponential.app.data.db.boardIdForSlug
import com.exponential.app.data.db.issueIdForTeamRef
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.domain.AppLink
import com.exponential.app.domain.ChatRowAction
import com.exponential.app.domain.Chats
import com.exponential.app.domain.InboxRoute
import com.exponential.app.domain.IssueMove
import com.exponential.app.domain.PlanPage
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.SettingsDialog
import com.exponential.app.domain.SettingsDialogTables
import com.exponential.app.domain.SettingsNav
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.appLinkTeam
import com.exponential.app.domain.LinkTeam
import com.exponential.app.domain.linkTeamId
import com.exponential.app.domain.isAppsListPath
import java.net.URI
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

/** #EXP-1674: the native screen an in-app link opens. */
sealed interface LinkDestination {
    data class Issue(val id: String) : LinkDestination

    /** A synced session: a root opens its chat (Guide on a `/sessions/` link's
     *  `?view=guide`), a child its session view. */
    data class Conversation(val id: String, val isRoot: Boolean, val sessionPath: Boolean) : LinkDestination
    data class Plan(val sessionId: String, val messageId: String) : LinkDestination
    data class Board(val id: String) : LinkDestination
    data object Chats : LinkDestination
    data class AgentDm(val agentId: String) : LinkDestination
    data object AgentHome : LinkDestination
    data object Inbox : LinkDestination
    data object Devices : LinkDestination
    data class Settings(val teamId: String, val section: String) : LinkDestination
    /** #EXP-1987: Settings › Assistant, the account page (every team). */
    data object AssistantSettings : LinkDestination
    data class TeamHome(val teamId: String) : LinkDestination
    /** A team's settings page. */
    data class TeamSettings(val teamId: String) : LinkDestination

    /** #EXP-2549 (settings-nav.json `dialog.links`): a settings page by its
     *  dialog id ([SettingsDialog.linkTarget]); null [page] = the list. */
    data class SettingsPage(val teamId: String?, val page: String?, val sub: String?, val accountId: String?) : LinkDestination
    data class AppRun(val appId: String) : LinkDestination
    data class AppScreen(val appId: String, val screen: String, val params: Map<String, String>) : LinkDestination

    /** #EXP-1804 (ci-run.json): THE run page of our own CI (`?job=` rides the
     *  uri; #EXP-2742 [job] = a `~/ci/<run>?job=` link's own). */
    data class CiRun(val runId: String, val job: String? = null) : LinkDestination

    /** #EXP-2742 (app-link.json): THE repo page of a synced repository, on
     *  [tab] or a link's [focus] (a PR, a branch, a commit). */
    data class Repo(
        val teamId: String,
        val repositoryId: String,
        val tab: String? = null,
        val focus: com.exponential.app.domain.RepoPage.Focus? = null,
    ) : LinkDestination

    /** #EXP-3001: a team's design systems, and one system's page. */
    data class DesignSystems(val teamId: String) : LinkDestination
    data class DesignSystem(val id: String) : LinkDestination

    /** #EXP-2172 (ci-page.json): THE CI page (`/ci`, no team). */
    data object CiPage : LinkDestination
}

/**
 * #EXP-1674: the facts `linkOpenOutcome` decides on. [destination] on a miss =
 * a screen with its own not-found state (the plan page, an agent's chat, a design system);
 * [accountId] + [teamId] = where the link's team lives for the viewer.
 */
data class LinkResolution(
    val member: Boolean,
    val found: Boolean,
    val webOnly: Boolean,
    val accountId: String? = null,
    val teamId: String? = null,
    val destination: LinkDestination? = null,
)

/**
 * Resolves an in-app link (EXP-92, #EXP-1674) under the signed-in accounts whose
 * instanceUrl host matches it. The row may simply not have synced yet (cold
 * launch / brand-new issue), so a miss polls the DB briefly while sync runs
 * ([SyncManager] has no awaitable hook) before it counts as missing.
 */
@Singleton
class WebLinkResolver @Inject constructor(
    private val auth: AuthRepository,
    private val dbHolder: DatabaseHolder,
    // #EXP-2744: a link to a child session not synced yet loads it by id.
    private val sessionRows: com.exponential.app.data.electric.SessionRows,
) {
    /**
     * Teams and team-scoped rows are member-only shapes, so "not a member" =
     * no such team among the host's synced teams. It waits only while no team
     * has synced at all. A link no team governs (a path off the team tree) or
     * on an instance with no signed-in account here can only open on the web.
     */
    suspend fun resolveLink(link: AppLink, host: String): LinkResolution {
        val browserOnly = LinkResolution(member = true, found = true, webOnly = true)
        // #EXP-2172: the CI page spans every team: any account on the host opens it.
        if (link is AppLink.App && com.exponential.app.domain.isCiPagePath(link.path)) {
            val account = accountsOn(host).firstOrNull() ?: return browserOnly
            return LinkResolution(true, found = true, webOnly = false, accountId = account.id, destination = LinkDestination.CiPage)
        }
        // #EXP-2549: `/settings[/<id>]` and `/devices/<id>/settings` (no team
        // in the path) open the settings layer in the first team.
        if (link is AppLink.App && appLinkTeam(link) == null && SettingsDialog.linkTarget(link.path, isOwner = false, currentTeam = null) != null) {
            val account = accountsOn(host).firstOrNull() ?: return browserOnly
            val db = runCatching { dbHolder.database(account.id) }.getOrNull() ?: return browserOnly
            val team = runCatching { com.exponential.app.data.crossTeamOrder(db.teamDao().observeAll().first()).firstOrNull() }.getOrNull()
            val destination = runCatching { settingsDestination(db, team?.id, team?.slug, link.path, account.userId, account.id) }.getOrNull()
                ?: return browserOnly
            if (destination is LinkDestination.SettingsPage && destination.page in SettingsDialogTables.PHONE_WEB_ONLY) return browserOnly
            return LinkResolution(true, found = true, webOnly = false, accountId = account.id, teamId = team?.id, destination = destination)
        }
        val slug = appLinkTeam(link) ?: return browserOnly
        val accounts = accountsOn(host)
        if (accounts.isEmpty()) return browserOnly

        var memberAccountId: String? = null
        var memberTeamId: String? = null
        for (attempt in 0 until POLL_ATTEMPTS) {
            var teamsSynced = false
            for (account in accounts) {
                val db = runCatching { dbHolder.database(account.id) }.getOrNull() ?: continue
                val teams = runCatching { db.teamDao().observeAll().first() }.getOrNull().orEmpty()
                if (teams.isNotEmpty()) teamsSynced = true
                // #EXP-2516: a renamed team's old slug still names it.
                val team = linkTeamId(slug, teams.map { LinkTeam(it.id, it.slug, it.previousSlugs) })
                    ?.let { id -> teams.first { it.id == id } }
                if (team == null) {
                    movedIssue(db, link, null)?.let { (issueId, teamId) ->
                        return LinkResolution(true, found = true, webOnly = false, accountId = account.id, teamId = teamId, destination = LinkDestination.Issue(issueId))
                    }
                    continue
                }
                if (memberTeamId == null) {
                    memberAccountId = account.id
                    memberTeamId = team.id
                }
                if (runCatching { isWebOnly(link, db, team.id, account.userId) }.getOrDefault(true)) {
                    return LinkResolution(true, found = true, webOnly = true, accountId = account.id, teamId = team.id)
                }
                // #EXP-2282: a session or plan link lands in the session's own synced team.
                runCatching { sessionLinkTarget(db, team.id, link, account.userId) }.getOrNull()?.let { (teamId, destination) ->
                    return LinkResolution(true, found = true, webOnly = false, accountId = account.id, teamId = teamId, destination = destination)
                }
                val destination = runCatching { linkDestination(db, team.id, link, account.userId, account.id) }.getOrNull()
                    ?: movedIssue(db, link, team.id)?.let { (issueId, _) -> LinkDestination.Issue(issueId) }
                if (destination != null) {
                    return LinkResolution(true, found = true, webOnly = false, accountId = account.id, teamId = team.id, destination = destination)
                }
            }
            if (memberTeamId == null && teamsSynced) break
            if (attempt < POLL_ATTEMPTS - 1) delay(POLL_INTERVAL_MS)
        }
        if (memberTeamId == null) return LinkResolution(member = false, found = false, webOnly = false)
        val notFoundScreen = when (link) {
            is AppLink.Plan -> LinkDestination.Plan(link.sessionId, link.messageId)
            is AppLink.Agent -> LinkDestination.AgentDm(link.agentId)
            is AppLink.DesignSystem -> LinkDestination.DesignSystem(link.designSystemId)
            else -> null
        }
        return LinkResolution(true, found = false, webOnly = false, accountId = memberAccountId, teamId = memberTeamId, destination = notFoundScreen)
    }

    /** #EXP-2270 (issue-move.json OLD LINKS): the synced issue a move retired
     *  the link's identifier for, with its team today. [teamId] = the link's
     *  team, null when this account is not in it. */
    private suspend fun movedIssue(
        db: com.exponential.app.data.db.ExponentialDatabase,
        link: AppLink,
        teamId: String?,
    ): Pair<String, String?>? = runCatching {
        val (slug, identifier) = when (link) {
            is AppLink.Issue -> link.teamSlug to link.identifier
            is AppLink.IssueRef -> link.teamSlug to link.identifier
            else -> return@runCatching null
        }
        val moves = db.issueEventDao().boardMoves()
        val id = IssueMove.movedIssueId(slug, teamId, identifier, moves) ?: return@runCatching null
        id to moves.firstOrNull { it.issueId == id }?.teamId
    }.getOrNull()

    /** A page this client has no screen for: any `app` path but the apps list,
     *  a settings section with no phone page. */
    private suspend fun isWebOnly(
        link: AppLink,
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String,
        userId: String?,
    ): Boolean = when (link) {
        // #EXP-2549: a settings path deeper than AppLink parses (a sub-page)
        // resolves through the dialog's links like every settings link.
        is AppLink.App -> when (val target = settingsTarget(link.path, db, teamId, userId)) {
            null -> !isAppsListPath(link.path) && com.exponential.app.domain.CiRun.parsePath(link.path) == null
            else -> target.page in SettingsDialogTables.PHONE_WEB_ONLY
        }
        // #EXP-2549: only the dialog's web-only pages (Issues, Statuses,
        // Widget, Storage, Import) have no page here.
        is AppLink.Settings -> link.section != SettingsNav.DEVICES &&
            settingsTarget(settingsPath(link), db, teamId, userId)?.page in SettingsDialogTables.PHONE_WEB_ONLY
        else -> false
    }

    private fun settingsPath(link: AppLink.Settings): String =
        "/t/${link.teamSlug}/settings" + if (link.section.isEmpty()) "" else "/${link.section}"

    private suspend fun settingsTarget(
        path: String,
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String?,
        userId: String?,
    ): SettingsDialog.Target? {
        if (SettingsDialog.linkTarget(path, isOwner = false, currentTeam = null) == null) return null
        val owner = teamId != null && isOwner(db, teamId, userId)
        return SettingsDialog.linkTarget(path, isOwner = owner, currentTeam = null)
    }

    /** #EXP-2549 (`linkCases`): a settings path → the page the settings
     *  layer opens on (null page = the list with [teamId] switched in). */
    private suspend fun settingsDestination(
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String?,
        teamSlug: String?,
        path: String,
        userId: String?,
        accountId: String?,
    ): LinkDestination? {
        val target = settingsTarget(path, db, teamId, userId) ?: return null
        if (target.page == null && teamId != null) return LinkDestination.TeamSettings(teamId)
        return LinkDestination.SettingsPage(teamId, target.page, target.sub, accountId)
    }

    private suspend fun isOwner(db: com.exponential.app.data.db.ExponentialDatabase, teamId: String, userId: String?): Boolean =
        db.teamMemberDao().observeByTeam(teamId).first().any {
            it.userId == userId && it.role == com.exponential.app.domain.DomainContract.teamRoleOwner
        }

    /** The screen of [link] on one account's DB; null = the row is not there. */
    private suspend fun linkDestination(
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String,
        link: AppLink,
        userId: String?,
        accountId: String? = null,
    ): LinkDestination? = when (link) {
        // #EXP-2767: a previous prefix or board slug still names its issue / board.
        is AppLink.Issue -> db.issueIdForTeamRef(teamId, link.identifier)?.let { LinkDestination.Issue(it) }
        is AppLink.IssueRef -> db.issueIdForTeamRef(teamId, link.identifier)?.let { LinkDestination.Issue(it) }
        is AppLink.Board -> db.boardIdForSlug(teamId, link.boardSlug)?.let { LinkDestination.Board(it) }
        is AppLink.Session -> {
            loadSession(accountId, link.sessionId)
            conversation(db, teamId, link.sessionId, sessionPath = true)
        }
        // #EXP-1662: a plan is a tab of its session's root.
        is AppLink.Plan -> {
            loadSession(accountId, link.sessionId)
            (db.sessionDao().findIdByTeamRef(teamId, link.sessionId) ?: unsyncedTeamSession(db, link.sessionId))?.let { id ->
                val root = db.sessionDao().getById(id)?.rootId?.takeIf { it.isNotEmpty() } ?: id
                LinkDestination.Plan(root, link.messageId)
            }
        }
        is AppLink.Chats -> LinkDestination.Chats
        is AppLink.Agent -> db.agentDefinitionDao().observeById(link.agentId).first()
            // #EXP-1987: the viewer's own Assistant opens from any team.
            ?.takeIf { it.teamId == teamId || (it.ownerId == userId && !isSyncedTeam(db, it.teamId)) }
            ?.let { LinkDestination.AgentDm(it.id) }
        is AppLink.AgentHome -> LinkDestination.AgentHome
        is AppLink.Inbox -> LinkDestination.Inbox
        is AppLink.Devices -> LinkDestination.Devices
        // #EXP-2549 (settings-nav.json `dialog.links`): every settings link
        // opens the settings layer on its page (an alias renamed, a page the
        // viewer may not see = its group's first visible one).
        is AppLink.Settings -> when (link.section) {
            SettingsNav.DEVICES -> LinkDestination.Devices
            else -> settingsDestination(db, teamId, link.teamSlug, settingsPath(link), userId, accountId)
        }
        is AppLink.AppHome -> appIdBySlug(db, teamId, link.appSlug)?.let { LinkDestination.AppRun(it) }
        is AppLink.AppScreen -> appIdBySlug(db, teamId, link.appSlug)?.let { LinkDestination.AppScreen(it, link.screen, link.params) }
        // #EXP-2742: the in-app repo page, never GitHub. A PR link names its
        // repository by pullLinkRepo (#EXP-2738), the rest by repoLinkRepo.
        is AppLink.Repo -> repoDestination(db, teamId, link.teamSlug, link.repo, byFullName = false, tab = link.tab, focus = null)
        is AppLink.Pull -> repoDestination(db, teamId, link.teamSlug, link.repo, byFullName = true, tab = null, focus = com.exponential.app.domain.RepoPage.Focus.Pull(link.number))
        is AppLink.Branch -> repoDestination(db, teamId, link.teamSlug, link.repo, byFullName = false, tab = null, focus = com.exponential.app.domain.RepoPage.Focus.Branch(link.ref))
        is AppLink.Commit -> repoDestination(db, teamId, link.teamSlug, link.repo, byFullName = false, tab = null, focus = com.exponential.app.domain.RepoPage.Focus.Commit(link.sha))
        is AppLink.DesignSystems -> LinkDestination.DesignSystems(teamId)
        is AppLink.DesignSystem -> db.designSystemDao().observeById(link.designSystemId).first()
            ?.takeIf { it.teamId == teamId }?.let { LinkDestination.DesignSystem(it.id) }
        // #EXP-1804 (ci-run.json): THE run page, the job selected.
        is AppLink.CiRun -> db.ciRunDao().getById(link.runId)?.takeIf { it.teamId == teamId }?.let { LinkDestination.CiRun(it.id, link.jobId) }
        // #EXP-2549: a settings sub-page path (`/t/<team>/settings/<id>/<sub>`).
        is AppLink.App -> if (settingsTarget(link.path, db, teamId, userId) != null) {
            settingsDestination(db, teamId, appLinkTeam(link), link.path, userId, accountId)
        } else when (val ci = com.exponential.app.domain.CiRun.parsePath(link.path)) {
            // The team's apps stand in its list.
            null -> LinkDestination.TeamHome(teamId)
            else -> db.ciRunDao().getById(ci.second)?.takeIf { it.teamId == teamId }?.let { LinkDestination.CiRun(it.id) }
        }
        is AppLink.External, AppLink.Ignore -> null
    }

    /** #EXP-2742: the repo page of the team's synced repository [name] names. */
    private suspend fun repoDestination(
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String,
        teamSlug: String,
        name: String,
        byFullName: Boolean,
        tab: String?,
        focus: com.exponential.app.domain.RepoPage.Focus?,
    ): LinkDestination? {
        val repos = db.repositoryDao().observeByTeam(teamId).first().map {
            com.exponential.app.domain.RepoPage.LinkRepo(it.slug, it.fullName, it.provider, it.id)
        }
        val repo = if (byFullName) {
            com.exponential.app.domain.RepoPage.pullLinkRepo(repos, teamSlug, name)
        } else {
            com.exponential.app.domain.RepoPage.repoLinkRepo(repos, teamSlug, name)
        }
        return repo?.id?.let { LinkDestination.Repo(teamId, it, tab, focus) }
    }

    /** #EXP-2282 (app-link.json `sessionTeamCases`): a session or plan link's
     *  landing team + screen; null = not a session link, or not found. */
    private suspend fun sessionLinkTarget(
        db: com.exponential.app.data.db.ExponentialDatabase,
        linkTeamId: String,
        link: AppLink,
        userId: String?,
    ): Pair<String, LinkDestination>? {
        val sessionId = when (link) {
            is AppLink.Session -> link.sessionId
            is AppLink.Plan -> link.sessionId
            else -> return null
        }
        val row = db.sessionDao().getById(sessionId) ?: return null
        val synced = db.teamDao().observeAll().first().map { it.id }
        val mine = !userId.isNullOrEmpty() && row.userId == userId
        val teamId = com.exponential.app.domain.sessionLinkTeam(linkTeamId, com.exponential.app.domain.SessionLinkRow(row.teamId.ifEmpty { null }, mine), synced) ?: return null
        val destination = when (link) {
            is AppLink.Plan -> LinkDestination.Plan(row.rootId.ifEmpty { row.id }, link.messageId)
            else -> LinkDestination.Conversation(row.id, row.isRoot, true)
        }
        return teamId to destination
    }

    private suspend fun conversation(
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String,
        sessionId: String,
        sessionPath: Boolean,
    ): LinkDestination? {
        val id = db.sessionDao().findIdByTeamRef(teamId, sessionId) ?: unsyncedTeamSession(db, sessionId) ?: return null
        return LinkDestination.Conversation(id, db.sessionDao().getById(id)?.isRoot ?: true, sessionPath)
    }

    /** #EXP-1987 (agent-settings.json `assistant`): a synced session whose
     *  team is none of the synced teams (the Assistant's chat in the member's
     *  personal team) opens by id from whichever team the link names. */
    private suspend fun unsyncedTeamSession(
        db: com.exponential.app.data.db.ExponentialDatabase,
        sessionId: String,
    ): String? {
        val session = db.sessionDao().getById(sessionId) ?: return null
        return session.id.takeIf { !isSyncedTeam(db, session.teamId) }
    }

    private suspend fun isSyncedTeam(db: com.exponential.app.data.db.ExponentialDatabase, teamId: String?): Boolean =
        !teamId.isNullOrEmpty() && db.teamDao().observeById(teamId).first() != null

    private suspend fun appIdBySlug(
        db: com.exponential.app.data.db.ExponentialDatabase,
        teamId: String,
        slug: String,
    ): String? = db.appDao().observeByTeam(teamId).first().firstOrNull { it.slug == slug }?.id

    /**
     * #EXP-1456 (fixtures/inbox-route.json `sessionCases`, the S-3 rule):
     * where the synced session [sessionId] opens for the signed-in viewer —
     * the agent's channel for my own agent conversation root, the chat for
     * a chat's root or child, else the session itself. A child resolves
     * its agent + owner through its root. Null when the row is not synced
     * (yet): the caller opens the session route's not-found state.
     */
    suspend fun sessionTarget(sessionId: String, account: String? = null): InboxRoute.SessionTarget? = activeDb(account) { db ->
        loadSession(account, sessionId)
        val session = db.sessionDao().getById(sessionId) ?: return@activeDb null
        val rootId = session.rootId.takeIf { it.isNotEmpty() } ?: session.id
        val root = if (rootId == session.id) session else db.sessionDao().getById(rootId)
        val agentId = root?.agentId ?: session.agentId
        InboxRoute.sessionTarget(
            id = session.id,
            rootId = rootId,
            agentId = agentId,
            userId = root?.userId ?: session.userId,
            viewerId = viewerOn(account),
            // #EXP-1990: a team agent's group chat opens its page for every member.
            groupChat = !agentId.isNullOrEmpty() && db.agentDefinitionDao().getById(agentId)?.groupChatId == rootId,
        )
    }

    /** #EXP-1662 (plan-page.json WAYS IN): the chat whose plan tab holds
     *  the plans of [sessionId] (its root); null = not synced (yet). */
    suspend fun planChat(sessionId: String, account: String? = null): String? = activeDb(account) { db ->
        loadSession(account, sessionId)
        db.sessionDao().getById(sessionId)?.let { session -> session.rootId.takeIf { it.isNotEmpty() } ?: session.id }
    }

    /** #EXP-1493 (plan-page.json WAYS IN): the session's own waiting plan
     *  message ([PlanPage.planPageFor]) an inbox row / push opens its chat's
     *  plan tab on; null = none (the session's own route). */
    suspend fun planPageTarget(sessionId: String, account: String? = null): String? = activeDb(account) { db ->
        val messages = db.messageDao().observeCardsBySession(sessionId).first().mapNotNull { row ->
            val message = SessionTree.message(row, sessionId)
            if (message.card?.get("kind")?.toString() != "\"plan\"") return@mapNotNull null
            PlanPage.Message(
                id = message.id,
                sessionId = sessionId,
                authorSessionId = message.authorSessionId,
                createdAt = WireTimestamps.parseEpochMs(message.createdAt) ?: 0L,
                card = message.card,
            )
        }
        PlanPage.planPageFor(sessionId, messages)
    }

    /** waiting-cards.json DEEP LINKS: the session's own NEWEST waiting card
     *  ([ChatRowAction.sessionWaitingCard] over ALL its synced card rows, never
     *  the chat's newest-200 window, + its digest's `waits`: the messages
     *  sync on demand, the digest always) an inbox row lands on; null = none. */
    suspend fun waitingCard(sessionId: String, account: String? = null): String? = activeDb(account) { db ->
        val messages = db.messageDao().observeCardsBySession(sessionId).first().map { SessionTree.message(it, sessionId) }
        val digest = db.sessionDao().getById(sessionId)?.digest
        ChatRowAction.sessionWaitingCard(sessionId, messages + Chats.digestMessages(sessionId, Chats.parseDigest(digest)))
    }

    /** #EXP-2744: [sessionId]'s row, loaded by id when it is not synced
     *  (only the roots and the live children sync up front). */
    private suspend fun loadSession(accountId: String?, sessionId: String) {
        val account = accountId ?: auth.defaultAccountId.value ?: return
        runCatching { sessionRows.ensure(account, sessionId) }
    }

    /** #EXP-2782: the viewer's user id on [account]'s server (null = the default's). */
    private fun viewerOn(account: String?): String? =
        if (account == null) auth.userId.value else auth.accounts.value.firstOrNull { it.id == account }?.userId

    private suspend fun <T> activeDb(
        account: String?,
        block: suspend (com.exponential.app.data.db.ExponentialDatabase) -> T?,
    ): T? {
        val accountId = account ?: auth.defaultAccountId.value ?: return null
        return runCatching { block(dbHolder.database(accountId)) }.getOrNull()
    }

    /** Signed-in accounts on the link's instance: the default account first,
     *  then most recently used (several accounts can share a host). */
    private fun accountsOn(host: String): List<com.exponential.app.data.auth.ServerAccount> {
        val activeId = auth.defaultAccountId.value
        return auth.accounts.value
            .filter { it.token != null && instanceHost(it.instanceUrl) == host }
            .sortedWith(
                compareByDescending<com.exponential.app.data.auth.ServerAccount> { it.id == activeId }
                    .thenByDescending { it.lastUsedAt }
            )
    }

    private fun instanceHost(instanceUrl: String): String? =
        runCatching { URI(instanceUrl.trim()).host }.getOrNull()

    private companion object {
        // ~10s total: enough for the post-launch sync to land a fresh issue
        // without holding an unresolvable link hostage forever.
        const val POLL_ATTEMPTS = 20
        const val POLL_INTERVAL_MS = 500L
    }
}

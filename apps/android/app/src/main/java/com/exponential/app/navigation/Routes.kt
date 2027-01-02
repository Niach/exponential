package com.exponential.app.navigation

import com.exponential.app.domain.NeedsYou

/**
 * EXP-1291: the route strings every screen lane navigates by.
 *
 * - the composer page = a pushed page (New › Chat);
 *   its seeds ride `agentRoute(seed)` (`domain/AgentComposerSeed.kt`).
 * - [CHATS] = the Chats tab (it replaced Reviews).
 * - [chat] = ONE conversation screen for a chat root OR an agent root.
 * - [session] = the raw session view (the live transcript; was `steer/{id}`).
 * - [AGENTS_SETTINGS] / [agentSettings] / [AGENT_NEW] = Settings → Agents.
 */
object Routes {
    const val CHATS = MainTabs.CHATS

    /** #EXP-2277 (team-setup.json): the full-screen New team / Join a team
     *  flow; [from] = the team the person came from (copy-from). */
    const val TEAM_SETUP = "team-setup"
    fun teamSetup(entry: com.exponential.app.domain.TeamSetup.Entry, from: String? = null): String =
        "$TEAM_SETUP/${entry.wire}" + (from?.let { "?from=$it" } ?: "")

    /** #EXP-1388: the Chats tab's Archived page (pushed from its entry row). */
    const val CHATS_ARCHIVED = "chats-archived"

    /** #FEED-191 (needs-you.json): THE list, pushed from the Chats list's first
     *  row; `card` (`deepLink`) = the card a home widget's row scrolls to. */
    const val CHATS_NEEDS_YOU_PATTERN = "chats-needs-you?${NeedsYou.DEEP_LINK}={${NeedsYou.DEEP_LINK}}"
    fun chatsNeedsYou(card: String? = null): String =
        if (card == null) "chats-needs-you" else "chats-needs-you?${NeedsYou.DEEP_LINK}=$card"

    /** `tab` = the tab THE session screen opens on (#EXP-1732
     *  session-screen.json: `chat` · `issues` · `sessions` · `results`; legacy
     *  values `guide` / `plan` / ... map through `legacyTabs`); absent = Chat.
     *  `plan` = the plan card opened as the pushed item (#EXP-1662). `card` =
     *  the waiting card the Conversation centres (#FEED-191 needs-you.json). */
    const val CHAT_PATTERN = "chat/{sessionId}?tab={tab}&plan={plan}&card={card}"

    /** EXP-1635 (share-targets.json): STEP 1 of a share; New issue pushes [SHARE_COMPOSE]. */
    const val SHARE_TO = "share-to"
    const val SHARE_COMPOSE = "share-compose"

    const val CHAT_TAB_GUIDE = "guide"
    const val CHAT_TAB_PLAN = "plan"
    const val CHAT_TAB_RESULTS = "results"
    fun chat(rootSessionId: String, tab: String? = null): String =
        if (tab == null) "chat/$rootSessionId" else "chat/$rootSessionId?tab=$tab"

    const val SESSION_PATTERN = "session/{sessionId}"
    fun session(sessionId: String): String = "session/$sessionId"

    /** #EXP-1662 (plan-page.json WAYS IN): the chat [rootSessionId] open on
     *  its plan tab, on the plan card [messageId]. */
    fun chatPlan(rootSessionId: String, messageId: String): String =
        "chat/$rootSessionId?tab=$CHAT_TAB_PLAN&plan=$messageId"

    /** #FEED-191 (needs-you.json): the chat [rootSessionId] on its
     *  Conversation, centred on the waiting card [messageId]. */
    fun chatCard(rootSessionId: String, messageId: String): String =
        "chat/$rootSessionId?card=$messageId"

    /** #FEED-191 (needs-you.json): where a Needs you card's corner button
     *  opens, by `opens`. */
    fun needsYou(row: NeedsYou.Row): String = when (row.opens) {
        NeedsYou.Opens.Plan -> chatPlan(row.rootId, row.messageId)
        NeedsYou.Opens.Card -> chatCard(row.rootId, row.messageId)
    }

    const val BOARD_PATTERN = "board/{boardId}"
    fun board(boardId: String): String = "board/$boardId"

    /** #EXP-2109 (settings-nav.json `phone.team`): a team's settings page (its
     *  `…` menu), and #EXP-1381 ONE category's own page, `section` = a
     *  `SettingsNav` row id. */
    const val TEAM_SETTINGS_ROOT_PATTERN = "team/{teamId}/settings"
    fun teamSettingsRoot(teamId: String): String = "team/$teamId/settings"
    const val TEAM_SETTINGS_PATTERN = "team/{teamId}/settings/{section}"
    fun teamSettings(teamId: String, section: String): String = "team/$teamId/settings/$section"
    /** #EXP-2767: one board's settings page (Team › Boards › <board>). */
    const val TEAM_BOARD_SETTINGS_PATTERN = "team/{teamId}/settings/{section}/{boardId}"
    fun teamBoardSettings(teamId: String, boardId: String): String = "team/$teamId/settings/boards/$boardId"

    /** Devices, a Settings row; #EXP-1534: `device` = the `devices` row id
     *  whose settings sheet opens on top (an `agent_signed_out` row names it). */
    const val DEVICES_PATTERN = "devices?device={device}"
    const val DEVICES = "devices"
    fun deviceSettings(deviceRowId: String): String = "devices?device=$deviceRowId"

    /** #EXP-2549 (settings-nav.json `dialog.devices`): one of the viewer's
     *  own devices' settings as a page of the settings list. */
    const val DEVICE_SETTINGS_PAGE_PATTERN = "device/{deviceId}/settings"
    fun deviceSettingsPage(deviceId: String): String = "device/$deviceId/settings"

    /**
     * #EXP-2549: the route of a settings dialog page on phones
     * (`SettingsDialog` ids; `device:<id>` = an own device's page, a team page
     * = its team's category page, [sub] = a page's own sub-page). Null =
     * the list itself (`account` opens the active server's page).
     */
    fun settingsPage(page: String, teamId: String?, accountId: String?, sub: String? = null): String? {
        com.exponential.app.domain.SettingsDialog.devicePageDevice(page)?.let { return deviceSettingsPage(it) }
        return when (page) {
            "account" -> accountId?.let { "server/$it" }
            "assistant" -> ASSISTANT_SETTINGS
            "model-jobs" -> MODEL_JOBS_SETTINGS
            "notifications" -> NOTIFICATION_SETTINGS
            "security" -> SECURITY
            "about" -> ABOUT
            else -> {
                if (teamId == null) return null
                val section = if (page == "all-boards") "boards" else page
                when {
                    sub == null -> teamSettings(teamId, section)
                    section == "prompts" -> if (sub == "new") promptNew(teamId) else promptSettings(sub)
                    section == "agents" -> if (sub == "new") agentNew(teamId) else agentSettings(sub)
                    section == "skills" && sub != "new" -> skillSettings(sub)
                    section == "mcp" && sub == "activity" -> mcpActivity(teamId)
                    else -> teamSettings(teamId, section)
                }
            }
        }
    }

    /**
     * #EXP-2549 OPENING (phones): the page the Settings entry (More ›
     * Settings) pushes over the list — the page last open in this app run
     * ([com.exponential.app.domain.SettingsDialog.PageMemory]); null = the
     * list alone (the first open in a run).
     */
    fun settingsEntry(
        accountId: String?,
        memory: com.exponential.app.domain.SettingsDialog.PageMemory = com.exponential.app.domain.SettingsDialog.lastPage,
    ): String? = memory.entryPage()?.let { last -> settingsPage(last.page, last.teamId, accountId) }

    const val SERVER_PATTERN = "server/{accountId}"
    const val SERVER_VOICE_PATTERN = "server/{accountId}/voice"
    const val ABOUT = "about"
    const val SECURITY = "settings/security"
    const val SYNC_DIAGNOSTICS = "sync-diagnostics"
    const val LICENSES = "third-party-licenses"

    /** #EXP-1815: Settings › Notifications (notification-delivery.json SETTINGS). */
    const val MODEL_JOBS_SETTINGS = "settings/model-jobs"
    const val NOTIFICATION_SETTINGS = "settings/notifications"

    /** #VAPP-185: Settings › MCP › Activity (settings-mcp.json `activityPage`). */
    const val MCP_ACTIVITY_PATTERN = "team/{teamId}/mcp-activity"
    fun mcpActivity(teamId: String): String = "team/$teamId/mcp-activity"

    /** #EXP-1987 (settings-nav.json): Settings › Assistant, the ACCOUNT page
     *  (Personal, after Account): the viewer's ONE Assistant whichever team
     *  is current; `~/settings/assistant` opens it. */
    const val ASSISTANT_SETTINGS = "settings/assistant"
    // NEW-2: an agent = a definition row (`agents.id`).
    const val AGENT_SETTINGS_PATTERN = "settings/agent/{agentId}"
    fun agentSettings(agentId: String): String = "settings/agent/$agentId"
    const val AGENT_NEW_PATTERN = "team/{teamId}/agent-new"
    fun agentNew(teamId: String): String = "team/$teamId/agent-new"

    /** NEW-7: an agent's conversation = the CALLER's DM with it (the root
     *  session with that `agent_id` and `user_id` = me); none yet = the same
     *  screen empty, whose composer creates it. */
    const val AGENT_DM_PATTERN = "agent-dm/{agentId}?open={open}"
    fun agentDm(agentId: String, open: String? = null): String =
        if (open == null) "agent-dm/$agentId" else "agent-dm/$agentId?open=$open"

    /** #FEED-239: an agent row's `…` › Agent settings = that agent's chat
     *  with its settings item open (never the Settings screen). */
    fun agentChatSettings(agentId: String, rootSessionId: String?): String =
        if (rootSessionId != null) chat(rootSessionId, "settings") else agentDm(agentId, "settings")

    /** #EXP-2295: an agent row's `…` › Session details = that agent's chat
     *  with its session details page open. */
    fun agentChatDetails(agentId: String, rootSessionId: String?): String =
        if (rootSessionId != null) chat(rootSessionId, "details") else agentDm(agentId, "details")

    /** NEW-7: Settings → Prompts (prompts replaced actions). */
    const val PROMPT_SETTINGS_PATTERN = "settings/prompt/{promptId}"
    fun promptSettings(promptId: String): String = "settings/prompt/$promptId"
    const val PROMPT_NEW_PATTERN = "team/{teamId}/prompt-new"
    fun promptNew(teamId: String): String = "team/$teamId/prompt-new"
    /** #EXP-1661: one skill's read-only page (Settings › Skills). */
    const val SKILL_SETTINGS_PATTERN = "settings/skill/{skillId}"
    fun skillSettings(skillId: String): String = "settings/skill/$skillId"
    /** #EXP-2329, #EXP-3001 (design-system-pages.json): a team's design
     *  systems (THE LIST), one system's SPECIMEN PAGE and its EDITOR (`tab` =
     *  editorTab): pushed pages of their own, like a repository's. */
    const val DESIGN_SYSTEMS_PATTERN = "team/{teamId}/design-systems"
    fun designSystems(teamId: String): String = "team/$teamId/design-systems"
    const val DESIGN_SYSTEM_PATTERN = "design-system/{designSystemId}"
    fun designSystem(designSystemId: String): String = "design-system/$designSystemId"
    const val DESIGN_SYSTEM_EDITOR_PATTERN = "design-system-editor/{designSystemId}?tab={tab}"
    fun designSystemEditor(designSystemId: String, tab: String? = null): String =
        "design-system-editor/$designSystemId" + (tab?.let { "?tab=$it" } ?: "")
    /** #EXP-1616 (repo-page.json): one repository's page; `tab` = repoTab. */
    /** #EXP-2742: `pr` / `ref` / `sha` = a link's focus (a PR on Pull
     *  requests, Code at a branch, Commits from a commit). */
    const val REPO_PATTERN = "team/{teamId}/repo/{repositoryId}?tab={tab}&pr={pr}&ref={ref}&sha={sha}"

    /** #EXP-2171 (repo-page.json NEW › REPOSITORY): New › Repository (owners). */
    const val NEW_REPOSITORY_PATTERN = "team/{teamId}/new-repository"
    fun newRepository(teamId: String): String = "team/$teamId/new-repository"
    fun repo(teamId: String, repositoryId: String, tab: String? = null, focus: com.exponential.app.domain.RepoPage.Focus? = null): String {
        val query = buildList {
            tab?.let { add("tab=${android.net.Uri.encode(it)}") }
            when (focus) {
                is com.exponential.app.domain.RepoPage.Focus.Pull -> add("pr=${focus.number}")
                is com.exponential.app.domain.RepoPage.Focus.Branch -> add("ref=${android.net.Uri.encode(focus.ref)}")
                is com.exponential.app.domain.RepoPage.Focus.Commit -> add("sha=${android.net.Uri.encode(focus.sha)}")
                null -> Unit
            }
        }
        return "team/$teamId/repo/$repositoryId" + if (query.isEmpty()) "" else query.joinToString("&", prefix = "?")
    }

    /** VAPP-110: one app's EDITOR (VAPP-242: only from a `…` › Edit app). */
    /** VAPP-218: `tab` = the editor tab to open on, `screen` + `params` are
     *  kept for the preview's screen request. */
    const val APP_PATTERN = "app/{appId}?tab={tab}&screen={screen}&params={params}"
    val APP_ARGS = listOf("tab", "screen", "params")
    fun app(appId: String): String = "app/$appId"
    fun appSettings(appId: String): String = "app/$appId?tab=${com.exponential.app.domain.Apps.EditorTabs.SETTINGS}"

    /** VAPP-242 (apps.json THE RUN VIEW): an app as a member uses it, its
     *  PUBLISHED package; `screen` + `params` (a JSON object of strings) =
     *  the screen it opens on (an `appScreen` link). */
    const val APP_RUN_PATTERN = "app-run/{appId}?screen={screen}&params={params}"
    val APP_RUN_ARGS = listOf("screen", "params")
    fun appRun(appId: String): String = "app-run/$appId"
    /** #VAPP-356: the app on its screen, else on its home. */
    fun appTarget(app: com.exponential.app.domain.InboxRoute.AppTarget): String =
        app.screen?.let { appScreen(app.appId, it, app.params) } ?: appRun(app.appId)
    fun appScreen(appId: String, screen: String, params: Map<String, String>): String {
        val json = kotlinx.serialization.json.JsonObject(params.mapValues { kotlinx.serialization.json.JsonPrimitive(it.value) }).toString()
        return "app-run/$appId?screen=${com.exponential.app.domain.encodeRouteValue(screen)}&params=${com.exponential.app.domain.encodeRouteValue(json)}"
    }

    /** #EXP-2172 (ci-page.json, view `ci`): THE CI page, one destination
     *  across every member team (web `/ci`); the phones' More menu opens it. */
    const val CI = "ci"

    /** #EXP-1804 (ci-run.json): THE run page of our own CI; `job` = the job
     *  it opens on (absent = the rule's pick, `CiRun.defaultJob`). */
    const val CI_RUN_PATTERN = "ci-run/{runId}?job={job}"

    /** #EXP-2583 (board-flow.json): a board's Flow page. */
    const val BOARD_FLOW_PATTERN = "board-flow/{boardId}"
    fun boardFlow(boardId: String): String = "board-flow/$boardId"
    fun ciRun(runId: String, job: String? = null): String =
        if (job.isNullOrEmpty()) "ci-run/$runId" else "ci-run/$runId?job=${com.exponential.app.domain.encodeRouteValue(job)}"
}

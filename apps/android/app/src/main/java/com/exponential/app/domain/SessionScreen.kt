package com.exponential.app.domain

/**
 * #EXP-1732: THE session screen ×4 (a chat, an agent's or the Assistant's
 * conversation, an app's editor session): the header tabs per kind, the
 * `…` menu (#FEED-239: no gear), and the wide-screen beside rule.
 * `fixtures/session-screen.json` (its `$comment` is the spec;
 * `SessionScreenTest` replays `cases`, `menuCases`, `kindCases` and
 * `subtitleCases` whole); mirrors: TS `src/session-screen.ts`, desktop
 * `domain::session_screen`, iOS ExpCore `SessionScreen.swift`.
 *
 * Phones are always NARROW: the layout is `chat`, `tab` (the tab's body
 * replaces the chat) or `item` (a pushed page over the tab).
 */
object SessionScreen {

    object Copy {
        /** The tab labels, `copy.tabs` order. */
        val TABS: Map<String, String> = linkedMapOf(
            "chat" to "Chat",
            "issues" to "Issues",
            "sessions" to "Sessions",
            "results" to "Results",
            "preview" to "Preview",
            "data" to "Data",
            "events" to "Events",
            "versions" to "Versions",
        )
        const val SETTINGS = "Settings"
        const val BACK = "Back"
        const val COLLAPSE = "Collapse"
        const val SEPARATOR = " · "
        const val LINK_ISSUE = "Link or file an issue"

        /** `copy.menu`: THE `…`'s labels (settings and delete by kind). */
        object Menu {
            const val LINK_ISSUE = "Link or file an issue"
            const val PUBLISH = "Publish"
            const val COMPACT = "Compact conversation"
            const val NEW_CONVERSATION = "New conversation"
            val SETTINGS: Map<String, String> = linkedMapOf(
                "agent" to "Agent settings",
                "assistant" to "Agent settings",
                "app" to "App settings",
            )
            const val EXPORT = "Export"
            val DELETE: Map<String, String> = linkedMapOf(
                "session" to "Delete",
                "app" to "Delete app",
            )
        }

        /** `copy.status`: THE tree's lowercase status words. */
        object Status {
            const val NEEDS_INPUT = "needs input"
            const val WORKING = "working"
            const val QUEUED = "queued"
            const val DONE = "done"
            const val IDLE = "idle"
        }

        /** #NEW-49 `copy.waiting`: an idle tree whose root waits. */
        const val WAITING = "waiting on {labels}"
    }

    object TestIds {
        const val TABS = "session-tabs"
        const val BESIDE = "session-beside"
        const val PANE = "session-pane"
        const val ISSUES = "session-issues"
        const val SESSIONS = "session-sessions"
        const val COLLAPSE = "session-collapse"
        const val MENU = "session-menu"

        /** One segment of [TABS] (the Android capture walks address them). */
        fun tab(tab: Tab): String = "session-tab-${tab.wire}"
    }

    /** `beside`: the wide split (never on a phone; replayed for parity). */
    object Beside {
        const val BREAKPOINT = 768
        const val CHAT = 5
        const val PANE = 7
        const val CHAT_MIN_WIDTH = 360
    }

    enum class Kind(val wire: String) {
        Session("session"),
        Agent("agent"),
        Assistant("assistant"),
        App("app"),
        ;

        companion object {
            /** Unknown = a chat. */
            fun of(wire: String?): Kind = entries.firstOrNull { it.wire == wire } ?: Session
        }
    }

    enum class Tab(val wire: String) {
        Chat("chat"),
        Issues("issues"),
        Sessions("sessions"),
        Results("results"),
        Preview("preview"),
        Data("data"),
        // #EXP-1850: an app's agent triggers + recent runs.
        Events("events"),
        Versions("versions"),
        ;

        val label: String get() = Copy.TABS.getValue(wire)

        companion object {
            fun of(wire: String?): Tab? = entries.firstOrNull { it.wire == wire }
        }
    }

    enum class Open(val wire: String) {
        Issue("issue"),
        Session("session"),
        Plan("plan"),
        Settings("settings"),
        ;

        companion object {
            fun of(wire: String?): Open? = entries.firstOrNull { it.wire == wire }
        }
    }

    enum class Layout(val wire: String) { Chat("chat"), Beside("beside"), Tab("tab"), Item("item") }

    /** `kinds[kind]`. */
    data class KindSpec(val tabs: List<Tab>, val settings: Boolean, val wideChatTab: Boolean, val wideDefault: Tab)

    val KINDS: Map<Kind, KindSpec> = linkedMapOf(
        Kind.Session to KindSpec(listOf(Tab.Chat, Tab.Issues, Tab.Sessions, Tab.Results), settings = false, wideChatTab = true, wideDefault = Tab.Chat),
        // #FEED-271: an agent's and the Assistant's chat is the only view.
        Kind.Agent to KindSpec(listOf(Tab.Chat), settings = true, wideChatTab = true, wideDefault = Tab.Chat),
        Kind.Assistant to KindSpec(listOf(Tab.Chat), settings = true, wideChatTab = true, wideDefault = Tab.Chat),
        // #FEED-239: an app has no Sessions or Results tab; on wide its chat
        // is the pinned left pane, so the strip has no Chat segment.
        Kind.App to KindSpec(
            listOf(Tab.Chat, Tab.Preview, Tab.Data, Tab.Events, Tab.Versions),
            settings = true,
            wideChatTab = false,
            wideDefault = Tab.Preview,
        ),
    )

    /** `counted`: the tabs that carry a count. */
    val COUNTED: List<Tab> = listOf(Tab.Issues, Tab.Sessions, Tab.Results)

    /** `legacyTabs`: an older `?tab=` value → the tab it lands on. */
    val LEGACY_TABS: Map<String, String> = linkedMapOf(
        "conversation" to "chat",
        "issue" to "issues",
        "session" to "sessions",
        "guide" to "results",
        "stories" to "results",
        "plan" to "chat",
    )

    /** One segment: the label and its muted count (null = none, 0 included). */
    data class TabEntry(
        val tab: Tab,
        val label: String,
        val count: Int?,
        /** #EXP-1834: an empty counted tab: muted, never opened. */
        val disabled: Boolean = false,
    )

    data class Counts(val issues: Int = 0, val sessions: Int = 0, val results: Int = 0)

    data class Screen(
        val tabs: List<TabEntry>,
        val active: Tab,
        /** The kind has a settings item (the `…`'s settings entry opens it). */
        val settings: Boolean,
        val open: Open?,
        val layout: Layout,
        /** #FEED-239: wide, the right pane leads with THE collapse button. */
        val collapse: Boolean,
    )

    /** The screen's kind from its ROOT session (an app wins over its agent). */
    fun kind(agentId: String?, appId: String?, assistant: Boolean): Kind = when {
        !appId.isNullOrEmpty() -> Kind.App
        !agentId.isNullOrEmpty() -> if (assistant) Kind.Assistant else Kind.Agent
        else -> Kind.Session
    }

    /** The header's subtitle: `status · device · trigger`, blanks dropped. */
    fun subtitle(status: String?, device: String?, trigger: String?): String =
        listOf(status, device, trigger)
            .map { (it ?: "").trim() }
            .filter { it.isNotEmpty() }
            .joinToString(Copy.SEPARATOR)

    /** The kind's tabs (no counts). */
    fun tabs(kind: Kind): List<Tab> = KINDS.getValue(kind).tabs

    /** Whether the kind has a settings item (`open: settings`). */
    fun hasSettings(kind: Kind): Boolean = KINDS.getValue(kind).settings

    /** The ×4 ALGORITHM (`$comment`); [kind] / [requested] / [open] are wire
     *  values (anything unknown falls back as the fixture says). */
    fun screen(kind: String?, wide: Boolean, requested: String?, open: String?, counts: Counts): Screen =
        screen(Kind.of(kind), wide, requested, open, counts)

    fun screen(kind: Kind, wide: Boolean, requested: String?, open: String?, counts: Counts): Screen {
        val spec = KINDS.getValue(kind)
        // #EXP-1834: a counted tab with nothing in it is disabled, never opened.
        fun empty(tab: Tab): Boolean = tab in COUNTED && when (tab) {
            Tab.Issues -> counts.issues
            Tab.Sessions -> counts.sessions
            Tab.Results -> counts.results
            else -> 0
        } <= 0
        // #FEED-271: a kind with ONE tab (an agent, the Assistant) shows no strip.
        val shown = if (spec.tabs.size <= 1) emptyList() else if (wide && !spec.wideChatTab) spec.tabs.filter { it != Tab.Chat } else spec.tabs
        val tabs = shown.map { tab ->
            val value = when (tab) {
                Tab.Issues -> counts.issues
                Tab.Sessions -> counts.sessions
                Tab.Results -> counts.results
                else -> 0
            }
            TabEntry(tab, tab.label, if (tab in COUNTED && value > 0) value else null, disabled = empty(tab))
        }
        val req = requested?.let { LEGACY_TABS[it] ?: it }
        var opened = Open.of(open)
        if (opened == null && req == Open.Settings.wire) opened = Open.Settings
        if (opened == Open.Settings && !spec.settings) opened = null
        // ACTIVE FOLLOWS THE OPENED ITEM: a session → Sessions, an issue →
        // Issues, when the kind has that tab (a plan and settings keep it).
        val follows = when (opened) {
            Open.Session -> Tab.Sessions
            Open.Issue -> Tab.Issues
            else -> null
        }?.takeIf { it in spec.tabs }
        val asked = Tab.of(req)?.takeIf { it in spec.tabs && !empty(it) }
        val active = follows ?: asked ?: if (wide) spec.wideDefault else Tab.Chat
        val layout = when {
            wide -> if (active != Tab.Chat || opened != null) Layout.Beside else Layout.Chat
            opened != null -> Layout.Item
            active == Tab.Chat -> Layout.Chat
            else -> Layout.Tab
        }
        return Screen(tabs, active, spec.settings, opened, layout, collapse = layout == Layout.Beside)
    }

    /** One entry of THE `…` (`separator` = the hairline between groups). */
    enum class MenuEntry(val wire: String) {
        LinkIssue("linkIssue"),
        Publish("publish"),
        Compact("compact"),
        NewConversation("newConversation"),
        Settings("settings"),
        Export("export"),
        Delete("delete"),
        Separator("separator"),
        ;

        /** `menuIcons`: the entry's icon concept (null for the separator). */
        val icon: String?
            get() = MENU_ICONS[wire]

        /** `menuSends`: the line Compact / New conversation SEND. */
        val send: String?
            get() = MENU_SENDS[wire]
    }

    /** `menuIcons`. */
    val MENU_ICONS: Map<String, String> = linkedMapOf(
        "linkIssue" to "ui-link",
        "publish" to "ui-submit",
        "compact" to "coding-compact",
        "newConversation" to "ui-clean",
        "settings" to "nav-settings",
        "export" to "ui-share",
        "delete" to "ui-delete",
    )

    /** `menuSends`. */
    val MENU_SENDS: Map<String, String> = linkedMapOf(
        "compact" to "/compact",
        "newConversation" to "/new",
    )

    /** #FEED-239: THE `…` of every kind (`menuCases`): groups in order, a
     *  separator between non-empty ones: link an issue (not an app) · publish (an app on a phone) ·
     *  compact + new conversation (not a chat, for a member) · settings ·
     *  export + delete. */
    fun menu(
        kind: String?,
        phone: Boolean,
        member: Boolean,
        settings: Boolean,
        publish: Boolean,
        export: Boolean,
        delete: Boolean,
        linkIssue: Boolean = false,
    ): List<MenuEntry> {
        val known = Kind.entries.firstOrNull { it.wire == kind }
        val spec = KINDS.getValue(known ?: Kind.Session)
        val app = known == Kind.App
        val conversation = known != null && known != Kind.Session
        val links = known == Kind.Session || known == Kind.Agent || known == Kind.Assistant
        val groups = listOf(
            if (links && linkIssue) listOf(MenuEntry.LinkIssue) else emptyList(),
            if (app && phone && publish) listOf(MenuEntry.Publish) else emptyList(),
            if (conversation && member) listOf(MenuEntry.Compact, MenuEntry.NewConversation) else emptyList(),
            if (spec.settings && settings) listOf(MenuEntry.Settings) else emptyList(),
            listOfNotNull(MenuEntry.Export.takeIf { app && export }, MenuEntry.Delete.takeIf { delete }),
        )
        val out = mutableListOf<MenuEntry>()
        for (group in groups) {
            if (group.isEmpty()) continue
            if (out.isNotEmpty()) out += MenuEntry.Separator
            out += group
        }
        return out
    }

    fun menu(
        kind: Kind,
        phone: Boolean,
        member: Boolean,
        settings: Boolean,
        publish: Boolean,
        export: Boolean,
        delete: Boolean,
        linkIssue: Boolean = false,
    ): List<MenuEntry> = menu(kind.wire, phone, member, settings, publish, export, delete, linkIssue)

    /** The phone header's `…` of a chat: [menu] through `headerMenu` (#EXP-2239:
     *  an agent's New conversation stays here, after Compact; no +). */
    fun headerMenu(kind: Kind, member: Boolean, settings: Boolean, delete: Boolean, linkIssue: Boolean): List<MenuEntry> {
        val entries = menu(kind, phone = true, member, settings, publish = false, export = false, delete = delete, linkIssue = linkIssue)
        return HeaderActions.menu(entries.map { it.wire }).map { wire -> MenuEntry.entries.first { it.wire == wire } }
    }

    /** A menu entry's label for the kind (settings and delete read by kind). */
    fun menuLabel(kind: Kind, entry: MenuEntry): String = when (entry) {
        MenuEntry.LinkIssue -> Copy.Menu.LINK_ISSUE
        MenuEntry.Publish -> Copy.Menu.PUBLISH
        MenuEntry.Compact -> Copy.Menu.COMPACT
        MenuEntry.NewConversation -> Copy.Menu.NEW_CONVERSATION
        MenuEntry.Settings -> Copy.Menu.SETTINGS[kind.wire] ?: Copy.Menu.SETTINGS.getValue("agent")
        MenuEntry.Export -> Copy.Menu.EXPORT
        MenuEntry.Delete -> Copy.Menu.DELETE[kind.wire] ?: Copy.Menu.DELETE.getValue("session")
        MenuEntry.Separator -> ""
    }

    /** One session of the tree for [status]; #FEED-257: its [id] and its
     *  `blocked.kind` (a wall or a watchdog flag; null = none). */
    data class StatusInput(
        val status: String,
        val busy: Boolean,
        val needsInput: Boolean,
        val root: Boolean,
        val id: String = "",
        val blocked: String? = null,
        /** #FEED-263: its `blocked.resumeSince` is set (its device came back). */
        val resumed: Boolean = false,
        /** #FEED-263: its device's name (a wall's `{device}`; null = none). */
        val device: String? = null,
    )

    /** #FEED-263 (TS `sessionWall` over a status input): its wall, else null. */
    private fun inputWall(session: StatusInput): String? {
        if (session.status == "ended" || !session.needsInput) return null
        val kind = session.blocked?.takeIf { it.isNotEmpty() } ?: return null
        if (kind !in SessionTree.WALLS) return null
        if (kind == "device_offline" && session.resumed) return null
        return kind
    }

    /** #FEED-263 (`wallStatusCases`): the first walled session (a child
     *  first, then the root) and its words. */
    data class Wall(val id: String, val kind: String, val text: String)

    fun wall(sessions: List<StatusInput>): Wall? {
        val walled = sessions.filter { inputWall(it) != null }
        val session = walled.firstOrNull { !it.root } ?: walled.firstOrNull { it.root } ?: return null
        val kind = inputWall(session) ?: return null
        return Wall(session.id, kind, SessionTree.chatWallText(kind, session.device) ?: kind)
    }

    /** #FEED-257: one waiting card of the chat (`chatPendingAsks`,
     *  Conversation order); [kind] = `plan` | `question`. */
    data class Ask(val id: String, val sessionId: String, val kind: String)

    /** #FEED-257: what the needs-input line opens. */
    enum class WaitingOpen(val wire: String) { Plan("plan"), Card("card"), Session("session"), Chat("chat") }

    data class Waiting(val open: WaitingOpen, val id: String)

    /** #FEED-257 (`waitingCases`): THE waiting item: the first ask, else the
     *  first flagged non-root session that waits, else the root's own flag,
     *  else null (a stale `needsInput` with nothing to open is nothing). */
    fun waiting(sessions: List<StatusInput>, asks: List<Ask> = emptyList()): Waiting? {
        asks.firstOrNull()?.let { return Waiting(if (it.kind == "plan") WaitingOpen.Plan else WaitingOpen.Card, it.id) }
        // #FEED-263: a wall never waits (no answer in the chat lifts it).
        val flagged = sessions.filter {
            it.status != "ended" && it.needsInput && !it.blocked.isNullOrEmpty() && inputWall(it) == null
        }
        flagged.firstOrNull { !it.root }?.let { return Waiting(WaitingOpen.Session, it.id) }
        return flagged.firstOrNull { it.root }?.let { Waiting(WaitingOpen.Chat, it.id) }
    }

    /** THE tree's status word (`statusCases`): needs input (#FEED-257: only
     *  while something waits, [waiting]) > working > the wall's words
     *  (#FEED-263 [wall]) > queued (the root) > done (the root ended) >
     *  idle; an empty tree = idle. */
    fun status(sessions: List<StatusInput>, asks: List<Ask> = emptyList(), waitingOn: String? = null): String {
        val live = sessions.filter { it.status != "ended" }
        val root = sessions.firstOrNull { it.root }
        return when {
            waiting(sessions, asks) != null -> Copy.Status.NEEDS_INPUT
            live.any { it.busy } -> Copy.Status.WORKING
            wall(sessions) != null -> wall(sessions)!!.text
            root?.status == "queued" -> Copy.Status.QUEUED
            root?.status == "ended" -> Copy.Status.DONE
            !waitingOn.isNullOrEmpty() -> Copy.WAITING.replace("{labels}", waitingOn)
            else -> Copy.Status.IDLE
        }
    }
}

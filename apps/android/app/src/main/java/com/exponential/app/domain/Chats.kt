package com.exponential.app.domain

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update

/**
 * Session 58cb32df (owner 2026-10-23, #EXP-1373): CHATS, the phone app's
 * WhatsApp-like list, the agent bubbles, the context menus ×4, the
 * transcript's divider lines and the inline surface's reply. The Android
 * mirror of `packages/domain-contract/src/chats.ts` (iOS ExpCore
 * `Chats.swift`, desktop `domain::chats`), byte-locked by
 * `fixtures/chats.json`, which `ChatsTest` replays case group by case group;
 * the fixture's `$comment` holds the rules and [Copy] is its `copy`.
 */
object Chats {

    object Copy {
        const val TITLE = "Chats"

        /** `copy.tabs` by [Shell.TABS]. */
        val TABS: Map<String, String> = linkedMapOf(
            "chats" to "Chats",
            "teams" to "Teams",
            "assistant" to "Assistant",
            "new" to "New",
            "more" to "More",
        )

        /** `copy.headers` by page (a team's / folder's / board's title is its name). */
        val HEADERS: Map<String, String> = linkedMapOf(
            "chats" to "Chats",
            "teams" to "Teams",
            "settings" to "Settings",
            "devices" to "Devices",
            "agent" to "Agent",
        )

        /** `copy.newMenu` by item. */
        val NEW_MENU: Map<String, String> = linkedMapOf("issue" to "Issue", "chat" to "Chat")


        const val PREVIEW_WORKING = "working…"
        const val PREVIEW_QUESTION = "Question: {text}"
        const val PREVIEW_PLAN = "Plan: {text}"
        const val PREVIEW_YOU = "You: {text}"
        /** #EXP-1990: a teammate's text, under their name. */
        const val PREVIEW_MEMBER = "{name}: {text}"
        const val PREVIEW_PICTURE = "Picture"
        const val PREVIEW_SURFACE = "Preview"
        const val PREVIEW_EMPTY = "No messages yet"
        /** #EXP-1399: the bus's `askText` leads (`copy.preview.askQuestionLead` / `askPlanLead`). */
        const val PREVIEW_ASK_QUESTION_LEAD = "Asks: "
        const val PREVIEW_ASK_PLAN_LEAD = "Proposes a plan:"
        /** #EXP-1399 review: the server's NEUTRAL mirror (a reader may not see
         *  the origin) and the private preview lines. */
        const val PREVIEW_ASK_PRIVATE_QUESTION_LEAD = "Asks a question in a private chat."
        const val PREVIEW_ASK_PRIVATE_PLAN_LEAD = "Proposes a plan in a private chat."
        const val PREVIEW_QUESTION_PRIVATE = "Question in a private chat"
        const val PREVIEW_PLAN_PRIVATE = "Plan in a private chat"
        /** #EXP-1408: the bus's NEUTRAL lines for a private chat. */
        const val PREVIEW_PRIVATE_REPLY_LEAD = "A private chat replied."
        const val PREVIEW_PRIVATE_REPORT_LEAD = "A private chat finished."
        const val PREVIEW_PRIVATE_PR_LEAD = "A private chat opened a pull request."

        const val TIME_YESTERDAY = "Yesterday"
        val WEEKDAYS_SHORT: List<String> = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
        val MONTHS_SHORT: List<String> =
            listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

        /** S-3: the composer stop-turn's toasts (`copy.stopTurn`). */
        const val STOP_TURN_FAILED = "Couldn't stop the turn"
        const val STOP_TURN_NOT_DELIVERED = "The device didn't get the stop"

        const val MENU_DELETE = "Delete"
        const val MENU_COMPACT = "Compact conversation"
        const val MENU_NEW_CONVERSATION = "New conversation"
        const val MENU_SETTINGS = "Agent settings"

        const val CONFIRM_DELETE_TITLE = "Delete this chat?"
        const val CONFIRM_DELETE_BODY =
            "Its messages and sessions are deleted for everyone. Pull requests stay on GitHub."

        const val TOAST_DELETE_FAILED = "Couldn't delete the chat"
        const val TOAST_SELECTION_FAILED = "Couldn't update every chat"
        const val TOAST_SELECTION_PARTIAL = "{n} of {m} chats couldn't be updated"

        /** #EXP-1388 `copy.selection`. */
        const val SELECTION_SELECT = "Select"
        const val SELECTION_COUNT = "{n}"
        const val SELECTION_MARK_READ = "Mark read"
        const val SELECTION_MARK_UNREAD = "Mark unread"
        const val SELECTION_ARCHIVE = "Archive"
        const val SELECTION_UNARCHIVE = "Unarchive"
        const val SELECTION_DELETE = "Delete"
        const val SELECTION_CONFIRM_DELETE_MANY = "Delete {n} chats?"

        /** #EXP-1388 `copy.archived`. */
        const val ARCHIVED_ENTRY = "Archived"
        const val ARCHIVED_TITLE = "Archived"
        const val ARCHIVED_EMPTY = "No archived chats"

        /** S-3 `copy.sections`: the Chats list's headers, only while an
         *  agent row exists. */
        const val SECTION_AGENTS = "Agents"
        /** #EXP-1733: the Apps section's header, between Agents and the sessions. */
        const val SECTION_APPS = "Apps"
        /** #FEED-191: the list's sections ([chatSections]). */
        const val SECTION_NEEDS_YOU = "Needs you"
        const val SECTION_WORKING = "Working"
        const val SECTION_UNREAD = "Unread"
        const val SECTION_CHATS = "Chats"

        /** `copy.selection.count` filled. */
        fun selectionCount(n: Int): String = SELECTION_COUNT.replace("{n}", n.toString())

        const val DIVIDER_NEW = "New conversation"
        const val DIVIDER_COMPACT = "Conversation compacted"

        const val SUPERSEDED = "Replaced by a newer plan"

        const val BOARD_CHIP_ALL = "All issues"
        const val BOARD_CHIP_MINE = "My issues"
        const val BOARD_CHIP_DRAFTS = "Drafts"

        const val INBOX = "Inbox"

        /** #EXP-1380: the transcript's window button and its status line. */
        const val LOAD_EARLIER = "Load earlier"
        const val WORKING = "Working…"

        /** #EDE-98 `copy.marks`: a chat mark's accessible label. */
        const val MARK_TEAM = "Shared with the team"
        const val MARK_UNENCRYPTED = "Not encrypted"

        /** A divider kind's words (`copy.dividers`). */
        fun divider(kind: String): String = if (kind == DIVIDER_KIND_COMPACT) DIVIDER_COMPACT else DIVIDER_NEW
    }

    /** #EXP-2109 `shell`: the docked bar's tabs and icon CONCEPTS, the New
     *  popup, which tab a page lights, the page header, the sizes; [Bar] = the
     *  floating capsule of a running app's own screens. */
    object Shell {
        val TABS: List<String> = listOf("chats", "teams", "assistant", "new", "more")
        val TAB_ICONS: Map<String, String> = linkedMapOf(
            "chats" to "nav-chats",
            "teams" to "ui-team",
            "assistant" to "brand-exponential",
            "new" to "ui-add",
            "more" to "ui-more",
        )

        /** `shell.dock`: the docked bar (dp; [LABEL] sp). */
        object Dock {
            const val HEIGHT = 60
            const val ICON = 22
            const val LABEL = 11
            const val GAP = 4
            const val DISC = 60
            const val MARK = 50
            const val RAISE = 16
            const val RING = 4
            const val GLOW = 26
        }

        /** `shell.newMenu`: the New popup (dp). */
        object NewMenu {
            val ITEMS: List<String> = listOf("issue", "chat")
            val ICONS: Map<String, String> = linkedMapOf("issue" to "nav-create-issue", "chat" to "action-chat")
            const val OPEN_ICON = "ui-close"
            const val WIDTH = 160
            const val ROW_HEIGHT = 48
            const val RADIUS = 20
            const val GAP = 26
        }

        /** #EXP-2171 `shell.moreMenu`: the More tab's menu, opened UPWARDS:
         *  Devices · CI · Settings. [ITEMS] = the rows this build has a page
         *  for (CI joins with its destination, Phase 2: add it here). */
        object MoreMenu {
            val ALL: List<String> = listOf("devices", "ci", "settings")
            val ITEMS: List<String> = listOf("devices", "settings")
            val ICONS: Map<String, String> = linkedMapOf("devices" to "nav-devices", "ci" to "nav-ci", "settings" to "nav-settings")
            /** The nav-badges destination each row's badge comes from (null = none). */
            val BADGES: Map<String, String?> = linkedMapOf("devices" to null, "ci" to "ci", "settings" to null)
            val COPY: Map<String, String> = linkedMapOf("devices" to "Devices", "ci" to "CI", "settings" to "Settings")
        }

        /** `shell.pages`: the tab a page lights and whether the bar shows. */
        data class Page(val tab: String?, val bar: Boolean)

        val PAGES: Map<String, Page> = linkedMapOf(
            "chats" to Page("chats", true),
            "teams" to Page("teams", true),
            "team" to Page("teams", true),
            "folder" to Page("teams", true),
            "board" to Page("teams", true),
            "team-settings" to Page("teams", true),
            "assistant" to Page("assistant", true),
            "settings" to Page("more", true),
            "settings-page" to Page("more", true),
            "devices" to Page("more", true),
            "device" to Page("more", true),
        )

        /** A page not listed is a detail: no bar (TS `phonePage`). */
        fun page(id: String?): Page = PAGES[id] ?: Page(null, false)

        /** `shell.bar`: the tab capsule (dp). */
        object Bar {
            const val HEIGHT = 52
            const val PADDING = 4
            const val GAP = 12
            const val TAB_MIN_WIDTH = 44
            const val TAB_PADDING_X = 8

            /** `shell.bar.drag`: the selection lens. */
            object Drag {
                const val LENS_SCALE = 1.12f
                const val CANCEL_DISTANCE = 56
            }

            /**
             * The tabs' widths in a capsule [available] wide, given each tab's
             * [preferred] width (its label + 2 × [TAB_PADDING_X], at least
             * [TAB_MIN_WIDTH]): while they fit, every tab gets its own width
             * plus an even share of the rest; when they do not, the widest
             * give way first (one cap for all the tabs above it), so a label
             * truncates only when the labels alone do not fit.
             */
            fun tabWidths(preferred: List<Float>, available: Float): List<Float> {
                if (preferred.isEmpty()) return emptyList()
                val total = preferred.sum()
                if (total <= available) {
                    val extra = (available - total) / preferred.size
                    return preferred.map { it + extra }
                }
                var remaining = available
                var cap = Float.MAX_VALUE
                val ascending = preferred.sorted()
                for ((index, width) in ascending.withIndex()) {
                    val left = ascending.size - index
                    if (width * left <= remaining) {
                        remaining -= width
                    } else {
                        cap = remaining / left
                        break
                    }
                }
                return preferred.map { minOf(it, cap) }
            }
        }

        /** `shell.header`: the page header's pages, its trailing circles in
         *  order, the circle size (dp). */
        object Header {
            val PAGES: List<String> = listOf("chats", "teams", "settings")
            val BUTTONS: List<String> = listOf("nav-search", "nav-inbox")
            const val CIRCLE = 44
        }

        /** #EXP-1688 `shell.chatHeader`: THE chat header's geometry: the row,
         *  its edge padding and gap, the GHOST buttons (back, telephone, `…`)
         *  and their glyph, the lead disc and its glyph, the disc's gap to the
         *  title block, the title and subtitle type (dp / sp). */
        object ChatHeader {
            const val ROW = 48
            const val PADDING_X = 8
            const val GAP = 4
            const val BUTTON = 36
            const val GLYPH = 16
            const val DISC = 40
            const val DISC_GLYPH = 20
            const val DISC_GAP = 10
            const val TITLE = 15
            const val SUBTITLE = 12
        }

        val BOARD_CHIPS: List<String> = listOf("all", "mine", "drafts")
        const val LEAD_DISC = 52

        /** #EXP-1388 the touch SELECT BADGE on a selected row's lead disc:
         *  THE checkbox square (primary, [SELECT_BADGE_RADIUS] corner), its
         *  ring (the row's ground; outer corner = radius + ring) and the
         *  ui-check glyph inside (dp). */
        const val SELECT_BADGE = 18
        const val SELECT_BADGE_RING = 2
        const val SELECT_BADGE_GLYPH = 14
        const val SELECT_BADGE_RADIUS = 4

        /** The Archived entry's plain ui-archive glyph (dp). */
        const val ARCHIVED_GLYPH = 24
        /** S-3 `shell.dimOpacity`: a done chat row (whole row). */
        const val DIM_OPACITY = 0.5f
        /** S-3 `shell.chatLead`: a chat row's lead glyph CONCEPT (never the
         *  brand mark). */
        const val CHAT_LEAD = "action-chat"
        /** #EDE-98 `shell.markGlyph` / `shell.markGap`: a chat mark's glyph,
         *  its gap after the title and between marks (dp). */
        const val MARK_GLYPH = 12
        const val MARK_GAP = 4
    }

    object TestIds {
        const val CHAT_ROW = "chat-row"
        const val INBOX_BUTTON = "chats-inbox"
        const val TAB_CHATS = "tab-chats"
        const val TAB_TEAMS = "tab-teams"
        const val TAB_ASSISTANT = "tab-assistant"
        const val TAB_NEW = "tab-new"
        const val TAB_MORE = "tab-more"
        const val NEW_MENU = "new-menu"
        const val NEW_MENU_ROW = "new-menu-row"
        const val MORE_MENU = "more-menu"
        const val MORE_MENU_ROW = "more-menu-row"
        const val BOARD_CHIP = "board-chip"
        const val SURFACE_CARD = "surface-card"
        const val DIVIDER = "transcript-divider"
        const val PAGE_HEADER = "page-header"
        const val SEARCH_BUTTON = "header-search"
        const val LOAD_EARLIER = "transcript-load-earlier"
        const val JUMP_TO_BOTTOM = "jump-to-bottom"
        const val CHAT_ARCHIVED = "chat-archived"
        const val SELECTION_BAR = "bulk-action-bar"
        /** #EXP-1733: an app row of the Chats list. */
        const val APP_ROW = "chat-app-row"
        /** #EDE-98: the chat marks (header + list rows). */
        const val CHAT_MARK_TEAM = "chat-mark-team"
        const val CHAT_MARK_UNENCRYPTED = "chat-mark-unencrypted"
    }

    /** #EDE-98 the chat marks' glyph CONCEPTS. */
    const val MARK_TEAM = "ui-team"
    const val MARK_UNENCRYPTED = "ui-unencrypted"

    /** #EDE-98 chats.json `marksCases` (TS `chatMarks`): the glyphs right
     *  after a chat's title, in order: [MARK_TEAM] when the root is shared,
     *  then [MARK_UNENCRYPTED] when the tree has no key (`sealEpoch` null).
     *  A private encrypted chat = none. */
    fun chatMarks(shared: Boolean, sealEpoch: Int?): List<String> = buildList {
        if (shared) add(MARK_TEAM)
        if (sealEpoch == null) add(MARK_UNENCRYPTED)
    }

    /** #EDE-98: a mark's `copy.marks` label. */
    fun chatMarkLabel(mark: String): String = if (mark == MARK_TEAM) Copy.MARK_TEAM else Copy.MARK_UNENCRYPTED

    /** #EDE-98: a mark's test id. */
    fun chatMarkTestId(mark: String): String = if (mark == MARK_TEAM) TestIds.CHAT_MARK_TEAM else TestIds.CHAT_MARK_UNENCRYPTED

    /** #EXP-1380 `transcript`: a chat paints its newest [WINDOW] rows, `Load
     *  earlier` widens by [WINDOW_STEP]; the tail is followed within
     *  [FOLLOW_SLACK] px of the bottom. */
    object Transcript {
        const val WINDOW = 100
        const val WINDOW_STEP = 100
        const val FOLLOW_SLACK = 32
        /** #EXP-2520: the new-messages hint's cap (`transcript.hintMax`). */
        const val HINT_MAX = 99
    }

    /** #EXP-2520 FOLLOW: what moves a bottom-anchored feed (`followCases`). */
    enum class FollowEvent(val wire: String) {
        ROWS("rows"), GROW("grow"), ABOVE("above"), SCROLL_UP("scrollUp"),
        SCROLL_DOWN("scrollDown"), SEND("send"), JUMP("jump"), HOLD("hold");

        companion object {
            fun from(wire: String): FollowEvent = entries.first { it.wire == wire }
        }
    }

    /** #EXP-2520 FOLLOW's decision: [follow] = scroll to the bottom (else keep
     *  the reading position), [jump] = THE jump circle shows, [hint] = its
     *  CountBadge shows, counting [unseen] (capped at [Transcript.HINT_MAX]). */
    data class FollowDecision(val follow: Boolean, val jump: Boolean, val hint: Boolean, val unseen: Int)

    /** chats.json FOLLOW (`followCases`, TS `transcriptFollow`): follow only
     *  while [distance] (px from the viewport's bottom to the content's end,
     *  measured before this event's content lays out) is within [slack];
     *  send and jump follow from anywhere, release a hold and clear [unseen];
     *  while [held] nothing follows; rows off the tail add [added]. */
    fun transcriptFollow(
        distance: Float,
        event: FollowEvent,
        slack: Float = Transcript.FOLLOW_SLACK.toFloat(),
        held: Boolean = false,
        unseen: Int = 0,
        added: Int = 1,
    ): FollowDecision {
        fun decide(follow: Boolean, count: Int): FollowDecision {
            val capped = if (follow) 0 else minOf(count, Transcript.HINT_MAX)
            return FollowDecision(follow = follow, jump = !follow, hint = !follow && capped > 0, unseen = capped)
        }
        if (event == FollowEvent.SEND || event == FollowEvent.JUMP) return decide(true, 0)
        val base = maxOf(0, unseen)
        val add = if (event == FollowEvent.ROWS) maxOf(0, added) else 0
        if (event == FollowEvent.HOLD || held) return decide(false, base + add)
        return decide(distance <= slack, base + add)
    }

    /** chats.json WINDOW (`windowCases`, review of #1218; TS
     *  `transcriptWindowStart`): the index of the window's first painted row.
     *  The newest [Transcript.WINDOW] rows, the start reaching up to the
     *  oldest WAITING plan / question card ([waitingIndexes]: never cut off);
     *  [pinnedStart] = the start the FIRST paint returned (null = not painted
     *  yet / reopened): arrivals append below it, a shrink only grows the
     *  window; each Load earlier press ([loadedSteps]) moves the start up by
     *  [Transcript.WINDOW_STEP]. `start > 0` shows Load earlier. */
    fun transcriptWindowStart(
        rowCount: Int,
        waitingIndexes: List<Int>,
        pinnedStart: Int?,
        loadedSteps: Int,
    ): Int {
        val tail = maxOf(0, rowCount - Transcript.WINDOW)
        var base = if (pinnedStart == null) tail else minOf(maxOf(0, pinnedStart), tail)
        for (index in waitingIndexes) if (index in 0 until rowCount && index < base) base = index
        return maxOf(0, base - maxOf(0, loadedSteps) * Transcript.WINDOW_STEP)
    }

    // ── #EXP-1380: the chat's loaded messages (TS `useNewestMessages`) ──

    /** The newest messages a chat loads at first (TS `CHAT_MESSAGE_LIMIT`). */
    const val CHAT_MESSAGE_LIMIT = Transcript.WINDOW + Transcript.WINDOW_STEP

    /** Chat [limit] widened by one Load earlier (TS `loadEarlierMessages`). */
    fun widenedMessageLimit(limit: Int): Int = limit + Transcript.WINDOW_STEP

    /** #FEED-191: EVERY waiting card the tree's digests name (`waiting`,
     *  `waits[]`), sorted, once each: loaded by id however old. */
    fun digestWaitingIds(digests: List<JsonObject?>): List<String> =
        digests.flatMap { digest ->
            if (digest == null) return@flatMap emptyList()
            val waits = (digest["waits"] as? kotlinx.serialization.json.JsonArray).orEmpty()
            (listOf(digest["waiting"]) + waits).mapNotNull { slot ->
                ((slot as? JsonObject)?.get("id") as? JsonPrimitive)?.takeIf { it.isString }?.content
            }
        }.distinct().sorted()

    /** A chat's loaded page: the newest [limit] ([loaded], oldest first) +
     *  the waiting cards outside it; [more] = older ones exist unloaded. */
    data class MessagePage(val rows: List<SessionTree.Message>, val more: Boolean, val loaded: Int)

    fun newestMessagesPage(
        loaded: List<SessionTree.Message>,
        waiting: List<SessionTree.Message>,
        limit: Int,
    ): MessagePage {
        val ids = loaded.mapTo(HashSet()) { it.id }
        val extra = waiting.filter { it.id !in ids }
        val rows = if (extra.isEmpty()) {
            loaded
        } else {
            (extra + loaded).sortedWith(compareBy<SessionTree.Message>({ it.createdAt }, { it.id }))
        }
        return MessagePage(rows, more = loaded.size >= limit, loaded = rows.size)
    }

    /** Per-chat limits for this process (TS `chatLimits`): a reopen keeps
     *  what Load earlier widened, as on web. */
    private val chatLimits = kotlinx.coroutines.flow.MutableStateFlow<Map<String, Int>>(emptyMap())

    fun messageLimit(key: String): kotlinx.coroutines.flow.Flow<Int> =
        chatLimits.map { it[key] ?: CHAT_MESSAGE_LIMIT }.distinctUntilChanged()

    fun loadEarlierMessages(key: String) {
        chatLimits.update { it + (key to widenedMessageLimit(it[key] ?: CHAT_MESSAGE_LIMIT)) }
    }

    /** `agentMenu.sends`: what Compact / New conversation send (one path
     *  with the typed lines). */
    /** EXP-1686 (`agentChat`): an agent chat's copy (#EXP-1732: its tabs are
     *  THE session screen's, `SessionScreen`). */
    object AgentChat {
        const val SUBTITLE = "Agent"
        const val SUBTITLE_MODEL_SEPARATOR = " · "
        private const val EMPTY_PLACEHOLDER = "Message {name}"

        /** The composer's placeholder before the first message. */
        fun emptyPlaceholder(name: String): String = EMPTY_PLACEHOLDER.replace("{name}", name)
    }

    object Sends {
        const val COMPACT = "/compact"
        const val NEW_CONVERSATION = "/new"
    }

    /** `surfaceCard`: the reply event, the caps and the ENTER animation
     *  (durations / eases name the motion tokens). */
    object SurfaceCard {
        const val REPLY_EVENT = "reply"
        const val MAX_BYTES = 65536
        const val MAX_COMPONENTS = 200

        object Frame {
            const val FROM_OPACITY = 0f
            const val FROM_TRANSLATE_Y = 12f
            const val FROM_SCALE = 0.98f
            const val DURATION = "slow"
            const val EASE = "decelerate"
        }

        object Children {
            const val FROM_OPACITY = 0f
            const val FROM_TRANSLATE_Y = 6f
            const val DURATION = "standard"
            const val EASE = "decelerate"
            const val STAGGER_MS = 45
            const val MAX_STAGGERED = 8
            const val START_AFTER_MS = 90
        }

        object Glow {
            const val FROM_OPACITY = 0.35f
            const val DURATION = "slow"
            const val EASE = "decelerate"
        }

        /** The stagger delay of the root's [index]th first-level child:
         *  children past [Children.MAX_STAGGERED] share the last delay. */
        fun childDelayMs(index: Int): Int =
            Children.START_AFTER_MS + Children.STAGGER_MS * minOf(index, Children.MAX_STAGGERED - 1)
    }

    const val DIVIDER_KIND_NEW = "new"
    const val DIVIDER_KIND_COMPACT = "compact"

    /** A row's lead (`lead`): needs_you | working | open | merged | waiting. */
    enum class ChatLead(val wire: String) {
        NeedsYou("needs_you"),
        Working("working"),
        Open("open"),
        Merged("merged"),
        Waiting("waiting"),
    }

    /** working | question | plan | you | agent | picture | surface | new | compact | empty. */
    data class ChatPreview(val kind: String, val text: String)

    data class ChatRow(
        val sessionId: String,
        val teamId: String,
        val title: String,
        val deviceId: String?,
        val group: SessionTree.ChatsGroupKey,
        val lead: ChatLead,
        val preview: ChatPreview,
        val activityAt: String,
        val time: String,
        /** Agent messages of the ROOT conversation newer than the root's read. */
        val unreadCount: Int,
        val needsYou: Boolean,
        val busy: Boolean,
        val word: SessionTree.ChatRowWord?,
        /** #NEW-49: the root's [SessionTree.sessionWaiting] (the `waiting`
         *  word's labels, [SessionTree.chatRowWordText]); null = none. */
        val waiting: String? = null,
        /** #FEED-263: the row's wall kind and its device's name (the `wall`
         *  word, [SessionTree.chatRowWordText]); null = none. */
        val wallKind: String? = null,
        val wallDevice: String? = null,
        /** S-3: the chat is DONE (every PR of the root merged and nothing
         *  works or needs you): it stays, dimmed ([Shell.DIM_OPACITY]). */
        val dim: Boolean = false,
    )

    /** #FEED-191: a chat list section (`sectionCases`). */
    enum class ChatSectionKey(val wire: String, val title: String) {
        NeedsYou("needs_you", Copy.SECTION_NEEDS_YOU),
        Working("working", Copy.SECTION_WORKING),
        Unread("unread", Copy.SECTION_UNREAD),
        Chats("chats", Copy.SECTION_CHATS),
    }

    data class ChatSection(val key: ChatSectionKey, val rows: List<ChatRow>)

    /** #FEED-191: [chatList]'s rows grouped: needs you, working, unread, the
     *  rest by activity; empty sections absent. */
    fun chatSections(rows: List<ChatRow>): List<ChatSection> {
        fun keyOf(row: ChatRow) = when {
            row.group == SessionTree.ChatsGroupKey.NeedsYou -> ChatSectionKey.NeedsYou
            row.group == SessionTree.ChatsGroupKey.Running -> ChatSectionKey.Working
            row.unreadCount > 0 -> ChatSectionKey.Unread
            else -> ChatSectionKey.Chats
        }
        return ChatSectionKey.entries.mapNotNull { key ->
            rows.filter { keyOf(it) == key }.takeIf { it.isNotEmpty() }?.let { ChatSection(key, it) }
        }
    }

    /** [rows] of the requested view; [archived] = the team's archived chats
     *  either way (#EXP-1388, the Archived entry). */
    data class ChatList(val rows: List<ChatRow>, val archived: Int = 0)

    /** #EXP-1388: the list's view: the chats, or the Archived page. */
    enum class ChatListView(val wire: String) { List("list"), Archived("archived") }

    private fun ms(iso: String?): Long? = if (iso.isNullOrEmpty()) null else WireTimestamps.parseEpochMs(iso)

    private fun JsonObject.kind(): String? = (this["kind"] as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun JsonObject.textOf(key: String): String = when (val value = this[key]) {
        null, JsonNull -> ""
        is JsonPrimitive -> value.content
        else -> value.toString()
    }

    private val PREVIEW_CARDS = setOf(
        DomainContract.messageCardKindQuestion,
        DomainContract.messageCardKindPlan,
        DomainContract.messageCardKindAsk,
        DomainContract.messageCardKindPicture,
        DomainContract.messageCardKindSurface,
        // #EXP-2067 (chat-express.json `previewCases`): a press's row.
        ChatExpress.ACTION_CARD_KIND,
    )

    /** #EXP-1383 (`agentHint.banner`): the agent chat's "Instructions
     *  changed" Dock banner row; its action sends [AGENT_HINT_SENDS]. */
    object AgentHint {
        const val ID = "instructions"
        const val ICON = "ui-info"
        const val LABEL = "Instructions changed"
        const val TEXT = "This conversation still follows the previous instructions"
        const val TONE = "muted"
        const val ACTION = "Start new conversation"
        const val SENDS = Sends.NEW_CONVERSATION
        /** The Dock row id the banner draws as. */
        const val ROW_ID = "banner:$ID"

        val banner: Dock.Source.Banner
            get() = Dock.Source.Banner(id = ID, icon = ICON, label = LABEL, text = TEXT, tone = Dock.Tint.Muted, action = ACTION)
    }

    /**
     * #EXP-1383 (`agentHint.cases`): the agent chat's root fetched its brief
     * ([sessionStamp] = `sessions.agent_instructions_at`) before the agent's
     * instructions last changed ([agentStamp] =
     * `agents.instructions_updated_at`). Either stamp missing = no hint;
     * equal = current.
     */
    fun agentInstructionsChanged(sessionStamp: String?, agentStamp: String?): Boolean {
        val session = ms(sessionStamp) ?: return false
        val agent = ms(agentStamp) ?: return false
        return session < agent
    }

    // ── the list's per-conversation DIGEST (`digestCases`, TS `digestMessages`) ──
    // The Chats list never reads a transcript: the server keeps, on each
    // session row (`sessions.digest`, #EXP-1730), exactly the messages the
    // list's rules read; [digestMessages] turns it back into tree messages so
    // `partitionChats` and `chatList` run UNCHANGED over it.

    /** `sessions.digest` (JSON text) → its object; null / bad = none. */
    fun parseDigest(text: String?): JsonObject? {
        if (text.isNullOrBlank()) return null
        return runCatching { kotlinx.serialization.json.Json.parseToJsonElement(text) as? JsonObject }.getOrNull()
    }

    /**
     * What [digestMessages] keeps of a digest's `agentTimes` (one bodiless
     * agent message per kept time, up to `DIGEST_AGENT_TAIL` = 100 a session).
     * Those messages feed only [unreadCount] (a ROOT's count) and the newest
     * agent time per session ([SessionTree.partitionChats], [rowBadges],
     * [agentChatRows]); nothing else reads a bodiless agent message.
     */
    enum class AgentTimes {
        /** Every kept time (the fixture's `digestCases`; a root's unread count). */
        All,

        /** #ERR-35: only the newest: a CHILD session's times are never counted,
         *  only its newest one is ever read (the same max, ~1/100 the rows). */
        Newest,

        /** #ERR-35: none: a reader of cards and titles only (Needs you). */
        None,
    }

    /**
     * #ERR-28: [digestMessages] per session, re-parsed only when a row's
     * digest TEXT changed: a synced write touches one or two of a large
     * account's thousands of rows, but every sessions read handed back every
     * digest, and re-parsing them all (JSON trees, cards, timestamps) was
     * most of the churn that ran a phone's heap out. Unchanged rows keep
     * their message instances. Not thread-safe: one flow's sequential map.
     *
     * #ERR-35: what stays LIVE is every session's messages, and a digest's
     * `agentTimes` alone is up to 100 bodiless messages a session: on a
     * 4,756-session account (83 % children) that was ~430k messages per
     * cache, held by the Chats list AND the home widget. [children]' times
     * fold to [AgentTimes.Newest]; [rootTimes] is what a root keeps.
     */
    class DigestMessagesCache(private val rootTimes: AgentTimes = AgentTimes.All) {
        private class Entry(val digest: String?, val child: Boolean, val messages: List<SessionTree.Message>)

        private var last: Map<String, Entry> = emptyMap()

        /** Rows parsed since the cache was made (the memory-budget test reads it). */
        var parsed: Int = 0
            private set

        fun read(
            rows: List<Pair<String, String?>>,
            children: Set<String> = emptySet(),
        ): Map<String, List<SessionTree.Message>> {
            val next = HashMap<String, Entry>(rows.size * 2)
            for ((id, digest) in rows) {
                val previous = last[id]
                val child = id in children
                next[id] = if (previous != null && previous.child == child && previous.digest == digest) {
                    previous
                } else {
                    parsed++
                    val times = if (child && rootTimes == AgentTimes.All) AgentTimes.Newest else rootTimes
                    Entry(digest, child, digestMessages(id, parseDigest(digest), times))
                }
            }
            last = next
            return next.mapValues { it.value.messages }
        }
    }

    /** A digest back as the tree messages the list reads: its first /
     *  preview / waiting messages, then every `waits` entry (once each by
     *  id, #FEED-191), one bodiless agent message
     *  per kept agent time (the one a kept message already stands for
     *  skipped, matched as INSTANTS), and the newest agent time as an event
     *  card. Output times are the digest's strings verbatim. [times] keeps
     *  fewer of the agent times ([AgentTimes], #ERR-35). */
    fun digestMessages(
        sessionId: String,
        digest: JsonObject?,
        times: AgentTimes = AgentTimes.All,
    ): List<SessionTree.Message> {
        if (digest == null) return emptyList()
        val out = mutableListOf<SessionTree.Message>()
        val seen = mutableSetOf<String>()
        // Kept agent messages by instant (a multiset: two may share a time).
        val counted = mutableMapOf<Long, Int>()
        // #FEED-191: then every waiting card (`waits`, absent = none).
        val slots = listOf("first", "preview", "waiting").map { digest[it] } +
            (digest["waits"] as? kotlinx.serialization.json.JsonArray).orEmpty()
        for (slot in slots) {
            val m = slot as? JsonObject ?: continue
            val id = m.textOf("id")
            if (!seen.add(id)) continue
            val authorKind = m.textOf("authorKind")
            val card = m["card"] as? JsonObject
            val createdAt = m.textOf("createdAt")
            out += SessionTree.Message(
                id = id,
                sessionId = sessionId,
                authorKind = authorKind,
                // #EXP-1990: a PERSON's message names its author (absent on
                // an agent's message and on a digest written before it).
                authorId = m.optText("authorId")?.takeIf { it.isNotEmpty() },
                body = m.textOf("body"),
                card = card,
                answeredAt = m.optText("answeredAt"),
                consumedAt = null,
                createdAt = createdAt,
                authorSessionId = m.optText("authorSessionId"),
                // EXP-1459: a slot the DAO could not open (SealedContent.digest).
                locked = m.optText("locked"),
            )
            if (authorKind == "agent" && card?.kind() != "event") {
                val at = ms(createdAt) ?: 0L
                counted[at] = (counted[at] ?: 0) + 1
            }
        }
        val agentTimes = (digest["agentTimes"] as? kotlinx.serialization.json.JsonArray).orEmpty()
        // Oldest first: [AgentTimes.Newest] reads only the last (the max
        // stays: either it is emitted or a kept message stands for it).
        val from = when (times) {
            AgentTimes.All -> 0
            AgentTimes.Newest -> maxOf(0, agentTimes.size - 1)
            AgentTimes.None -> agentTimes.size
        }
        for (index in from until agentTimes.size) {
            val element = agentTimes[index]
            val at = (element as? JsonPrimitive)?.takeIf { it.isString }?.content ?: continue
            val instant = ms(at) ?: 0L
            val kept = counted[instant] ?: 0
            if (kept > 0) {
                counted[instant] = kept - 1
                continue
            }
            out += SessionTree.Message(
                id = "digest:$sessionId:$index",
                sessionId = sessionId,
                authorKind = "agent",
                authorId = null,
                body = "",
                card = null,
                answeredAt = null,
                consumedAt = null,
                createdAt = at,
                authorSessionId = null,
            )
        }
        val agentAt = digest.optText("agentAt")
        if (!agentAt.isNullOrEmpty()) {
            out += SessionTree.Message(
                id = "digest:$sessionId:agent",
                sessionId = sessionId,
                authorKind = "agent",
                authorId = null,
                body = "",
                card = JsonObject(mapOf("kind" to JsonPrimitive("event"))),
                answeredAt = null,
                consumedAt = null,
                createdAt = agentAt,
                authorSessionId = null,
            )
        }
        return out
    }

    private fun JsonObject.optText(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    /** A builtin command line a person sent (`/new`, `/compact …`): the
     *  transcript paints it as a divider, never a bubble (`dividerCases`). */
    fun commandDivider(body: String): String? {
        val text = body.trim()
        if (text == "/new") return DIVIDER_KIND_NEW
        if (text == "/compact" || text.startsWith("/compact ")) return DIVIDER_KIND_COMPACT
        return null
    }

    private val IMAGE = Regex("""!\[[^\]]*\]\([^)]*\)""")
    private val LINK = Regex("""\[([^\]]*)\]\([^)]*\)""")
    private val LINE_PREFIX = Regex("""^\s*(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)""")
    private val MARKS = Regex("""\*\*|__|~~|`""")
    private val OPEN_EMPHASIS = Regex("""(^|\s)[*_](\S)""")
    private val CLOSE_EMPHASIS = Regex("""(\S)[*_](?=\s|$)""")
    private val WHITESPACE = Regex("""\s+""")

    /** Markdown → one plain line (the list preview's text, `plainCases`). */
    fun plainLine(markdown: String): String = markdown
        .replace(IMAGE, " ")
        .replace(LINK, "\$1")
        .split("\n")
        .joinToString(" ") { it.replace(LINE_PREFIX, "") }
        .replace(MARKS, "")
        .replace(OPEN_EMPHASIS, "\$1\$2")
        .replace(CLOSE_EMPHASIS, "\$1")
        .replace(WHITESPACE, " ")
        .trim()

    private val BLANK_LINE = Regex("""\n\s*\n""")

    /** A plan / question card's preview (kind + filled copy). #EXP-1399: an
     *  `ask` mirror reads its body, the bus's `askText` (`Asks: <question>`
     *  on its first line with text | `Proposes a plan:` then the plan's first
     *  block), which the list digest keeps too. A PRIVATE origin (the server's
     *  neutral body, or a session outside [visible]) shows the private copy,
     *  never its text. */
    fun askPreview(message: SessionTree.Message, visible: Set<String>?): ChatPreview {
        val card = message.card!!
        fun question(text: String) = ChatPreview("question", Copy.PREVIEW_QUESTION.replace("{text}", text))
        fun plan(text: String) = ChatPreview("plan", Copy.PREVIEW_PLAN.replace("{text}", text))
        // #EXP-2296: a digest's cut `plan`, else the pages as one markdown.
        if (card.kind() == DomainContract.messageCardKindPlan) return plan(plainLine(PlanCard.planPreviewText(card)))
        if (card.kind() != DomainContract.messageCardKindAsk) return question(plainLine(card.textOf("question")))
        val body = message.body.trim()
        val isPlan = body.startsWith(Copy.PREVIEW_ASK_PLAN_LEAD) || body.startsWith(Copy.PREVIEW_ASK_PRIVATE_PLAN_LEAD)
        val origin = (card["sessionId"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: message.authorSessionId ?: ""
        val hidden = body.startsWith(Copy.PREVIEW_ASK_PRIVATE_PLAN_LEAD) ||
            body.startsWith(Copy.PREVIEW_ASK_PRIVATE_QUESTION_LEAD) ||
            (visible != null && origin !in visible)
        if (hidden) {
            return if (isPlan) ChatPreview("plan", Copy.PREVIEW_PLAN_PRIVATE) else ChatPreview("question", Copy.PREVIEW_QUESTION_PRIVATE)
        }
        if (body.startsWith(Copy.PREVIEW_ASK_PLAN_LEAD)) {
            return plan(plainLine(body.substring(Copy.PREVIEW_ASK_PLAN_LEAD.length).trim().split(BLANK_LINE).first()))
        }
        val first = body.split("\n").firstOrNull { plainLine(it) != "" } ?: ""
        return question(plainLine(first.removePrefix(Copy.PREVIEW_ASK_QUESTION_LEAD)))
    }

    /** #VAPP-45: the chat ask preview of an `ask` mirror whose body is
     *  [askText] (question-push.json `questionPushText`, before the cut). */
    fun askTextPreview(askText: String): ChatPreview = askPreview(
        SessionTree.Message(
            id = "", sessionId = "", authorKind = "agent", authorId = null, body = askText,
            card = JsonObject(mapOf("kind" to JsonPrimitive(DomainContract.messageCardKindAsk))),
            answeredAt = null, consumedAt = null, createdAt = "",
        ),
        visible = null,
    )

    /** EXP-1459: a sealed message that does not open here (sealed-content.json `placeholder`). */
    private fun lockedPreview(reason: String) = ChatPreview(PREVIEW_KIND_LOCKED, SealedPlaceholder.copy(reason))

    /** EXP-1459: the preview kind of a locked message, painted italic muted like `working`. */
    const val PREVIEW_KIND_LOCKED = "locked"

    /** The root conversation's preview line (`previewCases`). */
    /** [visible] = the viewer's synced session ids (null = no check, #EXP-1399 review). */
    fun chatPreview(
        rootId: String,
        messages: List<SessionTree.Message>,
        needsYou: Boolean,
        busy: Boolean,
        visible: Set<String>? = null,
        /** #EXP-1990: the viewer, and the team's members' names by id: a
         *  person's text by anyone else reads [Copy.PREVIEW_MEMBER]. */
        me: String? = null,
        members: Map<String, String>? = null,
    ): ChatPreview {
        val own = messages
            .filter {
                it.sessionId == rootId &&
                    (it.authorKind == DomainContract.messageAuthorKindUser || it.authorKind == DomainContract.messageAuthorKindAgent)
            }
            .filter { m -> m.locked != null || (m.card?.let { it.kind() in PREVIEW_CARDS } ?: !TranscriptGrouping.isBlankText(m.body)) }
            .sortedByEpoch(descending = true, tie = compareByDescending { it.id }) { ms(it.createdAt) ?: 0L }
        if (needsYou) {
            val waiting = own.firstOrNull { m ->
                m.answeredAt == null && m.card?.kind().let {
                    it == DomainContract.messageCardKindQuestion ||
                        it == DomainContract.messageCardKindPlan ||
                        it == DomainContract.messageCardKindAsk
                }
            }
            if (waiting != null) return waiting.locked?.let(::lockedPreview) ?: askPreview(waiting, visible)
        }
        if (busy) return ChatPreview("working", Copy.PREVIEW_WORKING)
        val newest = own.firstOrNull() ?: return ChatPreview("empty", Copy.PREVIEW_EMPTY)
        newest.locked?.let { return lockedPreview(it) }
        if (newest.authorKind == DomainContract.messageAuthorKindUser) {
            val divider = commandDivider(newest.body)
            if (divider != null) return ChatPreview(divider, Copy.divider(divider))
            // #EXP-2067 (chat-express.json `previewCases`): an action row reads
            // as its body, else as its marker.
            ChatExpress.ActionCard.of(newest.card)?.let { action ->
                val body = plainLine(newest.body)
                return ChatPreview("you", if (body.isNotEmpty()) Copy.PREVIEW_YOU.replace("{text}", body) else ChatExpress.actionMarker(action.name, null))
            }
            // #EXP-1990: a teammate's line (a shared chat, a team agent's
            // group chat) reads under their name; an unknown author (an
            // older digest) = you.
            val author = newest.authorId
            if (!author.isNullOrEmpty() && !me.isNullOrEmpty() && author != me) {
                val name = members?.get(author) ?: TranscriptGrouping.Copy.FORMER_MEMBER
                return ChatPreview("member", Copy.PREVIEW_MEMBER.replace("{name}", name).replace("{text}", plainLine(newest.body)))
            }
            return ChatPreview("you", Copy.PREVIEW_YOU.replace("{text}", plainLine(newest.body)))
        }
        val card = newest.card
        return when (card?.kind()) {
            DomainContract.messageCardKindPicture -> ChatPreview("picture", Copy.PREVIEW_PICTURE)
            DomainContract.messageCardKindSurface -> {
                val title = (card["title"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.trim().orEmpty()
                ChatPreview("surface", title.ifEmpty { Copy.PREVIEW_SURFACE })
            }
            DomainContract.messageCardKindQuestion, DomainContract.messageCardKindAsk, DomainContract.messageCardKindPlan ->
                askPreview(newest, visible)
            // #EXP-1408: the bus's neutral relay of a private chat: its lead only.
            else ->
                if (newest.body.startsWith(Copy.PREVIEW_PRIVATE_REPLY_LEAD)) ChatPreview("agent", Copy.PREVIEW_PRIVATE_REPLY_LEAD)
                else {
                    // #EXP-2067: an agent text reads its PURE prose (Express blocks out).
                    val text = plainLine(ChatExpress.plainProse(newest.body))
                    ChatPreview("agent", if (text.isNotEmpty() || !ChatExpress.hasExpressBlock(newest.body)) text else ChatExpress.Copy.BLOCK_ONLY)
                }
        }
    }

    private fun pad2(n: Int) = n.toString().padStart(2, '0')

    /** The trailing time label (`timeCases`): the viewer's local day by
     *  [utcOffsetMinutes]. */
    fun chatTimeLabel(at: String, now: String, utcOffsetMinutes: Int): String {
        val shift = utcOffsetMinutes * 60_000L
        val local = (ms(at) ?: 0L) + shift
        val today = (ms(now) ?: 0L) + shift
        val day = Math.floorDiv(local, 86_400_000L)
        val diff = Math.floorDiv(today, 86_400_000L) - day
        if (diff <= 0) {
            val minuteOfDay = Math.floorMod(local, 86_400_000L) / 60_000L
            return "${pad2((minuteOfDay / 60).toInt())}:${pad2((minuteOfDay % 60).toInt())}"
        }
        if (diff == 1L) return Copy.TIME_YESTERDAY
        // 1970-01-01 was a Thursday (Monday-first index 3).
        if (diff < 7) return Copy.WEEKDAYS_SHORT[Math.floorMod(day + 3, 7L).toInt()]
        val date = java.time.LocalDate.ofEpochDay(day)
        val todayYear = java.time.LocalDate.ofEpochDay(Math.floorDiv(today, 86_400_000L)).year
        val label = "${Copy.MONTHS_SHORT[date.monthValue - 1]} ${date.dayOfMonth}"
        return if (date.year == todayYear) label else "$label, ${date.year}"
    }

    /** The device's current offset from UTC in minutes (the clients' input). */
    fun deviceUtcOffsetMinutes(nowMs: Long = System.currentTimeMillis()): Int =
        java.util.TimeZone.getDefault().getOffset(nowMs) / 60_000

    internal fun unreadCount(rootId: String, messages: List<SessionTree.Message>, reads: List<SessionTree.SessionRead>): Int {
        val read = ms(reads.firstOrNull { it.sessionId == rootId }?.readAt) ?: -1L
        return messages.count { it.sessionId == rootId && countsUnread(it) && (ms(it.createdAt) ?: 0L) > read }
    }

    /** What `unreadCount` counts: an agent's message, an event card excluded. */
    fun countsUnread(message: SessionTree.Message): Boolean =
        message.authorKind == DomainContract.messageAuthorKindAgent &&
            message.card?.kind() != DomainContract.messageCardKindEvent

    /** `rowBadge` of every conversation that shows one, by root session id (the
     *  agent rows, the Assistant's disc, the placed session rows): archived and
     *  outside Recent alike. A chat also needs the viewer while a child asks,
     *  like its list row. */
    fun rowBadges(
        sessions: List<SessionTree.Session>,
        messages: List<SessionTree.Message>,
        reads: List<SessionTree.SessionRead>,
    ): Map<String, NavBadges.Badge> {
        val roots = sessions.filter { it.parentId == null }.associateBy { it.id }
        val asking = HashSet<String>()
        for (session in sessions) {
            if (!SessionTree.sessionAsks(session)) continue
            val root = roots[session.rootId] ?: continue
            // An agent's and an app's row reads its conversation alone.
            val own = !root.agentId.isNullOrEmpty() || !root.appId.isNullOrEmpty()
            if (!own || session.id == root.id) asking += root.id
        }
        val readAt = reads.associate { it.sessionId to (ms(it.readAt) ?: -1L) }
        val unread = HashMap<String, Int>()
        for (message in messages) {
            val id = message.sessionId
            if (id !in roots || !countsUnread(message) || (ms(message.createdAt) ?: 0L) <= (readAt[id] ?: -1L)) continue
            unread[id] = (unread[id] ?: 0) + 1
        }
        return (asking + unread.keys).associateWith { NavBadges.rowBadge(unread[it] ?: 0, it in asking) }
    }

    /**
     * The phone Chats list (`listCases`): the ROOT rows of
     * [SessionTree.partitionChats] flattened and sorted by
     * activity desc (ties by id), each with its lead, preview, time and unread
     * count.
     */
    fun chatList(
        groups: List<SessionTree.ChatsListGroup>,
        messages: List<SessionTree.Message>,
        reads: List<SessionTree.SessionRead> = emptyList(),
        /** The ROOT's PR states by session id (absent = none). */
        prStates: Map<String, List<String>> = emptyMap(),
        /** chatRowWord by session id (absent = none). */
        words: Map<String, SessionTree.ChatRowWord?> = emptyMap(),
        /** #NEW-49: the root's sessionWaiting by session id (absent = none). */
        waiting: Map<String, String> = emptyMap(),
        /** #FEED-263: the row's wall (kind, device name) by session id (absent = none). */
        walls: Map<String, Pair<String, String?>> = emptyMap(),
        /** #EXP-1388: the chats, or the Archived page. */
        view: ChatListView = ChatListView.List,
        now: String,
        utcOffsetMinutes: Int,
        /** #EXP-1399 review: the viewer's synced session ids ([chatPreview]). */
        visible: Set<String>? = null,
        /** #EXP-1990: the viewer and the members' names ([chatPreview]). */
        me: String? = null,
        members: Map<String, String>? = null,
    ): ChatList {
        val archivedIds = reads.filter { !it.archivedAt.isNullOrEmpty() }.map { it.sessionId }.toSet()
        fun isArchived(row: ChatRow) = !row.needsYou && row.sessionId in archivedIds
        val wantArchived = view == ChatListView.Archived
        // #PERF-29 (iOS #PERF-25): each row reads only its own root's
        // messages and read, grouped once (input order kept; a root's FIRST
        // read counts, like [unreadCount]'s firstOrNull). Scanning every
        // digest message per row was rows × messages on every sync emission.
        val messagesBySession = messages.groupBy { it.sessionId }
        val readBySession = HashMap<String, List<SessionTree.SessionRead>>(reads.size * 2)
        for (read in reads) readBySession.putIfAbsent(read.sessionId, listOf(read))
        val rows = groups
            .flatMap { group -> group.rows.filter { it.depth == 0 }.map { it to group.key } }
            .map { (row, group) ->
                val mark = SessionTree.chatRowMarkState(row.needsYou, row.busy)
                val states = prStates[row.sessionId].orEmpty()
                val lead = when (mark) {
                    SessionTree.SessionState.NeedsYou -> ChatLead.NeedsYou
                    SessionTree.SessionState.Working -> ChatLead.Working
                    else -> {
                        when {
                            states.any { it == DomainContract.prStateOpen } -> ChatLead.Open
                            states.any { it == DomainContract.prStateMerged } -> ChatLead.Merged
                            else -> ChatLead.Waiting
                        }
                    }
                }
                ChatRow(
                    sessionId = row.sessionId,
                    teamId = row.teamId,
                    title = row.title,
                    deviceId = row.deviceId,
                    group = group,
                    lead = lead,
                    preview = chatPreview(row.sessionId, messagesBySession[row.sessionId].orEmpty(), row.needsYou, row.busy, visible, me, members),
                    activityAt = row.activityAt,
                    time = chatTimeLabel(row.activityAt, now, utcOffsetMinutes),
                    unreadCount = unreadCount(
                        row.sessionId,
                        messagesBySession[row.sessionId].orEmpty(),
                        readBySession[row.sessionId].orEmpty(),
                    ),
                    needsYou = row.needsYou,
                    busy = row.busy,
                    word = words[row.sessionId],
                    waiting = waiting[row.sessionId],
                    wallKind = walls[row.sessionId]?.first,
                    wallDevice = walls[row.sessionId]?.second,
                    dim = mark == SessionTree.SessionState.Idle &&
                        states.isNotEmpty() && states.all { it == DomainContract.prStateMerged },
                )
            }
            .sortedByEpoch(descending = true, tie = compareBy { it.sessionId }) { ms(it.activityAt) ?: 0L }
        return ChatList(
            rows = rows.filter { isArchived(it) == wantArchived },
            archived = rows.count(::isArchived),
        )
    }

    /** #EXP-1388 (`dotCases`): the Chats nav dot = an unread depth-0 chat
     *  outside the archive (a chat that needs you counts anyway). */
    fun chatsUnread(groups: List<SessionTree.ChatsListGroup>, reads: List<SessionTree.SessionRead> = emptyList()): Boolean {
        val archived = reads.filter { !it.archivedAt.isNullOrEmpty() }.map { it.sessionId }.toSet()
        return groups.any { group ->
            group.rows.any { it.depth == 0 && it.unread && (it.needsYou || it.sessionId !in archived) }
        }
    }

    enum class ChatSelectionAction(val wire: String) {
        MarkRead("markRead"),
        MarkUnread("markUnread"),
        Archive("archive"),
        Unarchive("unarchive"),
        Delete("delete"),
    }

    data class ChatSelectionRow(
        val sessionId: String,
        val rootStatus: String,
        val unreadCount: Int,
        val canSteer: Boolean,
        val canDelete: Boolean,
    )

    data class ChatSelectionEntry(val action: ChatSelectionAction, val sessionIds: List<String>)

    /** #EXP-1388 (`selectionCases`): the selection bar's actions in bar
     *  order, each with the chats it acts on (selection order): Mark read
     *  when any is unread, else Mark unread (all); Archive in the list,
     *  Unarchive on the Archived page (all); Delete only when every one may
     *  be deleted (all). S-3: no Stop. */
    fun chatSelectionActions(rows: List<ChatSelectionRow>, view: ChatListView = ChatListView.List): List<ChatSelectionEntry> {
        if (rows.isEmpty()) return emptyList()
        val ids = rows.map { it.sessionId }
        val out = mutableListOf(
            ChatSelectionEntry(
                if (rows.any { it.unreadCount > 0 }) ChatSelectionAction.MarkRead else ChatSelectionAction.MarkUnread,
                ids,
            ),
            ChatSelectionEntry(
                if (view == ChatListView.Archived) ChatSelectionAction.Unarchive else ChatSelectionAction.Archive,
                ids,
            ),
        )
        if (rows.all { it.canSteer && it.canDelete }) out += ChatSelectionEntry(ChatSelectionAction.Delete, ids)
        return out
    }

    /** #EXP-1388 (`rangeCases`): a pointer's range select: the ids between
     *  [anchor] and [target] in list order, both included; no anchor = the
     *  target alone. */
    fun chatSelectionRange(order: List<String>, anchor: String?, target: String): List<String> {
        val to = order.indexOf(target)
        if (to < 0) return emptyList()
        val from = if (anchor == null) -1 else order.indexOf(anchor)
        if (from < 0) return listOf(target)
        return order.subList(minOf(from, to), maxOf(from, to) + 1).toList()
    }

    /** #EXP-1836 (`boardMineCases`): the board's My issues = the viewer's
     *  assigned issues on THIS board, input order kept; no viewer = none. */
    fun <T> boardMineIssues(
        issues: List<T>,
        boardId: String,
        me: String?,
        boardOf: (T) -> String,
        assigneeOf: (T) -> String?,
    ): List<T> {
        if (me.isNullOrEmpty()) return emptyList()
        return issues.filter { boardOf(it) == boardId && assigneeOf(it) == me }
    }

    /** #EXP-1388: the multi-delete confirm's title. */
    fun chatDeleteTitle(count: Int): String =
        if (count == 1) Copy.CONFIRM_DELETE_TITLE else Copy.SELECTION_CONFIRM_DELETE_MANY.replace("{n}", count.toString())

    /** #EXP-1388: the selection bar's failure toast: `selectionPartial` when
     *  SOME of the [total] chats failed, else `selectionFailed`. */
    fun chatSelectionFailedTitle(failed: Int, total: Int): String =
        if (failed in 1 until total) {
            Copy.TOAST_SELECTION_PARTIAL.replace("{n}", failed.toString()).replace("{m}", total.toString())
        } else {
            Copy.TOAST_SELECTION_FAILED
        }

    fun chatSelectionLabel(action: ChatSelectionAction): String = when (action) {
        ChatSelectionAction.MarkRead -> Copy.SELECTION_MARK_READ
        ChatSelectionAction.MarkUnread -> Copy.SELECTION_MARK_UNREAD
        ChatSelectionAction.Archive -> Copy.SELECTION_ARCHIVE
        ChatSelectionAction.Unarchive -> Copy.SELECTION_UNARCHIVE
        ChatSelectionAction.Delete -> Copy.SELECTION_DELETE
    }

    /** S-3: an agent row pinned on top of the Chats list (`agentRowCases`). */
    data class AgentChatRow(
        val agentId: String,
        /** The viewer's conversation with the agent; null = none yet. */
        val sessionId: String?,
        val name: String,
        val icon: String,
        val color: String,
        /** The viewer's Assistant: the brand mark instead of icon/color. */
        val assistant: Boolean,
        val preview: ChatPreview,
        /** [chatTimeLabel] of [activityAt]; empty without a conversation. */
        val time: String,
        val activityAt: String?,
        val unreadCount: Int,
        val needsYou: Boolean,
        val busy: Boolean,
    )

    /** S-3: the Chats list's pinned AGENTS section (`agentRowCases`): one row
     *  per [SessionTree.listAgents] row (that order); none on the Archived page. */
    fun agentChatRows(
        agents: List<SessionTree.AgentRow>,
        sessions: List<SessionTree.Session>,
        messages: List<SessionTree.Message>,
        reads: List<SessionTree.SessionRead> = emptyList(),
        me: String?,
        view: ChatListView = ChatListView.List,
        now: String,
        utcOffsetMinutes: Int,
        /** #EXP-1990: the members' names ([chatPreview]). */
        members: Map<String, String>? = null,
    ): List<AgentChatRow> {
        if (view == ChatListView.Archived) return emptyList()
        return agents.map { agent ->
            // #EXP-1990: a team agent's GROUP chat, else the viewer's own root.
            val conversation = SessionTree.agentChat(agent.agentId, agent.groupChatId, sessions, me)
            val id = conversation?.id
            var newest: String? = null
            if (id != null) {
                for (m in messages) {
                    if (m.sessionId != id) continue
                    if (m.authorKind != DomainContract.messageAuthorKindUser && m.authorKind != DomainContract.messageAuthorKindAgent) continue
                    if ((ms(m.createdAt) ?: 0L) > (ms(newest) ?: -1L)) newest = m.createdAt
                }
            }
            val activityAt = newest ?: conversation?.createdAt
            AgentChatRow(
                agentId = agent.agentId,
                sessionId = id,
                name = agent.name,
                icon = agent.icon,
                color = agent.color,
                assistant = agent.assistant,
                preview = if (id != null) chatPreview(id, messages, agent.needsYou, agent.busy, me = me, members = members) else ChatPreview("empty", Copy.PREVIEW_EMPTY),
                time = activityAt?.let { chatTimeLabel(it, now, utcOffsetMinutes) } ?: "",
                activityAt = activityAt,
                unreadCount = if (id != null) unreadCount(id, messages, reads) else 0,
                needsYou = agent.needsYou,
                busy = agent.busy,
            )
        }
    }

    /** #EXP-1733: an app as [appChatRows] reads it. */
    data class AppChatInput(
        val appId: String,
        override val slug: String,
        override val name: String,
        val icon: String?,
        val color: String?,
    ) : Apps.ListLike

    /** #EXP-1733: an APP row of the Chats list (`appRowCases`), between the
     *  Agents and the root sessions. */
    data class AppChatRow(
        val appId: String,
        val slug: String,
        /** The viewer's session with the app; null = none yet. */
        val sessionId: String?,
        val name: String,
        val icon: String?,
        val color: String?,
        val preview: ChatPreview,
        /** [chatTimeLabel] of [activityAt]; empty without a session. */
        val time: String,
        val activityAt: String?,
        val unreadCount: Int,
        val needsYou: Boolean,
        val busy: Boolean,
    )

    /** #EXP-1733: the Chats list's APPS section (`appRowCases`): one row per
     *  live team app in [Apps.sortApps] order, its preview / time / unread from
     *  the viewer's session with the app (the root with `appId` and
     *  `userId == me`); needs you / busy = that root's `sessionAsks` / `busy`.
     *  Never selectable; none on the Archived page. */
    fun appChatRows(
        apps: List<AppChatInput>,
        sessions: List<SessionTree.Session>,
        messages: List<SessionTree.Message>,
        reads: List<SessionTree.SessionRead> = emptyList(),
        me: String?,
        view: ChatListView = ChatListView.List,
        now: String,
        utcOffsetMinutes: Int,
        /** #EXP-1990: the members' names ([chatPreview]). */
        members: Map<String, String>? = null,
    ): List<AppChatRow> {
        if (view == ChatListView.Archived) return emptyList()
        return Apps.sortApps(apps).map { app ->
            val session = if (me != null) {
                sessions.firstOrNull { it.parentId == null && it.appId == app.appId && it.userId == me }
            } else {
                null
            }
            val id = session?.id
            val needsYou = session != null && SessionTree.sessionAsks(session)
            val busy = session?.busy ?: false
            var newest: String? = null
            if (id != null) {
                for (m in messages) {
                    if (m.sessionId != id) continue
                    if (m.authorKind != DomainContract.messageAuthorKindUser && m.authorKind != DomainContract.messageAuthorKindAgent) continue
                    if ((ms(m.createdAt) ?: 0L) > (ms(newest) ?: -1L)) newest = m.createdAt
                }
            }
            val activityAt = newest ?: session?.createdAt
            AppChatRow(
                appId = app.appId,
                slug = app.slug,
                sessionId = id,
                name = app.name,
                icon = app.icon,
                color = app.color,
                preview = if (id != null) chatPreview(id, messages, needsYou, busy, me = me, members = members) else ChatPreview("empty", Copy.PREVIEW_EMPTY),
                time = activityAt?.let { chatTimeLabel(it, now, utcOffsetMinutes) } ?: "",
                activityAt = activityAt,
                unreadCount = if (id != null) unreadCount(id, messages, reads) else 0,
                needsYou = needsYou,
                busy = busy,
            )
        }
    }

    enum class ChatMenuEntry(val wire: String) { Delete("delete") }

    /** A chat row's context menu ×4 (`menuCases`): S-3 (owner 2026-10-28) no
     *  Stop/End anywhere: Delete for a viewer who can steer the chat and may
     *  delete it (the chat's starter or a team owner, the server's
     *  `sessions.delete` rule, which ends what is live first); else nothing. */
    @Suppress("UNUSED_PARAMETER")
    fun chatMenuEntries(rootStatus: String, canSteer: Boolean, canDelete: Boolean): List<ChatMenuEntry> =
        if (canSteer && canDelete) listOf(ChatMenuEntry.Delete) else emptyList()

    enum class AgentMenuEntry(val wire: String) {
        Compact("compact"),
        NewConversation("newConversation"),
        Settings("settings"),
    }

    /** The agent chat's header menu (and its bubble's long-press) ×4
     *  (`agentMenuCases`). S-3: no Stop (the composer's stop-turn is the one). */
    @Suppress("UNUSED_PARAMETER")
    fun agentMenuEntries(busy: Boolean, isOwner: Boolean): List<AgentMenuEntry> = buildList {
        add(AgentMenuEntry.Compact)
        add(AgentMenuEntry.NewConversation)
        if (isOwner) add(AgentMenuEntry.Settings)
    }

    /** What a menu entry sends (`agentMenu.sends`); null = not a send. */
    fun agentMenuSend(entry: AgentMenuEntry): String? = when (entry) {
        AgentMenuEntry.Compact -> Sends.COMPACT
        AgentMenuEntry.NewConversation -> Sends.NEW_CONVERSATION
        else -> null
    }

    fun chatMenuLabel(entry: ChatMenuEntry): String = when (entry) {
        ChatMenuEntry.Delete -> Copy.MENU_DELETE
    }

    fun agentMenuLabel(entry: AgentMenuEntry): String = when (entry) {
        AgentMenuEntry.Compact -> Copy.MENU_COMPACT
        AgentMenuEntry.NewConversation -> Copy.MENU_NEW_CONVERSATION
        AgentMenuEntry.Settings -> Copy.MENU_SETTINGS
    }

    /** A press inside an inline preview (`replyCases`): an event named
     *  [SurfaceCard.REPLY_EVENT] with a non-empty `context.text` posts that
     *  text as the person's message; anything else does nothing. */
    fun surfaceReply(name: JsonElement?, context: JsonElement?): String? {
        val eventName = (name as? JsonPrimitive)?.takeIf { it.isString }?.content
        if (eventName != SurfaceCard.REPLY_EVENT) return null
        val text = ((context as? JsonObject)?.get("text") as? JsonPrimitive)?.takeIf { it.isString }?.content?.trim()
        return text?.takeIf { it.isNotEmpty() }
    }

    /** [surfaceReply] for a renderer's (name, context) pair. */
    fun surfaceReply(name: String?, context: JsonObject?): String? =
        surfaceReply(name?.let(::JsonPrimitive), context)

    /** #FEED-239 (`sidebarAgentCases`): the sidebar's Agents group and
     *  Settings › Agents = [agents] minus every app's agent ([appAgentIds],
     *  `apps.agent_id`; an app's agent is listed under Apps only). #EXP-1849:
     *  the chat list's [agentChatRows] take it too (the app row IS that chat). */
    fun <T> sidebarAgents(agents: List<T>, appAgentIds: List<String?>, agentId: (T) -> String): List<T> {
        val owned = appAgentIds.filterNot { it.isNullOrEmpty() }.toSet()
        return agents.filter { agentId(it) !in owned }
    }
}

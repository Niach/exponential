package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Session 58cb32df: Chats is fixture-locked ×4 — every case group of
 * `chats.json` (previewCases, timeCases, listCases, menuCases,
 * agentMenuCases, replyCases, dividerCases, plainCases, windowCases, followCases, digestCases,
 * selectionCases, rangeCases, dotCases, sectionCases) runs here (TS
 * `chats.test.ts`, iOS `ChatsTests`, desktop `domain::chats`). Outputs are
 * re-encoded in the fixture's JSON shape and compared WHOLE; the embedded
 * copy is proved equal to the fixture's.
 */
class ChatsTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("chats.json")).jsonObject }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.bool(key: String): Boolean = getValue(key).jsonPrimitive.boolean

    private fun JsonObject.list(key: String): List<JsonObject> =
        (this[key] as? JsonArray).orEmpty().map { it.jsonObject }

    private fun cases(key: String): List<JsonObject> = fixture.list(key).also { assertTrue(key, it.isNotEmpty()) }

    private fun nullable(value: String?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull

    private fun message(json: JsonObject) = SessionTree.Message(
        id = json.str("id")!!,
        sessionId = json.str("sessionId")!!,
        authorKind = json.str("authorKind")!!,
        authorId = json.str("authorId"),
        body = json.str("body")!!,
        card = json["card"] as? JsonObject,
        answeredAt = json.str("answeredAt"),
        consumedAt = json.str("consumedAt"),
        createdAt = json.str("createdAt")!!,
        authorSessionId = json.str("authorSessionId"),
    )

    private fun session(json: JsonObject) = SessionTree.Session(
        id = json.str("id")!!,
        teamId = json.str("teamId")!!,
        parentId = json.str("parentId"),
        rootId = json.str("rootId")!!,
        userId = json.str("userId")!!,
        status = json.str("status")!!,
        busy = json.bool("busy"),
        needsInput = json.bool("needsInput"),
        blocked = null,
        shared = json.bool("shared"),
        title = json.str("title"),
        guide = null,
        startedAt = json.str("startedAt"),
        endedAt = json.str("endedAt"),
        createdAt = json.str("createdAt")!!,
        updatedAt = json.str("updatedAt")!!,
        deviceId = json.str("deviceId"),
        agentId = json.str("agentId"),
        appId = json.str("appId"),
    )

    private fun read(json: JsonObject) = SessionTree.SessionRead(json.str("sessionId")!!, json.str("readAt")!!, json.str("archivedAt"))

    private fun agent(json: JsonObject) = SessionTree.AgentRow(
        agentId = json.str("agentId")!!,
        teamId = json.str("teamId")!!,
        name = json.str("name")!!,
        icon = json.str("icon")!!,
        color = json.str("color")!!,
        busy = json.bool("busy"),
        needsYou = json.bool("needsYou"),
        assistant = (json["assistant"] as? JsonPrimitive)?.boolean ?: false,
        groupChatId = json.str("groupChatId"),
    )

    private fun groupKey(wire: String) = SessionTree.ChatsGroupKey.entries.first { it.wire == wire }

    private fun listRow(json: JsonObject) = SessionTree.ChatsListRow(
        sessionId = json.str("sessionId")!!,
        teamId = json.str("teamId")!!,
        title = json.str("title")!!,
        busy = json.bool("busy"),
        needsYou = json.bool("needsYou"),
        activityAt = json.str("activityAt")!!,
        deviceId = json.str("deviceId"),
        depth = json.getValue("depth").jsonPrimitive.int,
        parentId = json.str("parentId"),
        rootId = json.str("rootId")!!,
        unread = json.bool("unread"),
    )

    private fun encode(preview: Chats.ChatPreview): JsonObject = buildJsonObject {
        put("kind", preview.kind)
        put("text", preview.text)
    }

    private fun encode(row: Chats.ChatRow): JsonObject = buildJsonObject {
        put("sessionId", row.sessionId)
        put("teamId", row.teamId)
        put("title", row.title)
        put("deviceId", nullable(row.deviceId))
        put("group", row.group.wire)
        put("lead", row.lead.wire)
        put("preview", encode(row.preview))
        put("activityAt", row.activityAt)
        put("time", row.time)
        put("unreadCount", row.unreadCount)
        put("needsYou", row.needsYou)
        put("busy", row.busy)
        put("word", nullable(row.word?.wire))
        put("dim", row.dim)
    }

    @Test
    fun `every preview case matches the fixture`() {
        for (case in cases("previewCases")) {
            val input = case.getValue("input").jsonObject
            val actual = Chats.chatPreview(
                rootId = input.str("rootId")!!,
                messages = input.list("messages").map(::message),
                needsYou = input.bool("needsYou"),
                busy = input.bool("busy"),
                visible = input["visibleSessionIds"]?.jsonArray?.map { it.jsonPrimitive.content }?.toSet(),
                me = input.str("me"),
                members = (input["members"] as? JsonObject)?.mapValues { it.value.jsonPrimitive.content },
            )
            assertEquals(case.str("name"), case.getValue("expected"), encode(actual))
        }
    }

    @Test
    fun `every time case matches the fixture`() {
        for (case in cases("timeCases")) {
            assertEquals(
                case.str("name"),
                case.str("expected"),
                Chats.chatTimeLabel(case.str("at")!!, case.str("now")!!, case.getValue("utcOffsetMinutes").jsonPrimitive.int),
            )
        }
    }

    @Test
    fun `every list case matches the fixture`() {
        for (case in cases("listCases")) {
            val input = case.getValue("input").jsonObject
            val groups = input.list("groups").map { group ->
                SessionTree.ChatsListGroup(
                    key = groupKey(group.str("key")!!),
                    title = group.str("title")!!,
                    rows = group.list("rows").map(::listRow),
                )
            }
            val prStates = (input["prStates"] as? JsonObject).orEmpty().mapValues { (_, states) ->
                states.jsonArray.map { it.jsonPrimitive.content }
            }
            val words = (input["words"] as? JsonObject).orEmpty().mapValues { (_, word) ->
                SessionTree.ChatRowWord.entries.first { it.wire == word.jsonPrimitive.content }
            }
            val actual = Chats.chatList(
                groups = groups,
                messages = input.list("messages").map(::message),
                reads = input.list("reads").map(::read),
                prStates = prStates,
                words = words,
                view = Chats.ChatListView.entries.first { it.wire == (input.str("view") ?: "list") },
                now = input.str("now")!!,
                utcOffsetMinutes = input.getValue("utcOffsetMinutes").jsonPrimitive.int,
            )
            val encoded = buildJsonObject {
                put("rows", JsonArray(actual.rows.map(::encode)))
                put("archived", actual.archived)
            }
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    @Test
    fun `sidebar agents drop every app's agent`() {
        for (case in cases("sidebarAgentCases")) {
            val input = case.getValue("input").jsonObject
            val agents = input.getValue("agents").jsonArray.map { it.jsonObject.getValue("agentId").jsonPrimitive.content }
            val apps = input.getValue("apps").jsonArray.map { it.jsonObject.str("agentId") }
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                Chats.sidebarAgents(agents, apps) { it },
            )
        }
    }

    @Test
    fun `every agent row case matches the fixture (S-3)`() {
        for (case in cases("agentRowCases")) {
            val input = case.getValue("input").jsonObject
            val actual = Chats.agentChatRows(
                agents = input.list("agents").map(::agent),
                sessions = input.list("sessions").map(::session),
                messages = input.list("messages").map(::message),
                reads = input.list("reads").map(::read),
                me = input.str("me"),
                view = Chats.ChatListView.entries.first { it.wire == (input.str("view") ?: "list") },
                now = input.str("now")!!,
                utcOffsetMinutes = input.getValue("utcOffsetMinutes").jsonPrimitive.int,
            )
            val encoded = JsonArray(
                actual.map { row ->
                    buildJsonObject {
                        put("agentId", row.agentId)
                        put("sessionId", nullable(row.sessionId))
                        put("name", row.name)
                        put("icon", row.icon)
                        put("color", row.color)
                        put("assistant", row.assistant)
                        put("preview", encode(row.preview))
                        put("time", row.time)
                        put("activityAt", nullable(row.activityAt))
                        put("unreadCount", row.unreadCount)
                        put("needsYou", row.needsYou)
                        put("busy", row.busy)
                    }
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
        val copy = fixture.getValue("copy").jsonObject.getValue("sections").jsonObject
        assertEquals(copy.str("agents"), Chats.Copy.SECTION_AGENTS)
        assertEquals(copy.str("apps"), Chats.Copy.SECTION_APPS)
        assertEquals(copy.str("needs_you"), Chats.Copy.SECTION_NEEDS_YOU)
        assertEquals(copy.str("working"), Chats.Copy.SECTION_WORKING)
        assertEquals(copy.str("unread"), Chats.Copy.SECTION_UNREAD)
        assertEquals(copy.str("chats"), Chats.Copy.SECTION_CHATS)
        assertEquals(fixture.getValue("shell").jsonObject.str("chatLead"), Chats.Shell.CHAT_LEAD)
    }

    @Test
    fun `every app row case matches the fixture (EXP-1733)`() {
        for (case in cases("appRowCases")) {
            val input = case.getValue("input").jsonObject
            val actual = Chats.appChatRows(
                apps = input.list("apps").map { app ->
                    Chats.AppChatInput(
                        appId = app.str("appId")!!,
                        slug = app.str("slug")!!,
                        name = app.str("name")!!,
                        icon = app.str("icon"),
                        color = app.str("color"),
                    )
                },
                sessions = input.list("sessions").map(::session),
                messages = input.list("messages").map(::message),
                reads = input.list("reads").map(::read),
                me = input.str("me"),
                view = Chats.ChatListView.entries.first { it.wire == (input.str("view") ?: "list") },
                now = input.str("now")!!,
                utcOffsetMinutes = input.getValue("utcOffsetMinutes").jsonPrimitive.int,
            )
            val encoded = JsonArray(
                actual.map { row ->
                    buildJsonObject {
                        put("appId", row.appId)
                        put("slug", row.slug)
                        put("sessionId", nullable(row.sessionId))
                        put("name", row.name)
                        put("icon", nullable(row.icon))
                        put("color", nullable(row.color))
                        put("preview", encode(row.preview))
                        put("time", row.time)
                        put("activityAt", nullable(row.activityAt))
                        put("unreadCount", row.unreadCount)
                        put("needsYou", row.needsYou)
                        put("busy", row.busy)
                    }
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    @Test
    fun `every menu case matches the fixture`() {
        for (case in cases("menuCases")) {
            val input = case.getValue("input").jsonObject
            val actual = Chats.chatMenuEntries(input.str("rootStatus")!!, input.bool("canSteer"), input.bool("canDelete"))
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                actual.map { it.wire },
            )
        }
        for (case in cases("agentMenuCases")) {
            val input = case.getValue("input").jsonObject
            val actual = Chats.agentMenuEntries(input.bool("busy"), input.bool("isOwner"))
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                actual.map { it.wire },
            )
        }
    }

    private fun groups(input: JsonObject) = input.list("groups").map { group ->
        SessionTree.ChatsListGroup(
            key = groupKey(group.str("key")!!),
            title = group.str("title")!!,
            rows = group.list("rows").map(::listRow),
        )
    }

    @Test
    fun `every selection, range and dot case matches the fixture (EXP-1388)`() {
        for (case in cases("selectionCases")) {
            val input = case.getValue("input").jsonObject
            val rows = input.list("rows").map {
                Chats.ChatSelectionRow(
                    sessionId = it.str("sessionId")!!,
                    rootStatus = it.str("rootStatus")!!,
                    unreadCount = it.getValue("unreadCount").jsonPrimitive.int,
                    canSteer = it.bool("canSteer"),
                    canDelete = it.bool("canDelete"),
                )
            }
            val view = Chats.ChatListView.entries.first { it.wire == (input.str("view") ?: "list") }
            val actual = JsonArray(
                Chats.chatSelectionActions(rows, view).map { entry ->
                    buildJsonObject {
                        put("action", entry.action.wire)
                        put("sessionIds", JsonArray(entry.sessionIds.map(::JsonPrimitive)))
                    }
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
        for (case in cases("rangeCases")) {
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                Chats.chatSelectionRange(
                    case.getValue("order").jsonArray.map { it.jsonPrimitive.content },
                    case.str("anchor"),
                    case.str("target")!!,
                ),
            )
        }
        // #EXP-1836: the board's My issues, mine on THIS board in input order.
        for (case in cases("boardMineCases")) {
            val issues = case.list("issues")
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                Chats.boardMineIssues(
                    issues,
                    case.str("boardId")!!,
                    case.str("me"),
                    boardOf = { it.str("boardId")!! },
                    assigneeOf = { it.str("assigneeId") },
                ).map { it.str("id")!! },
            )
        }
        for (case in cases("dotCases")) {
            val input = case.getValue("input").jsonObject
            assertEquals(
                case.str("name"),
                case.bool("expected"),
                Chats.chatsUnread(groups(input), input.list("reads").map(::read)),
            )
        }
        assertEquals("Delete this chat?", Chats.chatDeleteTitle(1))
        assertEquals("Delete 3 chats?", Chats.chatDeleteTitle(3))
        assertEquals("2 of 5 chats couldn't be updated", Chats.chatSelectionFailedTitle(2, 5))
        assertEquals(Chats.Copy.TOAST_SELECTION_FAILED, Chats.chatSelectionFailedTitle(5, 5))
    }

    /** #EDE-98 `marksCases`: the chat marks, the WHOLE expected list. */
    @Test
    fun `every marks case matches the fixture`() {
        for (case in cases("marksCases")) {
            val input = case.getValue("input").jsonObject
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                Chats.chatMarks(input.bool("shared"), input["sealEpoch"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.int),
            )
        }
    }

    /** #FEED-191 `sectionCases`: the list's sections, the WHOLE expected array. */
    @Test
    fun `every section case matches the fixture`() {
        for (case in cases("sectionCases")) {
            val rows = case.list("rows").map {
                Chats.ChatRow(
                    sessionId = it.str("sessionId")!!,
                    teamId = "",
                    title = "",
                    deviceId = null,
                    group = groupKey(it.str("group")!!),
                    lead = Chats.ChatLead.Waiting,
                    preview = Chats.ChatPreview("empty", ""),
                    activityAt = "",
                    time = "",
                    unreadCount = it.getValue("unreadCount").jsonPrimitive.int,
                    needsYou = false,
                    busy = false,
                    word = null,
                )
            }
            val encoded = JsonArray(
                Chats.chatSections(rows).map { section ->
                    buildJsonObject {
                        put("key", section.key.wire)
                        put("ids", JsonArray(section.rows.map { JsonPrimitive(it.sessionId) }))
                    }
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
        val copy = fixture.getValue("copy").jsonObject.getValue("sections").jsonObject
        for (key in Chats.ChatSectionKey.entries) assertEquals(copy.str(key.wire), key.title)
    }

    @Test
    fun `every reply case matches the fixture`() {
        for (case in cases("replyCases")) {
            val event = case.getValue("event").jsonObject
            val actual = Chats.surfaceReply(event["name"], event["context"])
            val expected = (case["expected"] as? JsonObject)?.str("text")
            assertEquals(case.str("name"), expected, actual)
        }
    }

    @Test
    fun `every divider and plain case matches the fixture`() {
        for (case in cases("dividerCases")) {
            assertEquals(case.str("body"), case.str("expected"), Chats.commandDivider(case.str("body")!!))
        }
        for (case in cases("plainCases")) {
            assertEquals(case.str("text"), case.str("expected"), Chats.plainLine(case.str("text")!!))
        }
    }

    @Test
    fun `every window case matches the fixture (review of #1218)`() {
        for (case in cases("windowCases")) {
            val start = Chats.transcriptWindowStart(
                rowCount = case.getValue("rowCount").jsonPrimitive.int,
                waitingIndexes = case.getValue("waitingIndexes").jsonArray.map { it.jsonPrimitive.int },
                pinnedStart = case["pinnedStart"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.int,
                loadedSteps = case.getValue("loadedSteps").jsonPrimitive.int,
            )
            assertEquals(case.str("name"), case.getValue("start").jsonPrimitive.int, start)
        }
    }

    @Test
    fun `every follow case matches the fixture (EXP-2520)`() {
        assertEquals(fixture.getValue("transcript").jsonObject.getValue("hintMax").jsonPrimitive.int, Chats.Transcript.HINT_MAX)
        assertEquals(fixture.getValue("transcript").jsonObject.getValue("followSlack").jsonPrimitive.int, Chats.Transcript.FOLLOW_SLACK)
        for (case in cases("followCases")) {
            val input = case.getValue("input").jsonObject
            val d = Chats.transcriptFollow(
                distance = input.getValue("distance").jsonPrimitive.double.toFloat(),
                event = Chats.FollowEvent.from(input.str("event")!!),
                slack = input["slack"]?.jsonPrimitive?.double?.toFloat() ?: Chats.Transcript.FOLLOW_SLACK.toFloat(),
                held = input["held"]?.jsonPrimitive?.boolean ?: false,
                unseen = input["unseen"]?.jsonPrimitive?.int ?: 0,
                added = input["added"]?.jsonPrimitive?.int ?: 1,
            )
            val actual = buildJsonObject {
                put("follow", d.follow)
                put("jump", d.jump)
                put("hint", d.hint)
                put("unseen", d.unseen)
            }
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `every digest case matches the fixture (session e4a04d22)`() {
        for (case in cases("digestCases")) {
            val sessionId = case.str("sessionId")!!
            // Decoded the way the list reads it: the row's JSON text.
            val digest = case["digest"]?.takeUnless { it is JsonNull }?.toString()
            val actual = Chats.digestMessages(sessionId, Chats.parseDigest(digest)).map { m ->
                JsonObject(
                    mapOf(
                        "id" to JsonPrimitive(m.id),
                        "sessionId" to JsonPrimitive(m.sessionId),
                        "authorKind" to JsonPrimitive(m.authorKind),
                        "authorId" to nullable(m.authorId),
                        "authorSessionId" to nullable(m.authorSessionId),
                        "body" to JsonPrimitive(m.body),
                        "card" to (m.card ?: JsonNull),
                        "answeredAt" to nullable(m.answeredAt),
                        "consumedAt" to nullable(m.consumedAt),
                        "createdAt" to JsonPrimitive(m.createdAt),
                    ),
                )
            }
            assertEquals(case.str("name"), case.getValue("messages").jsonArray.toList(), actual)
        }
    }

    @Test
    fun `every agent hint case and the banner equal the fixture (EXP-1383)`() {
        val hint = fixture.getValue("agentHint").jsonObject
        val cases = hint.list("cases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val input = case.getValue("input").jsonObject
            assertEquals(
                case.str("name"),
                case.bool("expected"),
                Chats.agentInstructionsChanged(input.str("sessionStamp"), input.str("agentStamp")),
            )
        }
        val banner = hint.getValue("banner").jsonObject
        val row = Chats.AgentHint.banner
        assertEquals(banner.str("id"), row.id)
        assertEquals(banner.str("icon"), row.icon)
        assertEquals(banner.str("label"), row.label)
        assertEquals(banner.str("text"), row.text)
        assertEquals(banner.str("tone"), row.tone.wire)
        assertEquals(banner.str("action"), row.action)
        assertEquals(hint.str("sends"), Chats.AgentHint.SENDS)
    }

    @Test
    fun `the agent chat equals the fixture`() {
        // #EXP-1732: the tabs (`tabs`, `planTabs`, `tabCases`, `pageCases`)
        // are THE session screen's now (SessionScreenTest); the copy stays.
        val block = fixture.getValue("agentChat").jsonObject
        assertEquals(block.str("subtitle"), Chats.AgentChat.SUBTITLE)
        assertEquals(block.str("subtitleModelSeparator"), Chats.AgentChat.SUBTITLE_MODEL_SEPARATOR)
        assertEquals(block.str("emptyPlaceholder")!!.replace("{name}", "Bro"), Chats.AgentChat.emptyPlaceholder("Bro"))
        assertEquals("Agent", SessionTree.agentChatSubtitle(null))
        assertEquals("Agent · Opus", SessionTree.agentChatSubtitle("Opus"))
    }

    @Test
    fun `the copy, shell, sends and surface card equal the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("title"), Chats.Copy.TITLE)
        val tabs = copy.getValue("tabs").jsonObject
        assertEquals(tabs.keys.toList(), Chats.Copy.TABS.keys.toList())
        for ((key, label) in Chats.Copy.TABS) assertEquals(tabs.str(key), label)
        val preview = copy.getValue("preview").jsonObject
        assertEquals(preview.str("working"), Chats.Copy.PREVIEW_WORKING)
        assertEquals(preview.str("question"), Chats.Copy.PREVIEW_QUESTION)
        assertEquals(preview.str("plan"), Chats.Copy.PREVIEW_PLAN)
        assertEquals(preview.str("you"), Chats.Copy.PREVIEW_YOU)
        assertEquals(preview.str("member"), Chats.Copy.PREVIEW_MEMBER)
        assertEquals(preview.str("picture"), Chats.Copy.PREVIEW_PICTURE)
        assertEquals(preview.str("surface"), Chats.Copy.PREVIEW_SURFACE)
        assertEquals(preview.str("empty"), Chats.Copy.PREVIEW_EMPTY)
        assertEquals(preview.str("askQuestionLead"), Chats.Copy.PREVIEW_ASK_QUESTION_LEAD)
        assertEquals(preview.str("askPlanLead"), Chats.Copy.PREVIEW_ASK_PLAN_LEAD)
        assertEquals(preview.str("askPrivateQuestionLead"), Chats.Copy.PREVIEW_ASK_PRIVATE_QUESTION_LEAD)
        assertEquals(preview.str("askPrivatePlanLead"), Chats.Copy.PREVIEW_ASK_PRIVATE_PLAN_LEAD)
        assertEquals(preview.str("questionPrivate"), Chats.Copy.PREVIEW_QUESTION_PRIVATE)
        assertEquals(preview.str("planPrivate"), Chats.Copy.PREVIEW_PLAN_PRIVATE)
        assertEquals(preview.str("privateReplyLead"), Chats.Copy.PREVIEW_PRIVATE_REPLY_LEAD)
        assertEquals(preview.str("privateReportLead"), Chats.Copy.PREVIEW_PRIVATE_REPORT_LEAD)
        assertEquals(preview.str("privatePrLead"), Chats.Copy.PREVIEW_PRIVATE_PR_LEAD)
        assertEquals(17, preview.size)
        val time = copy.getValue("time").jsonObject
        assertEquals(time.str("yesterday"), Chats.Copy.TIME_YESTERDAY)
        assertEquals(time.getValue("weekdaysShort").jsonArray.map { it.jsonPrimitive.content }, Chats.Copy.WEEKDAYS_SHORT)
        assertEquals(time.getValue("monthsShort").jsonArray.map { it.jsonPrimitive.content }, Chats.Copy.MONTHS_SHORT)
        val menu = copy.getValue("menu").jsonObject
        assertEquals(menu.str("delete"), Chats.Copy.MENU_DELETE)
        assertEquals(menu.str("compact"), Chats.Copy.MENU_COMPACT)
        assertEquals(menu.str("newConversation"), Chats.Copy.MENU_NEW_CONVERSATION)
        assertEquals(menu.str("settings"), Chats.Copy.MENU_SETTINGS)
        assertEquals(4, menu.size)
        for (entry in Chats.ChatMenuEntry.entries) assertEquals(menu.str(entry.wire), Chats.chatMenuLabel(entry))
        for (entry in Chats.AgentMenuEntry.entries) assertEquals(menu.str(entry.wire), Chats.agentMenuLabel(entry))
        val confirm = copy.getValue("confirmDelete").jsonObject
        assertEquals(confirm.str("title"), Chats.Copy.CONFIRM_DELETE_TITLE)
        assertEquals(confirm.str("body"), Chats.Copy.CONFIRM_DELETE_BODY)
        val toasts = copy.getValue("toasts").jsonObject
        assertEquals(toasts.str("deleteFailed"), Chats.Copy.TOAST_DELETE_FAILED)
        assertEquals(toasts.str("selectionFailed"), Chats.Copy.TOAST_SELECTION_FAILED)
        assertEquals(toasts.str("selectionPartial"), Chats.Copy.TOAST_SELECTION_PARTIAL)
        val stopTurn = copy.getValue("stopTurn").jsonObject
        assertEquals(stopTurn.str("failed"), Chats.Copy.STOP_TURN_FAILED)
        assertEquals(stopTurn.str("notDelivered"), Chats.Copy.STOP_TURN_NOT_DELIVERED)
        assertEquals(3, toasts.size)
        val selection = copy.getValue("selection").jsonObject
        assertEquals(selection.str("select"), Chats.Copy.SELECTION_SELECT)
        assertEquals(selection.str("count"), Chats.Copy.SELECTION_COUNT)
        assertEquals(selection.str("confirmDeleteMany"), Chats.Copy.SELECTION_CONFIRM_DELETE_MANY)
        for (action in Chats.ChatSelectionAction.entries) assertEquals(selection.str(action.wire), Chats.chatSelectionLabel(action))
        assertEquals(8, selection.size)
        val archived = copy.getValue("archived").jsonObject
        assertEquals(archived.str("entry"), Chats.Copy.ARCHIVED_ENTRY)
        assertEquals(archived.str("title"), Chats.Copy.ARCHIVED_TITLE)
        assertEquals(archived.str("empty"), Chats.Copy.ARCHIVED_EMPTY)
        assertEquals(3, archived.size)
        val dividers = copy.getValue("dividers").jsonObject
        assertEquals(dividers.str("new"), Chats.Copy.divider(Chats.DIVIDER_KIND_NEW))
        assertEquals(dividers.str("compact"), Chats.Copy.divider(Chats.DIVIDER_KIND_COMPACT))
        assertEquals(copy.str("superseded"), Chats.Copy.SUPERSEDED)
        assertEquals(copy.str("superseded"), AskDock.Copy.SUPERSEDED)
        val chips = copy.getValue("boardChips").jsonObject
        assertEquals(chips.str("all"), Chats.Copy.BOARD_CHIP_ALL)
        assertEquals(chips.str("mine"), Chats.Copy.BOARD_CHIP_MINE)
        assertEquals(chips.str("drafts"), Chats.Copy.BOARD_CHIP_DRAFTS)
        assertEquals(copy.str("inbox"), Chats.Copy.INBOX)
        assertEquals(copy.str("loadEarlier"), Chats.Copy.LOAD_EARLIER)
        assertEquals(copy.str("working"), Chats.Copy.WORKING)
        val headers = copy.getValue("headers").jsonObject
        assertEquals(headers.keys.toList(), Chats.Copy.HEADERS.keys.toList())
        for ((key, title) in Chats.Copy.HEADERS) assertEquals(headers.str(key), title)
        val newMenuCopy = copy.getValue("newMenu").jsonObject
        assertEquals(newMenuCopy.keys.toList(), Chats.Copy.NEW_MENU.keys.toList())
        for ((key, label) in Chats.Copy.NEW_MENU) assertEquals(newMenuCopy.str(key), label)
        assertEquals(
            setOf(
                "title", "tabs", "headers", "newMenu", "preview", "time", "menu", "confirmDelete", "stopTurn",
                "toasts", "dividers", "superseded", "boardChips", "inbox", "loadEarlier", "working",
                "selection", "archived", "sections", "marks"),
            copy.keys,
        )
        val marks = copy.getValue("marks").jsonObject
        assertEquals(marks.str("team"), Chats.Copy.MARK_TEAM)
        assertEquals(marks.str("unencrypted"), Chats.Copy.MARK_UNENCRYPTED)
        assertEquals(2, marks.size)
        assertEquals(Chats.Copy.MARK_TEAM, Chats.chatMarkLabel(Chats.MARK_TEAM))
        assertEquals(Chats.Copy.MARK_UNENCRYPTED, Chats.chatMarkLabel(Chats.MARK_UNENCRYPTED))

        val shell = fixture.getValue("shell").jsonObject
        assertEquals(shell.getValue("tabs").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.TABS)
        val icons = shell.getValue("tabIcons").jsonObject
        assertEquals(icons.keys, Chats.Shell.TAB_ICONS.keys)
        for ((tab, icon) in Chats.Shell.TAB_ICONS) assertEquals(icons.str(tab), icon)
        assertEquals(shell.getValue("boardChips").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.BOARD_CHIPS)
        val bar = shell.getValue("bar").jsonObject
        assertEquals(bar.getValue("height").jsonPrimitive.int, Chats.Shell.Bar.HEIGHT)
        assertEquals(bar.getValue("padding").jsonPrimitive.int, Chats.Shell.Bar.PADDING)
        assertEquals(bar.getValue("gap").jsonPrimitive.int, Chats.Shell.Bar.GAP)
        assertEquals(bar.getValue("tabMinWidth").jsonPrimitive.int, Chats.Shell.Bar.TAB_MIN_WIDTH)
        assertEquals(bar.getValue("tabPaddingX").jsonPrimitive.int, Chats.Shell.Bar.TAB_PADDING_X)
        val drag = bar.getValue("drag").jsonObject
        assertEquals(drag.str("lensScale")!!.toFloat(), Chats.Shell.Bar.Drag.LENS_SCALE)
        assertEquals(drag.getValue("cancelDistance").jsonPrimitive.int, Chats.Shell.Bar.Drag.CANCEL_DISTANCE)
        assertEquals(setOf("height", "padding", "gap", "tabMinWidth", "tabPaddingX", "drag"), bar.keys)
        val dock = shell.getValue("dock").jsonObject
        assertEquals(
            mapOf(
                "height" to Chats.Shell.Dock.HEIGHT,
                "icon" to Chats.Shell.Dock.ICON,
                "label" to Chats.Shell.Dock.LABEL,
                "gap" to Chats.Shell.Dock.GAP,
                "disc" to Chats.Shell.Dock.DISC,
                "mark" to Chats.Shell.Dock.MARK,
                "raise" to Chats.Shell.Dock.RAISE,
                "ring" to Chats.Shell.Dock.RING,
                "glow" to Chats.Shell.Dock.GLOW,
            ),
            dock.mapValues { it.value.jsonPrimitive.int },
        )
        val newMenu = shell.getValue("newMenu").jsonObject
        assertEquals(newMenu.getValue("items").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.NewMenu.ITEMS)
        assertEquals(newMenu.getValue("icons").jsonObject.mapValues { it.value.jsonPrimitive.content }, Chats.Shell.NewMenu.ICONS)
        assertEquals(newMenu.str("openIcon"), Chats.Shell.NewMenu.OPEN_ICON)
        assertEquals(newMenu.getValue("width").jsonPrimitive.int, Chats.Shell.NewMenu.WIDTH)
        assertEquals(newMenu.getValue("rowHeight").jsonPrimitive.int, Chats.Shell.NewMenu.ROW_HEIGHT)
        assertEquals(newMenu.getValue("radius").jsonPrimitive.int, Chats.Shell.NewMenu.RADIUS)
        assertEquals(newMenu.getValue("gap").jsonPrimitive.int, Chats.Shell.NewMenu.GAP)
        val moreMenu = shell.getValue("moreMenu").jsonObject
        assertEquals(moreMenu.getValue("items").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.MoreMenu.ALL)
        assertTrue(Chats.Shell.MoreMenu.ALL.containsAll(Chats.Shell.MoreMenu.ITEMS))
        assertEquals(moreMenu.getValue("icons").jsonObject.mapValues { it.value.jsonPrimitive.content }, Chats.Shell.MoreMenu.ICONS)
        assertEquals(moreMenu.getValue("badges").jsonObject.mapValues { moreMenu.getValue("badges").jsonObject.str(it.key) }, Chats.Shell.MoreMenu.BADGES)
        assertEquals(moreMenu.getValue("copy").jsonObject.mapValues { it.value.jsonPrimitive.content }, Chats.Shell.MoreMenu.COPY)
        assertEquals(
            shell.getValue("pages").jsonObject.mapValues { (_, v) -> Chats.Shell.Page(v.jsonObject.str("tab"), v.jsonObject.bool("bar")) },
            Chats.Shell.PAGES,
        )
        assertEquals(Chats.Shell.Page("teams", true), Chats.Shell.page("board"))
        assertEquals(Chats.Shell.Page(null, false), Chats.Shell.page("issue"))
        assertEquals(
            setOf(
                "tabs", "tabIcons", "dock", "newMenu", "moreMenu", "pages", "bar", "header", "boardChips", "chatHeader", "leadDisc",
                "selectBadge", "selectBadgeRing", "selectBadgeGlyph", "selectBadgeRadius", "archivedGlyph", "dimOpacity",
                "chatLead", "markGlyph", "markGap",
            ),
            shell.keys,
        )
        val header = shell.getValue("header").jsonObject
        assertEquals(header.getValue("pages").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.Header.PAGES)
        assertEquals(header.getValue("buttons").jsonArray.map { it.jsonPrimitive.content }, Chats.Shell.Header.BUTTONS)
        assertEquals(header.getValue("circle").jsonPrimitive.int, Chats.Shell.Header.CIRCLE)
        // #EXP-1688: THE chat header's geometry.
        val chatHeader = shell.getValue("chatHeader").jsonObject
        assertEquals(chatHeader.getValue("row").jsonPrimitive.int, Chats.Shell.ChatHeader.ROW)
        assertEquals(chatHeader.getValue("paddingX").jsonPrimitive.int, Chats.Shell.ChatHeader.PADDING_X)
        assertEquals(chatHeader.getValue("gap").jsonPrimitive.int, Chats.Shell.ChatHeader.GAP)
        assertEquals(chatHeader.getValue("button").jsonPrimitive.int, Chats.Shell.ChatHeader.BUTTON)
        assertEquals(chatHeader.getValue("glyph").jsonPrimitive.int, Chats.Shell.ChatHeader.GLYPH)
        assertEquals(chatHeader.getValue("disc").jsonPrimitive.int, Chats.Shell.ChatHeader.DISC)
        assertEquals(chatHeader.getValue("discGlyph").jsonPrimitive.int, Chats.Shell.ChatHeader.DISC_GLYPH)
        assertEquals(chatHeader.getValue("discGap").jsonPrimitive.int, Chats.Shell.ChatHeader.DISC_GAP)
        assertEquals(chatHeader.getValue("title").jsonPrimitive.int, Chats.Shell.ChatHeader.TITLE)
        assertEquals(chatHeader.getValue("subtitle").jsonPrimitive.int, Chats.Shell.ChatHeader.SUBTITLE)
        assertEquals(shell.getValue("leadDisc").jsonPrimitive.int, Chats.Shell.LEAD_DISC)
        assertEquals(shell.getValue("selectBadge").jsonPrimitive.int, Chats.Shell.SELECT_BADGE)
        assertEquals(shell.getValue("selectBadgeRing").jsonPrimitive.int, Chats.Shell.SELECT_BADGE_RING)
        assertEquals(shell.getValue("selectBadgeGlyph").jsonPrimitive.int, Chats.Shell.SELECT_BADGE_GLYPH)
        assertEquals(shell.getValue("selectBadgeRadius").jsonPrimitive.int, Chats.Shell.SELECT_BADGE_RADIUS)
        assertEquals(shell.getValue("archivedGlyph").jsonPrimitive.int, Chats.Shell.ARCHIVED_GLYPH)
        assertEquals(shell.getValue("dimOpacity").jsonPrimitive.double.toFloat(), Chats.Shell.DIM_OPACITY)
        assertEquals(shell.getValue("markGlyph").jsonPrimitive.int, Chats.Shell.MARK_GLYPH)
        assertEquals(shell.getValue("markGap").jsonPrimitive.int, Chats.Shell.MARK_GAP)

        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(ids.str("chatRow"), Chats.TestIds.CHAT_ROW)
        assertEquals(ids.str("inboxButton"), Chats.TestIds.INBOX_BUTTON)
        assertEquals(ids.str("tabChats"), Chats.TestIds.TAB_CHATS)
        assertEquals(ids.str("tabTeams"), Chats.TestIds.TAB_TEAMS)
        assertEquals(ids.str("tabAssistant"), Chats.TestIds.TAB_ASSISTANT)
        assertEquals(ids.str("tabNew"), Chats.TestIds.TAB_NEW)
        assertEquals(ids.str("tabMore"), Chats.TestIds.TAB_MORE)
        assertEquals(ids.str("moreMenu"), Chats.TestIds.MORE_MENU)
        assertEquals(ids.str("moreMenuRow"), Chats.TestIds.MORE_MENU_ROW)
        assertEquals(ids.str("newMenu"), Chats.TestIds.NEW_MENU)
        assertEquals(ids.str("newMenuRow"), Chats.TestIds.NEW_MENU_ROW)
        assertEquals(ids.str("boardChip"), Chats.TestIds.BOARD_CHIP)
        assertEquals(ids.str("surfaceCard"), Chats.TestIds.SURFACE_CARD)
        assertEquals(ids.str("divider"), Chats.TestIds.DIVIDER)
        assertEquals(ids.str("pageHeader"), Chats.TestIds.PAGE_HEADER)
        assertEquals(ids.str("searchButton"), Chats.TestIds.SEARCH_BUTTON)
        assertEquals(ids.str("chatArchived"), Chats.TestIds.CHAT_ARCHIVED)
        assertEquals(ids.str("selectionBar"), Chats.TestIds.SELECTION_BAR)
        assertEquals(ids.str("appRow"), Chats.TestIds.APP_ROW)
        assertEquals(ids.str("chatMarkTeam"), Chats.TestIds.CHAT_MARK_TEAM)
        assertEquals(ids.str("chatMarkUnencrypted"), Chats.TestIds.CHAT_MARK_UNENCRYPTED)
        assertEquals(23, ids.size)
        assertEquals(ids.str("loadEarlier"), Chats.TestIds.LOAD_EARLIER)
        assertEquals(ids.str("jumpToBottom"), Chats.TestIds.JUMP_TO_BOTTOM)

        val transcript = fixture.getValue("transcript").jsonObject
        assertEquals(transcript.getValue("window").jsonPrimitive.int, Chats.Transcript.WINDOW)
        assertEquals(transcript.getValue("windowStep").jsonPrimitive.int, Chats.Transcript.WINDOW_STEP)
        assertEquals(transcript.getValue("followSlack").jsonPrimitive.int, Chats.Transcript.FOLLOW_SLACK)
        assertEquals(transcript.getValue("hintMax").jsonPrimitive.int, Chats.Transcript.HINT_MAX)
        assertEquals(4, transcript.size)

        val sends = fixture.getValue("agentMenu").jsonObject.getValue("sends").jsonObject
        assertEquals(sends.str("compact"), Chats.agentMenuSend(Chats.AgentMenuEntry.Compact))
        assertEquals(sends.str("newConversation"), Chats.agentMenuSend(Chats.AgentMenuEntry.NewConversation))
        assertEquals(2, sends.size)

        val surface = fixture.getValue("surfaceCard").jsonObject
        assertEquals(surface.str("replyEvent"), Chats.SurfaceCard.REPLY_EVENT)
        assertEquals(surface.getValue("surfaceMaxBytes").jsonPrimitive.int, Chats.SurfaceCard.MAX_BYTES)
        assertEquals(surface.getValue("surfaceMaxComponents").jsonPrimitive.int, Chats.SurfaceCard.MAX_COMPONENTS)
        val enter = surface.getValue("enter").jsonObject
        val frame = enter.getValue("frame").jsonObject
        assertEquals(frame.str("fromOpacity")!!.toFloat(), Chats.SurfaceCard.Frame.FROM_OPACITY)
        assertEquals(frame.str("fromTranslateY")!!.toFloat(), Chats.SurfaceCard.Frame.FROM_TRANSLATE_Y)
        assertEquals(frame.str("fromScale")!!.toFloat(), Chats.SurfaceCard.Frame.FROM_SCALE)
        assertEquals(frame.str("duration"), Chats.SurfaceCard.Frame.DURATION)
        assertEquals(frame.str("ease"), Chats.SurfaceCard.Frame.EASE)
        val children = enter.getValue("children").jsonObject
        assertEquals(children.str("fromOpacity")!!.toFloat(), Chats.SurfaceCard.Children.FROM_OPACITY)
        assertEquals(children.str("fromTranslateY")!!.toFloat(), Chats.SurfaceCard.Children.FROM_TRANSLATE_Y)
        assertEquals(children.str("duration"), Chats.SurfaceCard.Children.DURATION)
        assertEquals(children.str("ease"), Chats.SurfaceCard.Children.EASE)
        assertEquals(children.getValue("staggerMs").jsonPrimitive.int, Chats.SurfaceCard.Children.STAGGER_MS)
        assertEquals(children.getValue("maxStaggered").jsonPrimitive.int, Chats.SurfaceCard.Children.MAX_STAGGERED)
        assertEquals(children.getValue("startAfterMs").jsonPrimitive.int, Chats.SurfaceCard.Children.START_AFTER_MS)
        val glow = enter.getValue("glow").jsonObject
        assertEquals(glow.str("fromOpacity")!!.toFloat(), Chats.SurfaceCard.Glow.FROM_OPACITY)
        assertEquals(glow.str("duration"), Chats.SurfaceCard.Glow.DURATION)
        assertEquals(glow.str("ease"), Chats.SurfaceCard.Glow.EASE)
    }

    @Test
    fun `the tabs share the capsule and only the widest give way`() {
        // Room to spare: each keeps its own width plus an even share.
        assertEquals(listOf(110f, 70f, 60f, 80f), Chats.Shell.Bar.tabWidths(listOf(100f, 60f, 50f, 70f), 320f))
        // Exactly full: nothing moves.
        assertEquals(listOf(100f, 60f), Chats.Shell.Bar.tabWidths(listOf(100f, 60f), 160f))
        // Too narrow: the widest are capped first, the narrow ones keep theirs.
        assertEquals(listOf(70f, 60f, 50f, 70f), Chats.Shell.Bar.tabWidths(listOf(100f, 60f, 50f, 90f), 250f))
        assertEquals(emptyList<Float>(), Chats.Shell.Bar.tabWidths(emptyList(), 100f))
    }

    @Test
    fun `the contract carries the new builtin and card kind`() {
        assertTrue(DomainContract.steerCommandNames.contains("new"))
        assertEquals("surface", DomainContract.messageCardKindSurface)
    }
}

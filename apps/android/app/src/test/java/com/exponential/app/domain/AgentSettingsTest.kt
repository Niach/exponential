package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-1291 / #EXP-2493: [AgentSettings], [AgentVoiceSection] and [AgentWake]
 * are thin wrappers over the Rust domain core, which replays every case of
 * `agent-settings.json` (`domain` and, through the exports, `domain-ffi`).
 * This keeps a representative replay THROUGH the wrappers (the mapping of
 * the app's types to the binding and back, incl. stored triggers keeping
 * every key), the rules that stay in Kotlin (per-row predicates, the
 * session scan, the picker's clip rule) and the trigger wire shape.
 */
class AgentSettingsTest {

    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("agent-settings.json")).jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private val assistant: JsonObject get() = fixture.getValue("assistant").jsonObject
    private val checkIn: JsonObject get() = fixture.getValue("checkIn").jsonObject
    private val voice: JsonObject get() = fixture.getValue("voice").jsonObject

    private fun JsonObject.agentRows(key: String): List<AgentSettings.AgentRowLike> =
        getValue(key).jsonArray.map { it.jsonObject }.map { row ->
            AgentSettings.AgentRowLike(
                id = row.str("id")!!,
                name = row.str("name")!!,
                icon = row.str("icon"),
                color = row.str("color"),
                sortOrder = row["sortOrder"]?.jsonPrimitive?.content?.toDouble() ?: 0.0,
            )
        }

    private fun JsonObject.triggers(key: String): List<AgentTrigger> =
        getValue(key).jsonArray.map { element ->
            val parsed = parseAgentTrigger(element)
            assertTrue(element.toString(), parsed != null)
            parsed!!
        }

    @Test
    fun `an agent trigger rides the strict wire shape`() {
        val schedule = AgentTrigger(
            id = null,
            enabled = true,
            whenPart = TriggerWhen.Schedule(cron = "0 9 * * 1-5", tz = "Europe/Vienna"),
        )
        assertEquals(
            """{"enabled":true,"kind":"schedule","cron":"0 9 * * 1-5","tz":"Europe/Vienna"}""",
            schedule.toWireJson().toString(),
        )
        val utc = AgentTrigger(id = null, enabled = true, whenPart = TriggerWhen.Schedule(cron = "0 0 * * 0"))
        assertEquals("""{"enabled":true,"kind":"schedule","cron":"0 0 * * 0"}""", utc.toWireJson().toString())
        val event = AgentTrigger(id = "t-1", enabled = false, whenPart = TriggerWhen.Event(name = "pr.merged"))
        assertEquals(
            """{"id":"t-1","enabled":false,"kind":"event","name":"pr.merged"}""",
            event.toWireJson().toString(),
        )
        // …and reads back tolerant: one unreadable element is skipped.
        val raw = JsonArray(listOf(event.toWireJson(), JsonPrimitive("junk"))).toString()
        assertEquals(listOf(event), parseAgentTriggers(raw))
    }

    @Test
    fun eventEmitterLabelNamesTheSessionThePersonOrTheServer() {
        val title: (String) -> String? = { id -> if (id == "s1") "Fix the build" else null }
        val user: (String) -> String = { id -> if (id == "u1") "Ann" else id }
        assertEquals("Fix the build", AgentSettings.eventEmitterLabel("session", "s1", null, title, user))
        assertEquals("Session", AgentSettings.eventEmitterLabel("session", "s2", null, title, user))
        assertEquals("Session", AgentSettings.eventEmitterLabel("session", null, null, title, user))
        assertEquals("Ann", AgentSettings.eventEmitterLabel("user", null, "u1", title, user))
        assertEquals("Someone", AgentSettings.eventEmitterLabel("user", null, null, title, user))
        assertEquals("Exponential", AgentSettings.eventEmitterLabel("server", null, null, title, user))
    }

    @Test
    fun `every actor case matches the fixture (EXP-1383)`() {
        val cases = fixture.getValue("actor").jsonObject.getValue("actorCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val input = case.getValue("input").jsonObject
            val actual = AgentSettings.issueActor(input.str("actorAgentId"), input.str("actorUserId"), case.agentRows("agents"))
            val encoded = when (actual) {
                is AgentSettings.IssueActor.Agent -> buildJsonObject {
                    put("kind", "agent")
                    put("id", actual.id)
                    put("name", actual.name)
                    put("icon", actual.icon)
                    put("color", actual.color)
                }
                is AgentSettings.IssueActor.User -> buildJsonObject {
                    put("kind", "user")
                    put("id", actual.id)
                }
                null -> JsonNull
            }
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    @Test
    fun `assistant visibleCases`() {
        val cases = assistant.getValue("visibleCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val agent = case.getValue("agent").jsonObject
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonPrimitive.boolean,
                AgentSettings.Assistant.visibleAgent(agent.str("role"), agent.str("ownerId"), case.str("me")),
            )
        }
    }

    @Test
    fun `assistant orderCases`() {
        val cases = assistant.getValue("orderCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val agents = case.getValue("agents").jsonArray.map { it.jsonObject }
            val ordered = AgentSettings.Assistant.orderedAgents(agents, case.str("me")) {
                AgentSettings.Assistant.OrderLike(it.str("role"), it.str("ownerId"), it.str("name")!!, it.getValue("sortOrder").jsonPrimitive.content.toInt())
            }
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                ordered.map { it.str("id") },
            )
        }
    }

    @Test
    fun `checkIn checkInCases`() {
        val cases = checkIn.getValue("checkInCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            assertEquals(case.str("name"), case.str("expected"), AgentSettings.checkInOf(case.triggers("triggers")))
        }
    }

    @Test
    fun `checkIn withCheckInCases`() {
        val cases = checkIn.getValue("withCheckInCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val actual = AgentSettings.withCheckIn(case.triggers("triggers"), case.str("preset")!!, case.str("tz"))
            assertEquals(case.str("name"), case.getValue("expected"), JsonArray(actual.map { it.toWireJson() }))
        }
    }

    @Test
    fun `checkIn listedCases`() {
        val cases = checkIn.getValue("listedCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                AgentSettings.listedTriggers(case.triggers("triggers")).map { it.id },
            )
        }
    }

    @Test
    fun `assistant chatTeams deviceCases (EXP-2079)`() {
        val cases = assistant.getValue("chatTeams").jsonObject.getValue("deviceCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonPrimitive.content.toBoolean(),
                AgentSettings.Assistant.ownDevices(
                    case.getValue("sessionTeamSynced").jsonPrimitive.content.toBoolean(),
                    case.getValue("starterIsViewer").jsonPrimitive.content.toBoolean(),
                ),
            )
        }
    }

    @Test
    fun `a picked clip is refused when too large or not a WAV`() {
        assertEquals(null, AgentVoiceSection.clipRefusal("audio/wav", "me.wav", 1_000))
        assertEquals(null, AgentVoiceSection.clipRefusal("audio/x-wav", "me", 1_000))
        assertEquals(null, AgentVoiceSection.clipRefusal(null, "me.wav", null))
        assertEquals(null, AgentVoiceSection.clipRefusal("application/octet-stream", "clip", 10))
        assertEquals(null, AgentVoiceSection.clipRefusal("audio/vnd.wave", "Clip.WAV", 10))
        assertEquals(AgentVoiceSection.Copy.ERROR_CLIP_TYPE, AgentVoiceSection.clipRefusal("audio/mpeg", "me.mp3", 10))
        assertEquals(
            AgentVoiceSection.Copy.ERROR_CLIP_SIZE,
            AgentVoiceSection.clipRefusal("audio/wav", "me.wav", AgentVoiceSection.ClipUpload.MAX_BYTES + 1),
        )
        assertEquals(null, AgentVoiceSection.clipRefusal("audio/wav", "me.wav", AgentVoiceSection.ClipUpload.MAX_BYTES))
        assertEquals("audio/x-wav", AgentVoiceSection.clipContentType("audio/x-wav"))
        assertEquals("audio/wav", AgentVoiceSection.clipContentType("application/octet-stream"))
        assertEquals("audio/wav", AgentVoiceSection.clipContentType(null))
    }

    // #EXP-1850 (`detailCases`): a `run` trigger's second line, off the case
    // and off the PARSED stored trigger.
    @Test
    fun `every detail case matches the fixture`() {
        val cases = fixture.getValue("detailCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val trigger = case.getValue("trigger").jsonObject
            val parsed = parseAgentTrigger(trigger)
            assertTrue(trigger.toString(), parsed != null)
            assertEquals(trigger.toString(), case.str("expected"), AgentSettings.triggerDetail(parsed!!))
        }
    }

    // #EXP-1850: a readable trigger keeps prompt and run (and any key this
    // build has no field for) on every write; an edit keeps them too.
    @Test
    fun `record and webhook triggers read and every key rides the write`() {
        val raw = """[{"id":"a","enabled":true,"kind":"record","record":"request","op":"create","run":{"records":{"op":"upsert","kind":"log"}}},""" +
            """{"id":"b","enabled":false,"kind":"webhook","name":"stripe","prompt":"Look"},""" +
            """{"id":"c","enabled":true,"kind":"event","name":"pr.merged","prompt":"Review it","run":{"action":"x"}},""" +
            """{"id":"d","kind":"future","x":1}]"""
        val parsed = parseAgentTriggers(raw)
        assertEquals(listOf("a", "b", "c"), parsed.map { it.id })
        assertEquals(TriggerWhen.Record("request", "create"), parsed[0].whenPart)
        assertEquals(TriggerWhen.Webhook("stripe"), parsed[1].whenPart)
        assertEquals(
            """{"id":"a","enabled":true,"kind":"record","record":"request","op":"create","run":{"records":{"op":"upsert","kind":"log"}}}""",
            parsed[0].toWireJson().toString(),
        )
        assertEquals(
            """{"id":"b","enabled":false,"kind":"webhook","name":"stripe","prompt":"Look"}""",
            parsed[1].toWireJson().toString(),
        )
        // An edit (a new when-part over the stored trigger) keeps prompt and run.
        val edited = parsed[2].copy(whenPart = TriggerWhen.Event("pr.opened"))
        assertEquals(
            """{"id":"c","enabled":true,"kind":"event","name":"pr.opened","prompt":"Review it","run":{"action":"x"}}""",
            edited.toWireJson().toString(),
        )
        // Only the unknown kind is unreadable.
        assertEquals(listOf("d"), unreadableAgentTriggers(raw).map { it["id"]!!.jsonPrimitive.content })
        assertEquals(listOf("schedule", "event", "record", "webhook"), TriggerWhen.KINDS)
    }

    /** #EXP-1987: the Assistant's chat in a team the viewer does not sync,
     *  started by the viewer, is the member's own. */
    @Test
    fun `the assistant's chat in the personal team is the member's own`() {
        val teams = listOf("t-acme", "t-beta")
        assertTrue(AgentSettings.Assistant.ownChat("t-personal", "u1", teams, "u1"))
        assertEquals(false, AgentSettings.Assistant.ownChat("t-personal", "u2", teams, "u1"))
        assertEquals(false, AgentSettings.Assistant.ownChat("t-acme", "u1", teams, "u1"))
        assertEquals(false, AgentSettings.Assistant.ownChat("t-personal", "u1", emptyList(), "u1"))
        assertEquals(false, AgentSettings.Assistant.ownChat("t-personal", null, teams, null))
    }

    @Test
    fun `every groupChat chat case matches the fixture (EXP-1990)`() {
        val cases = fixture.getValue("groupChat").jsonObject.getValue("chatCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (c in cases) {
            val name = c.str("name")
            val agent = c.getValue("agent").jsonObject
            val sessions = c.getValue("sessions").jsonArray.map { it.jsonObject }
            val got = AgentSettings.agentChatOf(agent.str("agentId")!!, agent.str("groupChatId"), sessions, c.str("me")) {
                AgentSettings.ChatSessionLike(it.str("id")!!, it.str("parentId"), it.str("agentId"), it.str("userId"))
            }
            assertEquals(name, c.str("expected"), got?.str("id"))
        }
    }

    @Test
    fun `every builtin event has a summary`() {
        assertEquals(DomainContract.eventBuiltinNames.toSet(), AgentSettings.Copy.EVENTS.keys)
    }

    @Test
    fun `every summary case reads through the wrapper off the parsed trigger`() {
        val cases = fixture.getValue("summaryCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val trigger = case.getValue("trigger").jsonObject
            val parsed = parseAgentTrigger(trigger)
            assertTrue(trigger.toString(), parsed != null)
            assertEquals(trigger.toString(), case.str("expected"), AgentSettings.triggerSummary(parsed!!))
        }
    }

    @Test
    fun `validation, account and runs on read through the wrapper`() {
        for (case in fixture.getValue("validationCases").jsonArray.map { it.jsonObject }) {
            val form = case.getValue("form").jsonObject
            val errors = AgentSettings.validateAgentForm(AgentSettings.Form(form.str("name")!!, form.str("deviceId"), form.str("instructions")!!))
            assertEquals(
                case.str("name"),
                case.getValue("expected"),
                JsonArray(errors.map { buildJsonObject { put("field", it.field); put("message", it.message) } }),
            )
        }
        for (case in fixture.getValue("accountValueCases").jsonArray.map { it.jsonObject }) {
            val input = case.getValue("input").jsonObject
            val options = input.getValue("options").jsonArray.map { it.jsonObject }.map {
                AgentSettings.AccountValueOption(it.str("id")!!, it.str("agent")!!, it.str("email")!!, it.getValue("isLastUsed").jsonPrimitive.boolean)
            }
            val got = AgentSettings.agentAccountValue(options, input.str("account"), input.str("cli"))
            val encoded = got?.let { buildJsonObject { put("agent", it.agent); put("email", it.email) } } ?: JsonNull
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
        val rows = AgentSettings.runsOnRows(
            listOf(AgentSettings.RunsOnDevice("d-1", "desktop"), AgentSettings.RunsOnDevice("d-2", "desktop")),
            online = { it == "d-1" },
            boundId = null,
            assistant = true,
        )
        assertEquals(listOf(AgentSettings.RunsOnRow("d-1", null, false), AgentSettings.RunsOnRow("d-2", "Offline", true)), rows)
    }

    @Test
    fun `team lists and member orders map back onto the caller's rows`() {
        for (case in assistant.getValue("teamAgentsCases").jsonArray.map { it.jsonObject }) {
            val agents = case.getValue("agents").jsonArray.map { it.jsonObject }
            val listed = AgentSettings.Assistant.agentsInTeam(
                agents,
                case.str("teamId")!!,
                case.getValue("teamIds").jsonArray.map { it.jsonPrimitive.content },
                case.str("me"),
            ) { AgentSettings.Assistant.TeamAgentLike(it.str("teamId")!!, it.str("role"), it.str("ownerId")) }
            assertEquals(case.str("name"), case.getValue("expected").jsonArray.map { it.jsonPrimitive.content }, listed.map { it.str("id") })
        }
        val lead = AgentSettings.Lead.leadOptions(listOf("Zoe" to "u3", "Ann" to "u2", "Ann" to "u1")) { AgentSettings.Lead.MemberLike(it.second, it.first) }
        assertEquals(listOf(null, "u1", "u2", "u3"), lead.map { it?.second })
        val members = AgentSettings.Assistant.chatMembers(listOf("u-z" to null, "u-a" to "Alex"), id = { it.first }, name = { it.second }, email = { "${it.first}@x" })
        assertEquals(listOf("u-a", "u-z"), members.map { it.first })
        val sorted = AgentSettings.sortedAssigneeAgents(listOf("Zed" to 0.0, "Sloppy" to 0.0, "Alpha" to 1.0)) {
            AgentSettings.AgentRowLike(it.first, it.first, null, null, it.second)
        }
        assertEquals(listOf("Sloppy", "Zed", "Alpha"), sorted.map { it.first })
    }

    @Test
    fun `a stored check in edit keeps every other trigger as stored`() {
        val raw = """[{"id":"b","enabled":true,"kind":"event","name":"pr.merged","prompt":"Review it","run":{"action":"x"}},""" +
            """{"id":"ci","enabled":true,"kind":"schedule","cron":"0 * * * *","tz":"Europe/Vienna","preset":"1h"}]"""
        val stored = parseAgentTriggers(raw)
        val edited = AgentSettings.withCheckIn(stored, "daily", "UTC")
        assertEquals(
            """[{"id":"ci","enabled":true,"kind":"schedule","cron":"0 9 * * *","tz":"Europe/Vienna","preset":"daily"},""" +
                """{"id":"b","enabled":true,"kind":"event","name":"pr.merged","prompt":"Review it","run":{"action":"x"}}]""",
            JsonArray(edited.map { it.toWireJson() }).toString(),
        )
        assertTrue(edited[1] === stored[0])
        val (value, listed) = AgentSettings.checkIn(stored)
        assertEquals("1h", value)
        assertTrue(listed.single() === stored[0])
    }

    @Test
    fun `voice and wake read through the wrapper`() {
        for (case in voice.getValue("voiceOfCases").jsonArray.map { it.jsonObject }) {
            val agent = case.getValue("agent").jsonObject
            val member = case.getValue("member").jsonObject
            val resolved = agentVoiceOf(
                role = agent.str("role"),
                name = agent.str("name")!!,
                voice = AgentVoiceLike.parse(agent.getValue("voice").toString()),
                member = MemberVoiceLike(member.str("language")!!, member.str("voiceFile")!!, member.str("voiceTranscript")!!, member.str("wakePhrase")!!),
            )
            val encoded = buildJsonObject {
                put("language", resolved.language)
                put(
                    "clip",
                    when (val clip = resolved.clip) {
                        null -> JsonNull
                        is AgentVoiceClip.Attachment -> buildJsonObject { put("attachmentId", clip.attachmentId) }
                        is AgentVoiceClip.Path -> buildJsonObject { put("path", clip.path) }
                    },
                )
                put("clipLabel", resolved.clipLabel)
                put("transcript", resolved.transcript)
                put("wakePhrase", resolved.wakePhrase)
            }
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
        val member = MemberVoiceLike("en", "", "", "")
        val input = AgentWake.Input(
            AgentWake.SettingsLike("d-mac", "a-bro", wakeWord = true, wakeAgentIds = listOf("a-tri"), member = member),
            listOf(
                AgentWake.AgentLike("a-bro", "assistant", "Bro", AgentVoiceLike(wakePhrase = "Hey Brother")),
                AgentWake.AgentLike("a-tri", "agent", "Triage", AgentVoiceLike(wakePhrase = "Hey Triage")),
                AgentWake.AgentLike("a-trix", "agent", "Trix", AgentVoiceLike(wakePhrase = "Hey Triagee")),
            ),
        )
        assertEquals(listOf("a-bro", "a-tri"), AgentWake.listeners(input).map { it.agentId })
        assertEquals(AgentWake.Row(on = true, error = null, listening = true), AgentWake.row(input, "a-tri"))
        val refused = AgentWake.toggle(input, "a-trix", true)
        assertEquals(AgentWake.Toggle(true, listOf("a-tri"), "Sounds like Triage's wake phrase"), refused)
        assertEquals("/api/agents/a1/voice-clip", AgentVoiceSection.clipUploadPath("a1"))
        assertEquals("Hey Sloppy", AgentVoiceSection.wakePhrasePlaceholder("Sloppy"))
    }
}

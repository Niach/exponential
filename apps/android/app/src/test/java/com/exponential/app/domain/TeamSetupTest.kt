package com.exponential.app.domain

import com.exponential.app.domain.TeamSetup.Copy
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2277: `TeamSetup` replayed off `team-setup.json` — EVERY `*Cases` list,
// each case's whole expected value (TS `team-setup.test.ts`, iOS
// `TeamSetupFixtureTests`), plus the tables (steps, stepper, skippable, copy,
// test ids, sizes) compared whole.
class TeamSetupTest {
    private val fixture: JsonObject =
        Json.parseToJsonElement(contractFixtureJson("team-setup.json")).jsonObject

    private fun JsonObject.bool(key: String): Boolean = getValue(key).jsonPrimitive.boolean
    private fun JsonObject.string(key: String): String = getValue(key).jsonPrimitive.content
    private fun JsonObject.stringOrNull(key: String): String? = (get(key) as? JsonPrimitive)?.contentOrNull
    private fun JsonElement.strings(): List<String> = jsonArray.map { it.jsonPrimitive.content }
    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue("$key is empty", it.isNotEmpty()) }

    private fun entry(wire: String) = TeamSetup.Entry.entries.first { it.wire == wire }
    private fun step(wire: String) = TeamSetup.Step.of(wire) ?: error("unknown step $wire")

    @Test
    fun `every Cases list is replayed here`() {
        val replayed = setOf(
            "entryCases", "resumeCases", "slugCases", "copyFromCases",
            "emailCases", "labelCases", "peopleNavCases", "deviceCases", "doneCases",
        )
        assertEquals(replayed, fixture.keys.filter { it.endsWith("Cases") }.toSet())
    }

    @Test
    fun `entryCases`() {
        for (case in cases("entryCases")) {
            val s = case.getValue("signals").jsonObject
            val got = TeamSetup.entry(
                pendingInvite = s.bool("pendingInvite"),
                hasTeam = s.bool("hasTeam"),
                ownsTeam = s.bool("ownsTeam"),
                onboarded = s.bool("onboarded"),
            )
            assertEquals(case.string("name"), case.string("expected"), got?.wire ?: "none")
        }
    }

    @Test
    fun `resumeCases`() {
        for (case in cases("resumeCases")) {
            val s = case.getValue("signals").jsonObject
            val got = TeamSetup.resumeStep(entry(case.string("entry")), s.bool("hasBoard"), s.bool("hasPeople"), s.bool("hasDevices"))
            assertEquals(case.string("name"), case.string("expected"), got.wire)
        }
    }

    @Test
    fun `slugCases`() {
        for (case in cases("slugCases")) {
            assertEquals(case.string("name"), case.string("expected"), TeamSetup.slugPreview(case.string("input")))
        }
    }

    @Test
    fun `copyFromCases`() {
        for (case in cases("copyFromCases")) {
            val got = TeamSetup.offersCopyFrom(
                case.getValue("linkedRepositories").jsonPrimitive.int,
                case.getValue("sharedDevices").jsonPrimitive.int,
            )
            assertEquals(case.string("name"), case.bool("expected"), got)
        }
    }

    @Test
    fun `emailCases`() {
        for (case in cases("emailCases")) {
            val got = TeamSetup.parseInviteEmails(case.string("input"), case.getValue("existing").strings())
            assertEquals(case.string("name"), case.getValue("expected").strings(), got)
        }
    }

    @Test
    fun `labelCases`() {
        for (case in cases("labelCases")) {
            val got = TeamSetup.primaryLabel(step(case.string("step")), case.getValue("count").jsonPrimitive.int)
            assertEquals(case.string("name"), case.string("expected"), got)
        }
    }

    @Test
    fun `peopleNavCases`() {
        for (case in cases("peopleNavCases")) {
            val expected = case.getValue("expected").jsonObject
            val got = TeamSetup.peopleNav(case.getValue("count").jsonPrimitive.int, case.bool("linkCopied"))
            assertEquals(case.string("name"), TeamSetup.PeopleNav(expected.getValue("primary").jsonPrimitive.contentOrNull, expected.bool("skip")), got)
        }
    }

    @Test
    fun `deviceCases`() {
        for (case in cases("deviceCases")) {
            val devices = case.getValue("devices").jsonArray.map { it.jsonObject }.map { d ->
                TeamSetup.Device(
                    deviceId = d.string("deviceId"),
                    label = d.string("label"),
                    kind = d.string("kind"),
                    platform = d.stringOrNull("platform"),
                    online = d.bool("online"),
                    sharedTeamIds = d.getValue("sharedTeamIds").strings(),
                    sandbox = d.bool("sandbox"),
                    sandboxDecided = d.bool("sandboxDecided"),
                    sandboxReady = d.bool("sandboxReady"),
                )
            }
            val got = TeamSetup.deviceRows(
                teamId = case.string("teamId"),
                sourceTeamId = case.stringOrNull("sourceTeamId"),
                devices = devices,
                ticked = case["ticked"]?.takeIf { it != JsonNull }?.strings(),
            )
            val want = case.getValue("expected").jsonArray.map { it.jsonObject }.map { e ->
                TeamSetup.DeviceRow(e.string("deviceId"), e.bool("checked"), e.stringOrNull("badge"))
            }
            assertEquals(case.string("name"), want, got)
        }
    }

    @Test
    fun `doneCases`() {
        for (case in cases("doneCases")) {
            val r = case.getValue("result").jsonObject
            val board = (r["board"] as? JsonObject)?.let { TeamSetup.Result.Board(it.string("prefix"), it.stringOrNull("repository")) }
            val result = TeamSetup.Result(
                team = r.string("team"),
                board = board,
                invites = r.getValue("invites").jsonPrimitive.int,
                devices = r.getValue("devices").jsonArray.map { it.jsonObject }.map {
                    TeamSetup.Result.SharedDevice(it.string("label"), it.stringOrNull("badge"))
                },
            )
            val want = case.getValue("expected").jsonArray.map { it.jsonObject }.map {
                TeamSetup.DoneRow(it.string("title"), it.stringOrNull("subtitle"))
            }
            assertEquals(case.string("name"), want, TeamSetup.doneRows(entry(case.string("entry")), result))
        }
    }

    @Test
    fun `steps, stepper and skippable are the fixture's`() {
        val steps = fixture.getValue("steps").jsonObject
        val stepper = fixture.getValue("stepper").jsonObject
        assertEquals(TeamSetup.Entry.entries.map { it.wire }.toSet(), steps.keys)
        for (e in TeamSetup.Entry.entries) {
            assertEquals(e.wire, steps.getValue(e.wire).strings(), TeamSetup.steps(e).map { it.wire })
            assertEquals(e.wire, stepper.getValue(e.wire).strings(), TeamSetup.stepperSteps(e).map { it.wire })
        }
        assertEquals(fixture.getValue("skippable").strings(), TeamSetup.SKIPPABLE.map { it.wire })
    }

    @Test
    fun `sizes and test ids are the fixture's`() {
        val frame = fixture.getValue("frame").jsonObject
        assertEquals(frame.getValue("maxWidth").jsonPrimitive.int, TeamSetup.MAX_WIDTH)
        assertEquals(frame.getValue("phonePadding").jsonPrimitive.int, TeamSetup.PHONE_PADDING)
        assertEquals(fixture.getValue("maxSuggestions").jsonPrimitive.int, TeamSetup.MAX_SUGGESTIONS)
        assertEquals(fixture.getValue("teamImage").jsonObject.getValue("markSize").jsonPrimitive.int, TeamSetup.MARK_SIZE)
        val ids = buildJsonObject {
            put("frame", TeamSetup.TestIds.FRAME)
            put("stepper", TeamSetup.TestIds.STEPPER)
            put("advance", TeamSetup.TestIds.ADVANCE)
            put("skip", TeamSetup.TestIds.SKIP)
            put("back", TeamSetup.TestIds.BACK)
            put("close", TeamSetup.TestIds.CLOSE)
        }
        assertEquals(fixture.getValue("testIds"), ids)
    }

    @Test
    fun `the copy is the fixture's, whole`() {
        val copy = buildJsonObject {
            put("stepLabels", buildJsonObject {
                for (s in listOf(TeamSetup.Step.Team, TeamSetup.Step.Board, TeamSetup.Step.People, TeamSetup.Step.Devices, TeamSetup.Step.Join)) {
                    put(s.wire, Copy.stepLabel(s))
                }
            })
            put("progress", Copy.PROGRESS)
            put("skip", Copy.SKIP)
            put("continue", Copy.CONTINUE)
            put("back", Copy.BACK)
            put("close", Copy.CLOSE)
            put("signedIn", Copy.SIGNED_IN)
            put("signOut", Copy.SIGN_OUT)
            put("welcome", buildJsonObject {
                put("title", Copy.Welcome.TITLE)
                put("create", Copy.Welcome.CREATE)
                put("createHint", Copy.Welcome.CREATE_HINT)
                put("join", Copy.Welcome.JOIN)
                put("joinHint", Copy.Welcome.JOIN_HINT)
            })
            put("team", buildJsonObject {
                put("title", Copy.Team.TITLE)
                put("newTitle", Copy.Team.NEW_TITLE)
                put("name", Copy.Team.NAME)
                put("namePlaceholder", Copy.Team.NAME_PLACEHOLDER)
                put("image", Copy.Team.IMAGE)
                put("copyFrom", Copy.Team.COPY_FROM)
                put("copyFromHint", Copy.Team.COPY_FROM_HINT)
                put("create", Copy.Team.CREATE)
            })
            put("board", buildJsonObject {
                put("title", Copy.Board.TITLE)
                put("subtitle", Copy.Board.SUBTITLE)
                put("repo", Copy.Board.REPO)
                put("repoUse", Copy.Board.REPO_USE)
                put("repoHosted", Copy.Board.REPO_HOSTED)
                put("repoGithub", Copy.Board.REPO_GITHUB)
                put("repoNone", Copy.Board.REPO_NONE)
                put("create", Copy.Board.CREATE)
            })
            put("people", buildJsonObject {
                put("title", Copy.People.TITLE)
                put("subtitle", Copy.People.SUBTITLE)
                put("emails", Copy.People.EMAILS)
                put("emailsPlaceholder", Copy.People.EMAILS_PLACEHOLDER)
                put("suggestions", Copy.People.SUGGESTIONS)
                put("link", Copy.People.LINK)
                put("generate", Copy.People.GENERATE)
                put("copy", Copy.People.COPY)
                put("copied", Copy.People.COPIED)
                put("sendOne", Copy.People.SEND_ONE)
                put("sendMany", Copy.People.SEND_MANY)
            })
            put("devices", buildJsonObject {
                put("title", Copy.Devices.TITLE)
                put("shareTitle", Copy.Devices.SHARE_TITLE)
                put("yours", Copy.Devices.YOURS)
                put("none", Copy.Devices.NONE)
                put("sandboxTitle", Copy.Devices.SANDBOX_TITLE)
                put("sandboxBody", Copy.Devices.SANDBOX_BODY)
                put("shareOne", Copy.Devices.SHARE_ONE)
                put("shareMany", Copy.Devices.SHARE_MANY)
            })
            put("done", buildJsonObject {
                put("title", Copy.Done.TITLE)
                put("setUp", Copy.Done.SET_UP)
                put("next", Copy.Done.NEXT)
                put("open", Copy.Done.OPEN)
                put("board", Copy.Done.BOARD)
                put("invitesOne", Copy.Done.INVITES_ONE)
                put("invitesMany", Copy.Done.INVITES_MANY)
                put("devicesOne", Copy.Done.DEVICES_ONE)
                put("devicesMany", Copy.Done.DEVICES_MANY)
                put("sandboxed", Copy.Done.SANDBOXED)
                put("joined", Copy.Done.JOINED)
            })
            put("join", buildJsonObject {
                put("title", Copy.Join.TITLE)
                put("invitedBy", Copy.Join.INVITED_BY)
                put("accept", Copy.Join.ACCEPT)
                put("expired", Copy.Join.EXPIRED)
                put("used", Copy.Join.USED)
                put("link", Copy.Join.LINK)
                put("linkPlaceholder", Copy.Join.LINK_PLACEHOLDER)
            })
        }
        assertEquals(fixture.getValue("copy"), copy)
    }

    @Test
    fun `progress reads Step n of N and the label`() {
        assertEquals("Step 2 of 4 · Board", Copy.progress(TeamSetup.Entry.First, TeamSetup.Step.Board))
        assertEquals("Step 1 of 2 · Join", Copy.progress(TeamSetup.Entry.Join, TeamSetup.Step.Join))
        assertEquals(null, Copy.progress(TeamSetup.Entry.First, TeamSetup.Step.Welcome))
    }
}

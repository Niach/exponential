package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2362: [CloudDevice] replays packages/domain-contract/fixtures/
 * cloud-device.json (every case list, the constants and the copy) like web,
 * desktop and iOS do.
 */
class CloudDeviceTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("cloud-device.json")).jsonObject

    private fun cases(key: String): List<JsonObject> =
        fixture[key]!!.jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }
    private fun JsonObject.str(key: String) = this[key]!!.jsonPrimitive.content
    private fun JsonObject.strOrNull(key: String): String? = this[key]?.takeIf { it !is JsonNull }?.jsonPrimitive?.content
    private fun JsonObject.bool(key: String) = this[key]!!.jsonPrimitive.boolean
    private fun JsonObject.long(key: String) = this[key]!!.jsonPrimitive.long
    private fun JsonObject.int(key: String) = this[key]!!.jsonPrimitive.int
    private val JsonObject.name get() = str("name")
    private fun JsonElement.obj() = jsonObject

    @Test
    fun `the constants and the copy are the fixture's`() {
        assertEquals(fixture["states"]!!.jsonArray.map { it.jsonPrimitive.content }, CloudDevice.STATES)
        val tiers = fixture["tiers"]!!.jsonObject
        assertEquals(tiers.keys, CloudDevice.TIERS.keys)
        for ((key, t) in CloudDevice.TIERS) {
            val f = tiers[key]!!.jsonObject
            assertEquals(
                CloudDevice.Tier(f.str("label"), f.int("vcpu"), f.int("vcpuBurst"), f.int("ramGb"), f.long("diskGb"), f.long("activeHours"), f.int("sessions"), f.int("egressMbit"), f.long("egressMonthGb")),
                t,
            )
        }
        assertEquals(fixture.int("throttleMbit"), CloudDevice.THROTTLE_MBIT)
        assertEquals(fixture.long("idleSuspendMinutes"), CloudDevice.IDLE_SUSPEND_MINUTES)
        assertEquals(fixture.int("installTokenMinutes"), CloudDevice.INSTALL_TOKEN_MINUTES)
        assertEquals(fixture.int("hostLostMinutes"), CloudDevice.HOST_LOST_MINUTES)
        assertEquals(fixture["restoreRetry"]!!.jsonObject["backoffMinutes"]!!.jsonArray.map { it.jsonPrimitive.int }, CloudDevice.RESTORE_BACKOFF_MINUTES)
        fun table(key: String) = fixture[key]!!.jsonObject.mapValues { (_, v) -> v.jsonArray.map { it.jsonPrimitive.content } }
        assertEquals(table("actions"), CloudDevice.ACTIONS)
        assertEquals(table("bootsFrom"), CloudDevice.BOOTS_FROM)
        assertEquals(fixture["actionTargets"]!!.jsonObject.mapValues { it.value.jsonPrimitive.content }, CloudDevice.ACTION_TARGETS)
        assertEquals(
            fixture["transitions"]!!.jsonObject.mapValues { (_, v) -> v.jsonObject.mapValues { it.value.jsonPrimitive.content } },
            CloudDevice.TRANSITIONS,
        )
        assertEquals(
            fixture["refusals"]!!.jsonObject.mapValues { (_, v) -> CloudDevice.Refusal(v.obj().str("code"), v.obj().str("copy")) },
            CloudDevice.REFUSALS,
        )
        assertEquals(fixture["wakeTriggers"]!!.jsonArray.map { it.jsonPrimitive.content }, CloudDevice.WAKE_TRIGGERS)
        assertEquals(fixture["createSteps"]!!.jsonArray.map { CloudDevice.Step(it.obj().str("key"), it.obj().str("label")) }, CloudDevice.CREATE_STEPS)
        assertEquals(
            fixture["menu"]!!.jsonArray.map { CloudDevice.MenuSpec(it.obj().str("key"), it.obj().str("label"), it.obj().bool("destructive")) },
            CloudDevice.MENU,
        )
        assertEquals(
            fixture["badges"]!!.jsonObject.mapValues { (_, v) -> CloudDevice.Badge(v.obj().str("label"), v.obj().str("tone")) },
            CloudDevice.BADGES,
        )
        assertEquals(fixture["kindIcons"]!!.jsonObject.mapValues { it.value.jsonPrimitive.content }, CloudDevice.KIND_ICONS)
        val c = CloudDevice.Copy
        val mine = mapOf(
            "title" to c.TITLE, "usage" to c.USAGE, "activeHours" to c.ACTIVE_HOURS, "disk" to c.DISK, "sessions" to c.SESSIONS,
            "hoursValue" to c.HOURS_VALUE, "diskValue" to c.DISK_VALUE, "sessionsValue" to c.SESSIONS_VALUE,
            "hoursUsedUp" to c.HOURS_USED_UP, "upgrade" to c.UPGRADE, "ownAccount" to c.OWN_ACCOUNT, "queued" to c.QUEUED,
            "resetTitle" to c.RESET_TITLE, "resetBody" to c.RESET_BODY, "resetConfirm" to c.RESET_CONFIRM,
            "deleteTitle" to c.DELETE_TITLE, "deleteBody" to c.DELETE_BODY, "deleteConfirm" to c.DELETE_CONFIRM,
            "create" to c.CREATE, "tierSpec" to c.TIER_SPEC, "firstPrompt" to c.FIRST_PROMPT,
        )
        assertEquals(fixture["copy"]!!.jsonObject.mapValues { it.value.jsonPrimitive.content }, mine)
        assertTrue("cloud" in DomainContract.deviceKindValues)
        assertEquals(fixture.str("defaultTier"), CloudDevice.DEFAULT_TIER)
        val starter = fixture["starter"]!!.jsonObject
        assertEquals(CloudDevice.Starter(starter.str("name"), starter.str("defaultBranch"), starter.str("remote")), CloudDevice.STARTER)
        val specimen = fixture["specimen"]!!.jsonObject
        assertEquals(specimen.str("starterRemote"), CloudDevice.Specimen.starterRemote)
        assertEquals(specimen.keys.filter { it != "starterRemote" }, CloudDevice.Specimen.all.keys.toList())
        for ((key, view) in CloudDevice.Specimen.all) {
            val v = specimen[key]!!.takeIf { it !is JsonNull }?.jsonObject
            val want = v?.let {
                CloudDevice.View(it.str("tier"), it.str("state"), it.bool("queued"), it.strOrNull("step"), it.long("activeSeconds"), it.long("diskBytes"), it.int("busySessions"), it.str("periodEnd"))
            }
            assertEquals(key, want, view)
        }
    }

    @Test
    fun tierRowCases() {
        for (c in cases("tierRowCases")) {
            val want = c["expected"]!!.jsonArray.map {
                val r = it.obj()
                CloudDevice.TierRow(r.str("key"), r.str("label"), r.str("spec"), r.bool("selected"))
            }
            assertEquals(c.name, want, CloudDevice.tierRows(c.strOrNull("selected")))
        }
    }

    @Test
    fun cardCases() {
        for (c in cases("cardCases")) assertEquals(c.name, c.str("expected"), CloudDevice.createCard(c.strOrNull("state"), c.strOrNull("step"), c.bool("firstPrompt")))
    }

    @Test
    fun firstPromptCases() {
        for (c in cases("firstPromptCases")) assertEquals(c.name, c.bool("expected"), CloudDevice.firstPrompt(c.strOrNull("starterRepositoryId"), c.int("sessions")))
    }

    @Test
    fun stepCases() {
        for (c in cases("stepCases")) assertEquals(c.name, c.strOrNull("expected"), CloudDevice.nextStep(c.strOrNull("step"), c.str("event"), c.bool("starterTeam")))
    }

    @Test
    fun starterCases() {
        for (c in cases("starterCases")) assertEquals(c.name, c.str("expected"), CloudDevice.starterRemote(c.str("team")))
    }

    @Test
    fun planCases() {
        for (c in cases("planCases")) assertEquals(c.name, c.bool("expected"), CloudDevice.planStep(c.bool("entitled"), c.bool("trialOffered")))
    }

    @Test
    fun loginCases() {
        for (c in cases("loginCases")) assertEquals(c.name, c.bool("expected"), CloudDevice.loginReachable(c.bool("online"), c.strOrNull("cloudState")))
    }

    @Test
    fun transitionCases() {
        for (c in cases("transitionCases")) assertEquals(c.name, c.strOrNull("expected"), CloudDevice.transition(c.str("state"), c.str("event")))
    }

    @Test
    fun restoreCases() {
        for (c in cases("restoreCases")) {
            val e = c["expected"]!!.jsonObject
            val after = e["afterMinutes"]!!.takeIf { it !is JsonNull }?.jsonPrimitive?.int
            assertEquals(c.name, CloudDevice.RestoreVerdict(e.str("verdict"), after), CloudDevice.restoreRetry(c.int("failures")))
        }
    }

    @Test
    fun actionCases() {
        for (c in cases("actionCases")) {
            val input = CloudDevice.ActionInput(
                c.str("action"), c.str("caller"), c.strOrNull("state"), c.bool("entitled"), c.bool("hoursLeft"), c.bool("capacity"), c.str("periodEnd"),
            )
            val e = c["expected"]!!.jsonObject
            val want = if (e.bool("ok")) CloudDevice.ActionResult.Ok(e.str("state"), e.bool("queued"))
            else CloudDevice.ActionResult.Refused(e.str("refusal"), e.str("code"), e.str("message"))
            assertEquals(c.name, want, CloudDevice.cloudAction(input))
        }
    }

    @Test
    fun wakeCases() {
        for (c in cases("wakeCases")) assertEquals(c.name, c.bool("expected"), CloudDevice.wakes(c.str("trigger")))
    }

    @Test
    fun suspendCases() {
        for (c in cases("suspendCases")) {
            val got = CloudDevice.suspendDue(c.str("state"), c.str("tier"), c.int("busySessions"), c.str("lastActiveAt"), c.str("now"), c.long("activeSeconds"))
            assertEquals(c.name, c.strOrNull("expected"), got)
        }
    }

    @Test
    fun sessionCases() {
        for (c in cases("sessionCases")) assertEquals(c.name, c.str("expected"), CloudDevice.sessionStart(c.str("tier"), c.int("busySessions")))
    }

    @Test
    fun activeCases() {
        for (c in cases("activeCases")) {
            val spans = c["spans"]!!.jsonArray.map { CloudDevice.Span(it.obj().str("state"), it.obj().str("from"), it.obj().strOrNull("to")) }
            assertEquals(c.name, c.long("expected"), CloudDevice.activeSeconds(spans, c.str("periodStart"), c.str("now")))
        }
    }

    @Test
    fun periodAndLabelCases() {
        for (c in cases("periodCases")) assertEquals(c.name, c.str("expected"), CloudDevice.periodEnd(c.str("periodStart")))
        for (c in cases("labelCases")) assertEquals(c.name, c.str("expected"), CloudDevice.resetsLabel(c.str("date")))
    }

    @Test
    fun egressCases() {
        for (c in cases("egressCases")) assertEquals(c.name, c.int("expected"), CloudDevice.egressMbit(c.str("tier"), c.long("bytes")))
    }

    @Test
    fun usageCases() {
        for (c in cases("usageCases")) {
            val want = c["expected"]!!.jsonArray.map {
                val r = it.obj()
                CloudDevice.UsageRow(r.str("key"), r.str("label"), r.str("value"), r["fraction"]!!.jsonPrimitive.double, r.str("tone"))
            }
            assertEquals(c.name, want, CloudDevice.usageRows(c.str("tier"), c.long("activeSeconds"), c.long("diskBytes"), c.int("busySessions")))
        }
    }

    @Test
    fun alertCases() {
        for (c in cases("alertCases")) {
            val e = c["expected"]!!.takeIf { it !is JsonNull }?.jsonObject
            val want = e?.let {
                CloudDevice.LimitAlert(it.str("title"), it["actions"]!!.jsonArray.map { a -> CloudDevice.AlertAction(a.obj().str("key"), a.obj().str("label")) })
            }
            assertEquals(c.name, want, CloudDevice.limitAlert(c.str("tier"), c.long("activeSeconds"), c.str("periodEnd")))
        }
    }

    @Test
    fun badgeCases() {
        for (c in cases("badgeCases")) {
            val e = c["expected"]!!.takeIf { it !is JsonNull }?.jsonObject
            assertEquals(c.name, e?.let { CloudDevice.Badge(it.str("label"), it.str("tone")) }, CloudDevice.stateBadge(c.str("state"), c.bool("queued")))
        }
    }

    @Test
    fun progressCases() {
        for (c in cases("progressCases")) {
            val e = c["expected"]!!.jsonObject
            val want = CloudDevice.CreateProgress(
                e["value"]!!.jsonPrimitive.double,
                e["steps"]!!.jsonArray.map { val s = it.obj(); CloudDevice.ProgressStep(s.str("key"), s.str("label"), s.str("status"), s.strOrNull("detail")) },
            )
            assertEquals(c.name, want, CloudDevice.createProgress(c.str("state"), c.strOrNull("step"), c.bool("queued")))
        }
    }

    @Test
    fun menuCases() {
        for (c in cases("menuCases")) {
            val want = c["expected"]!!.jsonArray.map {
                val m = it.obj()
                CloudDevice.MenuItem(m.str("key"), m.str("label"), m.bool("destructive"), m.bool("enabled"))
            }
            assertEquals(c.name, want, CloudDevice.menuItems(c.str("state")))
        }
    }

    @Test
    fun kindCases() {
        for (c in cases("kindCases")) assertEquals(c.name, c.str("expected"), CloudDevice.kindIcon(c.str("kind")))
    }

    @Test
    fun sessionAlertCases() {
        for (c in cases("sessionAlertCases")) {
            val cloud = c["cloud"]!!.takeIf { it !is JsonNull }?.jsonObject?.let {
                CloudDevice.CloudLimitInput(it.str("tier"), it.long("activeSeconds"), it.str("periodEnd"))
            }
            val e = c["expected"]!!.jsonObject
            val want = CloudDevice.SessionAlert(e.strOrNull("alert"), e.bool("sendDisabled"))
            assertEquals(c.name, want, CloudDevice.sessionAlert(cloud, c.bool("weeklyAlert")))
        }
    }

    @Test
    fun presenceCases() {
        for (c in cases("presenceCases")) {
            val cloud = c["cloud"]!!.takeIf { it !is JsonNull }?.jsonObject?.let {
                CloudDevice.CloudPresenceInput(it.str("state"), it.bool("queued"))
            }
            val e = c["expected"]!!.jsonObject
            val badge = e["badge"]!!.takeIf { it !is JsonNull }?.jsonObject?.let { CloudDevice.Badge(it.str("label"), it.str("tone")) }
            val want = CloudDevice.Presence(e.bool("online"), e.bool("muted"), badge, e.bool("pickable"))
            assertEquals(c.name, want, CloudDevice.devicePresence(c.bool("online"), cloud))
        }
    }
}

package com.exponential.app.data.phonerunner

import at.exponential.phonerunner.ffi.HoldReason
import at.exponential.phonerunner.ffi.LocalModelInfo
import at.exponential.phonerunner.ffi.ModelStatus
import at.exponential.phonerunner.ffi.PhoneConditions
import at.exponential.phonerunner.ffi.Thermal
import at.exponential.phonerunner.ffi.holdReason
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2746: the host's pure parts against packages/domain-contract/fixtures/phone-runner.json. */
class PhoneRunnerTest {
    private val fixture: JsonObject = run {
        val path = System.getProperty("exponential.phoneRunner.fixture")
            ?: error("exponential.phoneRunner.fixture is not set (app/build.gradle.kts)")
        Json.parseToJsonElement(File(path).readText()).jsonObject
    }
    private val copy = fixture.getValue("copy").jsonObject
    private val statusCopy = fixture.getValue("statusCopy").jsonObject

    private fun str(o: JsonObject, key: String) = o.getValue(key).jsonPrimitive.content

    private fun hold(name: String): HoldReason = when (name) {
        "off" -> HoldReason.OFF
        "notCharging" -> HoldReason.NOT_CHARGING
        "lowBattery" -> HoldReason.LOW_BATTERY
        "lowPower" -> HoldReason.LOW_POWER
        "tooHot" -> HoldReason.TOO_HOT
        else -> error("unknown hold $name")
    }

    private fun model(id: String, status: ModelStatus, recommended: Boolean = false) =
        LocalModelInfo(id, id, "Apache-2.0", 1_000_000uL, status, consented = true, recommended = recommended)

    @Test
    fun theCopyAndDefaultsAreTheFixtures() {
        assertEquals(str(copy, "section"), PhoneRunnerCopy.SECTION)
        assertEquals(str(copy, "run"), PhoneRunnerCopy.RUN)
        assertEquals(str(copy, "status"), PhoneRunnerCopy.STATUS)
        assertEquals(str(copy, "limits"), PhoneRunnerCopy.LIMITS)
        assertEquals(str(copy, "onlyWhileCharging"), PhoneRunnerCopy.ONLY_WHILE_CHARGING)
        assertEquals(str(copy, "pauseWhenHot"), PhoneRunnerCopy.PAUSE_WHEN_HOT)
        assertEquals(str(copy, "stopBelow"), PhoneRunnerCopy.STOP_BELOW)
        assertEquals(str(copy, "never"), PhoneRunnerCopy.NEVER)
        assertEquals(str(copy, "percent"), PhoneRunnerCopy.PERCENT)
        assertEquals(str(copy, "consentTitle"), PhoneRunnerCopy.CONSENT_TITLE)
        assertEquals(str(copy, "consentBody"), PhoneRunnerCopy.CONSENT_BODY)
        assertEquals(str(copy, "consentConfirm"), PhoneRunnerCopy.CONSENT_CONFIRM)
        assertEquals(str(copy, "consentCancel"), PhoneRunnerCopy.CONSENT_CANCEL)
        assertEquals(str(copy, "failed"), PhoneRunnerCopy.FAILED)
        assertEquals(str(copy, "notification"), PhoneRunnerCopy.NOTIFICATION)
        assertEquals(fixture.getValue("heartbeatSeconds").jsonPrimitive.int.toLong(), PhoneRunnerCopy.HEARTBEAT_SECONDS)
        assertEquals(fixture.getValue("stopBelowOptions").jsonArray.map { it.jsonPrimitive.int }, PhoneRunnerCopy.STOP_BELOW_OPTIONS)
        val defaults = fixture.getValue("defaults").jsonObject
        assertEquals(defaults.getValue("enabled").jsonPrimitive.boolean, PhoneRunnerCopy.Defaults.ENABLED)
        assertEquals(defaults.getValue("onlyWhileCharging").jsonPrimitive.boolean, PhoneRunnerCopy.Defaults.ONLY_WHILE_CHARGING)
        assertEquals(defaults.getValue("minBatteryPercent").jsonPrimitive.int, PhoneRunnerCopy.Defaults.MIN_BATTERY_PERCENT)
        assertEquals(defaults.getValue("pauseWhenHot").jsonPrimitive.boolean, PhoneRunnerCopy.Defaults.PAUSE_WHEN_HOT)
        val doctor = fixture.getValue("doctor").jsonObject
        assertEquals(str(doctor, "group"), PhoneRunnerCopy.Doctor.GROUP)
        assertEquals(str(doctor, "groupLabel"), PhoneRunnerCopy.Doctor.GROUP_LABEL)
        assertEquals(str(doctor, "key"), PhoneRunnerCopy.Doctor.KEY)
        assertEquals(str(doctor, "label"), PhoneRunnerCopy.Doctor.LABEL)
        assertEquals(str(statusCopy, "off"), PhoneRunnerCopy.Status.OFF)
        assertEquals(str(statusCopy, "noModel"), PhoneRunnerCopy.Status.NO_MODEL)
        assertEquals(str(statusCopy, "ready"), PhoneRunnerCopy.Status.READY)
        assertEquals(str(statusCopy, "running"), PhoneRunnerCopy.Status.RUNNING)
        for ((name, line) in statusCopy.getValue("holds").jsonObject) {
            assertEquals(line.jsonPrimitive.content, PhoneRunnerCopy.Status.HOLDS.getValue(hold(name)))
        }
    }

    @Test
    fun theStatusLineReadsTheHold() {
        assertEquals("Off", PhoneRunnerPayloads.statusLine(enabled = false, hasModel = true, running = false, hold = HoldReason.OFF))
        assertEquals("No model", PhoneRunnerPayloads.statusLine(enabled = true, hasModel = false, running = false, hold = null))
        assertEquals("Ready", PhoneRunnerPayloads.statusLine(enabled = true, hasModel = true, running = false, hold = null))
        assertEquals("Paused: too hot", PhoneRunnerPayloads.statusLine(enabled = true, hasModel = true, running = false, hold = HoldReason.TOO_HOT))
        assertEquals("Paused: not charging", PhoneRunnerPayloads.statusLine(enabled = true, hasModel = true, running = false, hold = HoldReason.NOT_CHARGING))
        // A held phone finishes the turn it runs.
        assertEquals("Running", PhoneRunnerPayloads.statusLine(enabled = true, hasModel = true, running = true, hold = HoldReason.LOW_BATTERY))
    }

    /** The fixture's `holdCases` through the core (the host lib), then the status line. */
    @Test
    fun theHoldCasesReachTheStatusLine() {
        for (case in fixture.getValue("holdCases").jsonArray.map { it.jsonObject }) {
            val l = case.getValue("limits").jsonObject
            val c = case.getValue("conditions").jsonObject
            val limits = PhoneRunnerPayloads.limits(
                l.getValue("enabled").jsonPrimitive.boolean,
                l.getValue("onlyWhileCharging").jsonPrimitive.boolean,
                l.getValue("minBatteryPercent").jsonPrimitive.int,
                l.getValue("pauseWhenHot").jsonPrimitive.boolean,
            )
            val conditions = PhoneConditions(
                charging = c.getValue("charging").jsonPrimitive.boolean,
                batteryPercent = c.getValue("batteryPercent").jsonPrimitive.int.toUByte(),
                lowPower = c.getValue("lowPower").jsonPrimitive.boolean,
                thermal = Thermal.valueOf(c.getValue("thermal").jsonPrimitive.content.uppercase()),
            )
            val expected = (case.getValue("expected") as? JsonPrimitive)?.takeIf { it !is JsonNull }?.content?.let(::hold)
            val got = holdReason(limits, conditions)
            assertEquals(case.getValue("name").jsonPrimitive.content, expected, got)
            val line = PhoneRunnerPayloads.statusLine(limits.enabled, hasModel = true, running = false, hold = got)
            assertEquals(expected?.let { str(statusCopy.getValue("holds").jsonObject, case.getValue("expected").jsonPrimitive.content) } ?: "Ready", line)
        }
    }

    @Test
    fun theDoctorItemSaysTheStatus() {
        val item = PhoneRunnerPayloads.doctorItem(enabled = true, hasModel = true, running = false, hold = HoldReason.LOW_POWER)
        assertEquals("local", str(item, "key"))
        assertEquals("phone", str(item, "group"))
        assertEquals("On-device model", str(item, "label"))
        assertEquals("off", str(item, "state"))
        assertEquals("Paused: Low Power Mode", str(item, "detail"))
        assertEquals("ok", str(PhoneRunnerPayloads.doctorItem(true, true, false, null), "state"))
        assertEquals("missing", str(PhoneRunnerPayloads.doctorItem(true, false, false, null), "state"))
        assertEquals("No model", str(PhoneRunnerPayloads.doctorItem(true, false, false, null), "detail"))
        val doctor = PhoneRunnerPayloads.doctor("2026-12-13T10:00:00Z", item)
        assertEquals(listOf(item), doctor.getValue("items").jsonArray.toList())
    }

    @Test
    fun theRegisterAdvertisesTheLocalAgentOnlyWithAModel() {
        val doctor = PhoneRunnerPayloads.doctor("2026-12-13T10:00:00Z", PhoneRunnerPayloads.doctorItem(true, false, false, null))
        val models = PhoneRunnerPayloads.modelsJson("""{"dir":"","hardware":{"ramMb":8000},"items":[]}""")
        val none = PhoneRunnerPayloads.register("android-1", "Pixel 9", "0.14.178", launch = true, hasModel = false, doctor = doctor, models = models)
        assertEquals("android-1", str(none, "deviceId"))
        assertEquals("Pixel 9", str(none, "label"))
        assertEquals("phone", str(none, "kind"))
        assertEquals("android", str(none, "platform"))
        assertEquals(JsonArray(emptyList()), none.getValue("agents"))
        assertEquals(listOf("local-model"), none.getValue("caps").jsonArray.map { it.jsonPrimitive.content })
        assertEquals("0.14.178", str(none, "version"))
        assertTrue(none.getValue("launch").jsonPrimitive.boolean)
        assertEquals(doctor, none.getValue("doctor"))
        assertEquals(models, none.getValue("models"))
        val ready = PhoneRunnerPayloads.register("android-1", "", null, launch = false, hasModel = true, doctor = doctor, models = null)
        assertEquals(listOf("local"), ready.getValue("agents").jsonArray.map { it.jsonPrimitive.content })
        assertFalse(ready.getValue("launch").jsonPrimitive.boolean)
        assertFalse("version" in ready)
        assertFalse("models" in ready)
        assertEquals("Android", str(ready, "label"))
    }

    @Test
    fun theHeartbeatSendsANullDefaultsStamp() {
        val doctor = PhoneRunnerPayloads.doctor("t", PhoneRunnerPayloads.doctorItem(true, true, true, null))
        val beat = PhoneRunnerPayloads.heartbeat("android-1", listOf("s-1"), doctor, null)
        assertEquals(JsonNull, beat.getValue("defaultsSyncedAt"))
        assertEquals(1, beat.getValue("activeSessions").jsonPrimitive.int)
        assertEquals(listOf("s-1"), beat.getValue("liveSessionIds").jsonArray.map { it.jsonPrimitive.content })
        // The app's Json drops null PROPERTIES, never a JsonNull inside a JsonObject.
        val wire = Json { explicitNulls = false; encodeDefaults = true }.encodeToString(JsonObject.serializer(), beat)
        assertTrue(wire, wire.contains("\"defaultsSyncedAt\":null"))
    }

    @Test
    fun thermalFoldsToFourLevels() {
        assertEquals(Thermal.NOMINAL, PhoneRunnerPayloads.thermal(0))
        assertEquals(Thermal.FAIR, PhoneRunnerPayloads.thermal(1))
        assertEquals(Thermal.FAIR, PhoneRunnerPayloads.thermal(2))
        assertEquals(Thermal.SERIOUS, PhoneRunnerPayloads.thermal(3))
        assertEquals(Thermal.CRITICAL, PhoneRunnerPayloads.thermal(4))
        assertEquals(Thermal.CRITICAL, PhoneRunnerPayloads.thermal(6))
    }

    @Test
    fun theModelOfATurn() {
        val models = listOf(
            model("qwen3.5-2b", ModelStatus.Absent, recommended = true),
            model("qwen3.5-0.8b", ModelStatus.Ready),
        )
        assertEquals("qwen3.5-0.8b", PhoneRunnerPayloads.pickModel("qwen3.5-2b", null, models))
        assertEquals("qwen3.5-0.8b", PhoneRunnerPayloads.pickModel(null, "qwen3.5-2b", models))
        assertNull(PhoneRunnerPayloads.pickModel(null, null, models.map { it.copy(status = ModelStatus.Absent) }))
        val both = models.map { it.copy(status = ModelStatus.Ready) }
        assertEquals("qwen3.5-0.8b", PhoneRunnerPayloads.pickModel("qwen3.5-0.8b", "qwen3.5-2b", both))
        assertEquals("qwen3.5-2b", PhoneRunnerPayloads.pickModel(null, null, both))
        assertTrue(PhoneRunnerPayloads.hasModel(models))
        assertEquals("qwen3.5-2b", PhoneRunnerPayloads.modelId("llm.qwen3.5-2b"))
    }

    @Test
    fun stopBelowLabels() {
        assertEquals(listOf("Never", "10 %", "20 %", "30 %"), PhoneRunnerCopy.STOP_BELOW_OPTIONS.map(PhoneRunnerCopy::stopBelowLabel))
    }

    @Test
    fun aLineCarriesACardKindOrNone() {
        assertNull(PhoneRunnerHost.cardKind(null))
        assertNull(PhoneRunnerHost.cardKind("null"))
        assertEquals("question", PhoneRunnerHost.cardKind("""{"kind":"question"}"""))
        assertEquals("card", PhoneRunnerHost.cardKind("""{"sealed":"x"}"""))
    }
}

package com.exponential.app.data.phonerunner

import at.exponential.phonerunner.ffi.HoldReason
import at.exponential.phonerunner.ffi.LocalModelInfo
import at.exponential.phonerunner.ffi.ModelStatus
import at.exponential.phonerunner.ffi.RunnerLimits
import at.exponential.phonerunner.ffi.Thermal
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * #EXP-2746: packages/domain-contract/fixtures/phone-runner.json, the copy
 * and the defaults the phone shows and sends (PhoneRunnerTest locks them to
 * the fixture). The logic itself (hold, pickup, the models block) is the
 * shared Rust core (`phone-runner-ffi`); this file only holds what the app
 * adds around it.
 */
object PhoneRunnerCopy {
    const val AGENT = "local"
    const val CAP = "local-model"
    const val KIND = "phone"
    const val PLATFORM = "android"
    const val HEARTBEAT_SECONDS = 30L

    const val SECTION = "This phone"
    const val RUN = "Run sessions on this phone"
    const val STATUS = "Status"
    const val LIMITS = "Limits"
    const val ONLY_WHILE_CHARGING = "Only while charging"
    const val PAUSE_WHEN_HOT = "Pause when hot"
    const val STOP_BELOW = "Stop below"
    const val NEVER = "Never"
    const val PERCENT = "{percent} %"
    const val CONSENT_TITLE = "Download {name}?"
    const val CONSENT_BODY = "{size} from Hugging Face, licence {licence}. It runs only on this phone."
    const val CONSENT_CONFIRM = "Download"
    const val CONSENT_CANCEL = "Cancel"
    const val FAILED = "The on-device model failed: "
    const val NOTIFICATION = "Running sessions on this phone"

    val STOP_BELOW_OPTIONS = listOf(0, 10, 20, 30)

    object Defaults {
        const val ENABLED = false
        const val ONLY_WHILE_CHARGING = false
        const val MIN_BATTERY_PERCENT = 20
        const val PAUSE_WHEN_HOT = true
    }

    object Doctor {
        const val GROUP = "phone"
        const val GROUP_LABEL = "This phone"
        const val KEY = "local"
        const val LABEL = "On-device model"
    }

    object Status {
        const val OFF = "Off"
        const val NO_MODEL = "No model"
        const val READY = "Ready"
        const val RUNNING = "Running"
        val HOLDS: Map<HoldReason, String> = mapOf(
            HoldReason.OFF to "Off",
            HoldReason.NOT_CHARGING to "Paused: not charging",
            HoldReason.LOW_BATTERY to "Paused: battery low",
            HoldReason.LOW_POWER to "Paused: Low Power Mode",
            HoldReason.TOO_HOT to "Paused: too hot",
        )
    }

    /** `copy.stopBelow`'s option label (0 = `copy.never`). */
    fun stopBelowLabel(percent: Int): String = if (percent <= 0) NEVER else PERCENT.replace("{percent}", "$percent")
}

/** The pure parts of the phone runner host: the status line, the doctor item, the register and heartbeat inputs. */
object PhoneRunnerPayloads {

    /** The limits persisted by [PhoneRunnerSettings] as the core's record. */
    fun limits(enabled: Boolean, onlyWhileCharging: Boolean, minBatteryPercent: Int, pauseWhenHot: Boolean): RunnerLimits =
        RunnerLimits(
            enabled = enabled,
            onlyWhileCharging = onlyWhileCharging,
            minBatteryPercent = minBatteryPercent.coerceIn(0, 100).toUByte(),
            pauseWhenHot = pauseWhenHot,
        )

    /**
     * `PowerManager.currentThermalStatus` folded to the core's four levels:
     * none = nominal, light / moderate = fair, severe = serious, critical
     * and above (emergency, shutdown) = critical.
     */
    fun thermal(status: Int): Thermal = when {
        status <= 0 -> Thermal.NOMINAL
        status <= 2 -> Thermal.FAIR
        status == 3 -> Thermal.SERIOUS
        else -> Thermal.CRITICAL
    }

    /** Whether any model of the catalog is downloaded (the row then advertises the `local` agent). */
    fun hasModel(models: List<LocalModelInfo>): Boolean = models.any { it.status == ModelStatus.Ready }

    /**
     * The status line (`statusCopy`): Off while the switch is off; Running
     * while a turn runs (a hold lets it finish); No model before a download;
     * a hold's own line; else Ready.
     */
    fun statusLine(enabled: Boolean, hasModel: Boolean, running: Boolean, hold: HoldReason?): String = when {
        !enabled -> PhoneRunnerCopy.Status.OFF
        running -> PhoneRunnerCopy.Status.RUNNING
        !hasModel -> PhoneRunnerCopy.Status.NO_MODEL
        hold != null -> PhoneRunnerCopy.Status.HOLDS.getValue(hold)
        else -> PhoneRunnerCopy.Status.READY
    }

    /** The device-doctor state the status maps to (`ok` | `missing` | `off`). */
    fun doctorState(enabled: Boolean, hasModel: Boolean, running: Boolean, hold: HoldReason?): String = when {
        !enabled -> "off"
        running -> "ok"
        !hasModel -> "missing"
        hold != null -> "off"
        else -> "ok"
    }

    /** THE doctor item (`doctor`): its detail reads the status line. */
    fun doctorItem(enabled: Boolean, hasModel: Boolean, running: Boolean, hold: HoldReason?): JsonObject = buildJsonObject {
        put("key", PhoneRunnerCopy.Doctor.KEY)
        put("group", PhoneRunnerCopy.Doctor.GROUP)
        put("label", PhoneRunnerCopy.Doctor.LABEL)
        put("state", doctorState(enabled, hasModel, running, hold))
        put("detail", statusLine(enabled, hasModel, running, hold))
    }

    fun doctor(checkedAt: String, item: JsonObject): JsonObject = buildJsonObject {
        put("checkedAt", checkedAt)
        put("items", JsonArray(listOf(item)))
    }

    /** The `models` block as JSON (models_report's string); an unparseable one = absent. */
    fun modelsJson(report: String?): JsonElement? =
        report?.let { runCatching { kotlinx.serialization.json.Json.parseToJsonElement(it) as? JsonObject }.getOrNull() }

    /** `devices.register` of the phone row: agents `local` only once a model is downloaded. */
    fun register(
        deviceId: String,
        label: String,
        version: String?,
        launch: Boolean,
        hasModel: Boolean,
        doctor: JsonObject,
        models: JsonElement?,
    ): JsonObject = buildJsonObject {
        put("deviceId", deviceId)
        put("label", label.ifBlank { "Android" }.take(255))
        put("kind", PhoneRunnerCopy.KIND)
        put("platform", PhoneRunnerCopy.PLATFORM)
        put("agents", JsonArray(if (hasModel) listOf(JsonPrimitive(PhoneRunnerCopy.AGENT)) else emptyList()))
        put("caps", JsonArray(listOf(JsonPrimitive(PhoneRunnerCopy.CAP))))
        version?.takeIf { it.isNotBlank() }?.let { put("version", it.take(32)) }
        put("launch", launch)
        put("doctor", doctor)
        models?.let { put("models", it) }
    }

    /** `devices.heartbeat`: `defaultsSyncedAt` is required and always null on a phone. */
    fun heartbeat(deviceId: String, running: List<String>, doctor: JsonObject, models: JsonElement?): JsonObject = buildJsonObject {
        put("deviceId", deviceId)
        put("activeSessions", running.size)
        put("defaultsSyncedAt", JsonNull)
        put("liveSessionIds", JsonArray(running.map(::JsonPrimitive)))
        put("doctor", doctor)
        models?.let { put("models", it) }
    }

    /** A `devices.models` item id (`llm.<model>`) back to the catalog id. */
    fun modelId(itemId: String): String = itemId.removePrefix("llm.")

    /**
     * The model a turn runs on: the session's when it is downloaded, else
     * the active one, else any downloaded one (recommended first); null = none.
     */
    fun pickModel(sessionModel: String?, active: String?, models: List<LocalModelInfo>): String? {
        val ready = models.filter { it.status == ModelStatus.Ready }
        return ready.firstOrNull { it.id == sessionModel }?.id
            ?: ready.firstOrNull { it.id == active }?.id
            ?: (ready.filter { it.recommended } + ready).firstOrNull()?.id
    }
}

package com.exponential.app.domain

import com.exponential.app.data.api.AgentAccount
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

/**
 * #EXP-2524 (fixtures/genui-model.json, its `$comment` is the spec): THE
 * genUI model block of a device's settings, a line-for-line port of the TS
 * reference `packages/domain-contract/src/genui-model.ts`
 * (`clampGenuiSettings`, `claudeSignedIn`, `genuiModelView`). The phone is
 * never the device, so the device-side `effectiveGenuiModel` is not mirrored
 * here. `GenuiModelTest` replays `cases`, `clampCases` and `signedInCases`
 * byte for byte and pins the copy below to the fixture.
 */
object GenuiModel {

    /** genui-model.json `cap`: the device reads `genuiModel` and serves `generate_ui`. */
    const val CAP = "genui-model"
    const val ICON = "sparkles"
    const val OFF = "off"
    const val LOCAL_PREFIX = "local:"
    const val LOCAL_ID_PATTERN = "^[a-z0-9][a-z0-9._-]{0,63}$"
    const val FALLBACK_DEFAULT = "haiku"
    /** #EXP-2302: the local model `local` / `local:` alone means. */
    const val LOCAL_DEFAULT = "r6-2b"

    data class Hosted(val value: String, val label: String)

    /** genui-model.json `hosted`, in order. */
    val HOSTED: List<Hosted> = listOf(
        Hosted("haiku", "Claude Haiku"),
        Hosted("sonnet", "Claude Sonnet"),
    )

    data class NoticeCopy(val type: String, val title: String, val message: String)

    /** genui-model.json `copy` (the settings half). */
    object Copy {
        const val TITLE = "genUI"
        const val MODEL = "genUI model"
        const val OFF = "Off"
        const val LOCAL = "{name} · on this device"
        const val FALLBACK = "If it's unavailable"
        const val FALLBACK_SUBTITLE = "Model busy, not loaded, or a screen fails the checks twice"
        const val REASON_NO_LOGIN = "Sign in to Claude on {device}"
        const val REASON_NOT_DOWNLOADED = "Download in Models"
        val NOTICE_READ_ONLY = NoticeCopy("info", "Only the owner of {device} changes this", "This is what it uses now.")
        val NOTICE_UPDATE = NoticeCopy("warning", "Update {device}", "Its app is too old for a genUI model.")
        val NOTICE_OFFLINE = NoticeCopy("info", "{device} is offline", "Changes apply when it comes online.")
    }

    /** genui-model.json `testIds`. */
    object TestIds {
        const val SECTION = "device-genui"
        const val MODEL = "device-genui-model"
        const val FALLBACK = "device-genui-fallback"
        const val NOTICE = "device-genui-notice"
    }

    // ── storage (`devices.launch_defaults.genuiModel` / `.genuiFallback`) ──

    /** The two keys; a null model = Off, a null fallback = [FALLBACK_DEFAULT]. */
    data class Settings(val genuiModel: String? = null, val genuiFallback: String? = null)

    private val HOSTED_VALUES = HOSTED.map { it.value }
    private val LOCAL_ID = Regex(LOCAL_ID_PATTERN)

    private fun isLocal(value: String): Boolean =
        value.startsWith(LOCAL_PREFIX) && LOCAL_ID.matches(value.removePrefix(LOCAL_PREFIX))

    /** The clamp every reader applies: an unknown model is dropped (= Off,
     *  never stored as `off`), an unknown fallback is dropped (= the default). */
    fun clamp(input: Settings): Settings {
        // #EXP-2302: `local` or `local:` alone = the default local model.
        val model = input.genuiModel?.let { if (it == LOCAL_PREFIX.dropLast(1) || it == LOCAL_PREFIX) "$LOCAL_PREFIX$LOCAL_DEFAULT" else it }
        return Settings(
            genuiModel = model?.takeIf { it in HOSTED_VALUES || isLocal(it) },
            genuiFallback = input.genuiFallback?.takeIf { it == OFF || it in HOSTED_VALUES },
        )
    }

    /** The stored model, [OFF] when absent or unknown. */
    fun modelValue(settings: Settings): String = clamp(settings).genuiModel ?: OFF

    /** The stored fallback, the default when absent or unknown. */
    fun fallbackValue(settings: Settings): String = clamp(settings).genuiFallback ?: FALLBACK_DEFAULT

    // ── the login (`devices.agent_accounts`) ────────────────────────────

    /** `agent_accounts.claude.signedIn` or any of its profiles signed in (raw JSON). */
    fun claudeSignedIn(agentAccounts: JsonElement?): Boolean {
        val claude = (agentAccounts as? JsonObject)?.get("claude") as? JsonObject ?: return false
        fun JsonObject.signedIn() = (this["signedIn"] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.booleanOrNull == true
        if (claude.signedIn()) return true
        return (claude["profiles"] as? JsonArray).orEmpty().any { (it as? JsonObject)?.signedIn() == true }
    }

    /** The same rule over the synced row's decoded accounts. */
    fun claudeSignedIn(agentAccounts: Map<String, AgentAccount>?): Boolean {
        val claude = agentAccounts?.get("claude") ?: return false
        return claude.signedIn || claude.profiles.orEmpty().any { it.signedIn }
    }

    // ── the view ────────────────────────────────────────────────────────

    /** ctx: [local] = the client IS the device, [capable] = caps carry [CAP]. */
    data class Context(
        val settings: Settings,
        val models: DeviceModels.Report?,
        val claudeSignedIn: Boolean,
        val local: Boolean,
        val owner: Boolean,
        val online: Boolean,
        val capable: Boolean,
        val device: String,
        /** #EXP-2302: the owner's other devices (device-models.json ctx.peers). */
        val peers: List<DeviceModels.Peer>? = null,
    )

    data class Choice(val value: String, val label: String, val disabled: Boolean, val description: String?)
    data class Model(val label: String, val value: String, val disabled: Boolean, val options: List<Choice>)
    data class Fallback(
        val title: String,
        val subtitle: String,
        val value: String,
        val disabled: Boolean,
        val options: List<Choice>,
    )

    data class View(
        val title: String,
        val icon: String,
        val notice: NoticeCopy?,
        val model: Model,
        val fallback: Fallback?,
    )

    private fun fill(text: String, device: String) = text.replace("{device}", device)

    private fun hostedChoices(ctx: Context): List<Choice> = HOSTED.map { h ->
        Choice(
            value = h.value,
            label = h.label,
            disabled = !ctx.claudeSignedIn,
            description = if (ctx.claudeSignedIn) null else fill(Copy.REASON_NO_LOGIN, ctx.device),
        )
    }

    private fun localInstalled(state: String) = state == "installed" || state == "bundled"

    private fun notice(ctx: Context): NoticeCopy? {
        if (ctx.local) return null
        val n = when {
            !ctx.owner -> Copy.NOTICE_READ_ONLY
            !ctx.capable -> Copy.NOTICE_UPDATE
            !ctx.online -> Copy.NOTICE_OFFLINE
            else -> null
        } ?: return null
        return NoticeCopy(n.type, fill(n.title, ctx.device), fill(n.message, ctx.device))
    }

    /** #EXP-2524: the genUI block of one device's settings. */
    fun view(ctx: Context): View {
        val disabled = !ctx.local && (!ctx.owner || !ctx.capable)
        val off = Choice(OFF, Copy.OFF, disabled = false, description = null)
        val locals = DeviceModels.items(ctx.models, ctx.owner, ctx.local, ctx.peers).map { it.item }.filter { it.kind == "ui" }.map { item ->
            val ready = localInstalled(item.state)
            Choice(
                value = "$LOCAL_PREFIX${item.id}",
                label = Copy.LOCAL.replace("{name}", item.name),
                disabled = !ready,
                description = if (ready) null else Copy.REASON_NOT_DOWNLOADED,
            )
        }
        val options = listOf(off) + locals + hostedChoices(ctx)
        val stored = modelValue(ctx.settings)
        val value = if (options.any { it.value == stored }) stored else OFF
        return View(
            title = Copy.TITLE,
            icon = ICON,
            notice = notice(ctx),
            model = Model(Copy.MODEL, value, disabled, options),
            fallback = if (value == OFF) {
                null
            } else {
                Fallback(
                    title = Copy.FALLBACK,
                    subtitle = Copy.FALLBACK_SUBTITLE,
                    value = fallbackValue(ctx.settings),
                    disabled = disabled,
                    options = listOf(off) + hostedChoices(ctx),
                )
            },
        )
    }

    // ── JSON (the fixture's shapes) ─────────────────────────────────────

    fun Settings.toJson(): JsonObject = buildJsonObject {
        genuiModel?.let { put("genuiModel", it) }
        genuiFallback?.let { put("genuiFallback", it) }
    }

    private fun List<Choice>.toJson(): JsonArray = JsonArray(
        map { c ->
            buildJsonObject {
                put("value", c.value)
                put("label", c.label)
                put("disabled", c.disabled)
                put("description", c.description?.let(::JsonPrimitive) ?: JsonNull)
            }
        },
    )

    fun View.toJson(): JsonObject = buildJsonObject {
        put("title", title)
        put("icon", icon)
        put(
            "notice",
            notice?.let { n -> buildJsonObject { put("type", n.type); put("title", n.title); put("message", n.message) } } ?: JsonNull,
        )
        putJsonObject("model") {
            put("label", model.label)
            put("value", model.value)
            put("disabled", model.disabled)
            put("options", model.options.toJson())
        }
        put(
            "fallback",
            fallback?.let { f ->
                buildJsonObject {
                    put("title", f.title)
                    put("subtitle", f.subtitle)
                    put("value", f.value)
                    put("disabled", f.disabled)
                    put("options", f.options.toJson())
                }
            } ?: JsonNull,
        )
    }
}

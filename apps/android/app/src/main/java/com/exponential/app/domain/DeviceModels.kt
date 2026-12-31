package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import kotlin.math.floor

/**
 * #EXP-2248 (fixtures/device-models.json, its `$comment` is the spec): THE
 * Models block of a device, a line-for-line port of the TS reference
 * `packages/domain-contract/src/device-models.ts` (`deviceModelsView`).
 * `DeviceModelsTest` replays every fixture case byte for byte and pins the
 * copy below to the fixture. [tree] builds the genUI tree web builds
 * (`apps/web/src/lib/device-models-view.ts`) for the device settings sheet.
 */
object DeviceModels {

    /** device-models.json `cap`: the device advertises the model commands. */
    const val CAP = "models"

    /** device-models.json `commands` (`device_commands.kind` per action). */
    val COMMANDS: Map<String, String> = mapOf(
        "download" to "model_download",
        "retry" to "model_retry",
        "remove" to "model_remove",
        "activate" to "model_activate",
    )

    /** The actions a remote client queues (`devices.modelCommand`). */
    val REMOTE_ACTIONS: Set<String> = COMMANDS.keys

    data class Kind(val kind: String, val icon: String, val tone: String, val managed: Boolean)

    /** device-models.json `kinds`, in order. */
    val KINDS: List<Kind> = listOf(
        Kind("voice", "audio-lines", "primary", true),
        Kind("ui", "sparkles", "info", false),
        Kind("llm", "brain", "warning", false),
        Kind("runtime", "package", "neutral", true),
    )

    /** device-models.json `roleIcons`. */
    val ROLE_ICONS: Map<String, String> = mapOf(
        "stt" to "mic",
        "vad" to "voice-level",
        "tts" to "volume-2",
        "wake" to "ear",
        "runtime" to "package",
        "ui" to "layout-grid",
        "llm" to "cpu",
        "voice" to "audio-lines",
        "uiRuntime" to "package",
    )

    data class ActionCopy(val label: String, val icon: String, val destructive: Boolean)

    /** device-models.json `actions`. */
    val ACTIONS: Map<String, ActionCopy> = mapOf(
        "download" to ActionCopy("Download", "download", false),
        "retry" to ActionCopy("Retry", "refresh-cw", false),
        "activate" to ActionCopy("Make active", "check", false),
        "reveal" to ActionCopy("Show in folder", "folder-open", false),
        "remove" to ActionCopy("Remove", "trash-2", true),
    )

    data class NoticeCopy(val type: String, val title: String, val message: String)

    /** device-models.json `copy`. */
    object Copy {
        const val TITLE = "Models"
        const val REVEAL = "Open folder"
        const val USED = "{size} of models"
        const val RAM = "{gb} GB RAM"
        const val NEEDS_GPU = "GPU {gb} GB"
        const val NEEDS_RAM = "RAM {gb} GB"
        const val PROGRESS = "{received} of {total}"
        const val FAILED = "Download failed"
        const val FAILED_UNKNOWN = "The download stopped. Retry starts it again."
        const val REMOVE_CONFIRM = "Remove {name}? It downloads again when you need it."
        /** #EXP-2302: a peer row's subtitle tail ({device} = the source's label). */
        const val ON_PEER = "on {device}"
        val GROUPS: Map<String, String> = mapOf(
            "voice" to "Voice",
            "ui" to "UI generation",
            "llm" to "Local LLM",
            "runtime" to "Runtimes",
        )
        val ROLES: Map<String, String> = mapOf(
            "stt" to "Speech to text",
            "vad" to "Voice activity",
            "tts" to "Speech",
            "wake" to "Wake word",
            "runtime" to "Speech runtime",
            "uiRuntime" to "UI generation runtime",
        )
        val BADGES: Map<String, String> = mapOf(
            "active" to "Active",
            "installed" to "Installed",
            "bundled" to "Bundled",
            "queued" to "Waiting",
            "absent" to "Not downloaded",
            "unsupported" to "Not on this device",
            "unsupportedGpu" to "Needs a GPU",
            "unknown" to "Unknown",
        )
        val NOTICE_UPDATE = NoticeCopy("warning", "Update {device}", "Its app is too old to manage models from here.")
        val NOTICE_OFFLINE = NoticeCopy("info", "{device} is offline", "This is what it last reported.")
    }

    /** device-models.json `testIds`. */
    object TestIds {
        const val SECTION = "device-models"
        const val ROW = "device-model-{id}"
        const val MENU = "device-model-menu-{id}"
        const val BUTTON = "device-model-button-{id}"
    }

    // ── the report (`devices.models`) ───────────────────────────────────

    data class Needs(val vramMb: Long? = null, val ramMb: Long? = null)

    data class Item(
        val id: String,
        val kind: String,
        val role: String,
        val name: String,
        val version: String? = null,
        val quant: String? = null,
        val bytes: Long,
        val state: String,
        val received: Long? = null,
        val error: String? = null,
        val active: Boolean? = null,
        val needs: Needs? = null,
        /** #EXP-2302: an imported `ui` model's manifest hash (peer rows need it). */
        val sha256: String? = null,
    )

    /** #EXP-2302: where a peer row pulls from (one of the owner's other devices). */
    data class Source(val deviceId: String, val device: String)

    /** #EXP-2302: one of the viewer's OTHER devices of the same owner. */
    data class Peer(val deviceId: String, val device: String, val online: Boolean, val models: Report?)

    /** A report item, or a peer row (state `absent` + its [source]). */
    data class Entry(val item: Item, val source: Source?, val sourceOnline: Boolean = false)

    data class Hardware(val gpu: String? = null, val vramMb: Long? = null, val ramMb: Long? = null)

    data class Report(
        val dir: String,
        val freeBytes: Long? = null,
        val hardware: Hardware? = null,
        val items: List<Item>,
    )

    /** ctx: [local] = the client IS the device, [capable] = caps carry [CAP]. */
    data class Context(
        val local: Boolean,
        val owner: Boolean,
        val online: Boolean,
        val capable: Boolean,
        val device: String,
        /** #EXP-2302: the owner's other devices (used only when [owner]). */
        val peers: List<Peer>? = null,
    )

    // ── the view ────────────────────────────────────────────────────────

    data class MenuItem(val action: String, val label: String, val icon: String, val destructive: Boolean)
    data class Badge(val text: String, val variant: String)
    data class Button(val action: String, val label: String, val icon: String)
    data class Progress(val value: Long, val text: String)
    data class RowAlert(val title: String, val message: String)

    data class Row(
        val id: String,
        val title: String,
        val subtitle: String,
        val icon: String,
        val badge: Badge?,
        val button: Button?,
        val progress: Progress?,
        val alert: RowAlert?,
        val menu: List<MenuItem>,
        /** #EXP-2302: a peer row's source (Download sends `fromDeviceId`), else null. */
        val source: Source? = null,
    )

    data class Group(val kind: String, val title: String, val icon: String, val rows: List<Row>)
    data class Segment(val kind: String, val label: String, val value: Long, val tone: String)
    data class Meter(val label: String, val value: String, val max: Long, val segments: List<Segment>)

    data class View(
        val hardware: String?,
        val meter: Meter?,
        val notice: NoticeCopy?,
        val groups: List<Group>,
    )

    private const val GB = 1_000_000_000L
    private const val MB = 1_000_000L

    /** JS `Math.round` (halves toward +∞). */
    private fun jsRound(x: Double): Long = floor(x + 0.5).toLong()

    /** MB below 1 GB, else GB with one decimal; [down] rounds down (voice.json's rule). */
    fun modelSize(bytes: Long, down: Boolean = false): String {
        val round: (Double) -> Long = if (down) { x -> floor(x).toLong() } else ::jsRound
        if (bytes < GB) return "${round(bytes.toDouble() / MB)} MB"
        val tenths = round(bytes.toDouble() / (GB / 10))
        return "${Math.floorDiv(tenths, 10L)}.${Math.floorMod(tenths, 10L)} GB"
    }

    /** Mebibytes as whole GB, or one decimal when not whole (4096 → 4, 1536 → 1.5). */
    fun gib(mb: Long): String {
        val tenths = jsRound((mb.toDouble() / 1024) * 10)
        return if (tenths % 10 == 0L) "${tenths / 10}" else "${Math.floorDiv(tenths, 10L)}.${Math.floorMod(tenths, 10L)}"
    }

    private fun needsText(item: Item): String? {
        val vram = item.needs?.vramMb
        if (vram != null && vram != 0L) return Copy.NEEDS_GPU.replace("{gb}", gib(vram))
        val ram = item.needs?.ramMb
        if (ram != null && ram != 0L) return Copy.NEEDS_RAM.replace("{gb}", gib(ram))
        return null
    }

    private fun action(name: String): MenuItem {
        val a = ACTIONS.getValue(name)
        return MenuItem(name, a.label, a.icon, a.destructive)
    }

    private fun row(entry: Entry, kind: Kind, ctx: Context): Row {
        val item = entry.item
        val roleTitle = Copy.ROLES[item.role]
        val title = roleTitle ?: item.name
        val onPeer = entry.source?.let { Copy.ON_PEER.replace("{device}", it.device) }
        val subtitle = listOf(onPeer, if (roleTitle != null) item.name else null, item.version, item.quant, modelSize(item.bytes), needsText(item))
            .filter { !it.isNullOrEmpty() }
            .joinToString(" · ")
        // Remote actions need the owner, an online device and a capable
        // build; the device itself always may.
        val act = ctx.local || (ctx.owner && ctx.online && ctx.capable)
        var badge: Badge? = null
        var button: Button? = null
        var progress: Progress? = null
        var alert: RowAlert? = null
        val menu = mutableListOf<MenuItem>()
        // #AOS-4: what a `ui` model is used for is picked in Settings › Models.
        val ui = kind.kind == "ui"
        val active = item.active == true && !ui
        when (item.state) {
            "installed" -> {
                badge = if (active) Badge(Copy.BADGES.getValue("active"), "default") else Badge(Copy.BADGES.getValue("installed"), "secondary")
                if (act && !kind.managed && !ui && !active) menu += action("activate")
                if (ctx.local) menu += action("reveal")
                if (act && !kind.managed) menu += action("remove")
            }
            "bundled" -> badge = Badge(Copy.BADGES.getValue("bundled"), "outline")
            "downloading" -> {
                val received = maxOf(0L, minOf(item.received ?: 0L, item.bytes))
                progress = Progress(
                    value = if (item.bytes > 0) (received * 100) / item.bytes else 0L,
                    text = Copy.PROGRESS.replace("{received}", modelSize(received, down = true)).replace("{total}", modelSize(item.bytes)),
                )
            }
            "queued" -> badge = Badge(Copy.BADGES.getValue("queued"), "secondary")
            "failed" -> {
                alert = RowAlert(Copy.FAILED, item.error?.takeIf { it.isNotEmpty() } ?: Copy.FAILED_UNKNOWN)
                if (act) button = ACTIONS.getValue("retry").let { Button("retry", it.label, it.icon) }
            }
            "absent" -> when {
                kind.managed -> badge = Badge(Copy.BADGES.getValue("absent"), "ghost")
                act && (entry.source == null || entry.sourceOnline) -> button = ACTIONS.getValue("download").let { Button("download", it.label, it.icon) }
                else -> badge = Badge(Copy.BADGES.getValue("absent"), "ghost")
            }
            "unsupported" -> {
                val gpu = item.needs?.vramMb.let { it != null && it != 0L }
                badge = Badge(Copy.BADGES.getValue(if (gpu) "unsupportedGpu" else "unsupported"), "outline")
            }
            else -> badge = Badge(Copy.BADGES.getValue("unknown"), "ghost")
        }
        return Row(
            id = item.id,
            title = title,
            subtitle = subtitle,
            icon = ROLE_ICONS[item.role] ?: ROLE_ICONS.getValue(kind.kind),
            badge = badge,
            button = button,
            progress = progress,
            alert = alert,
            menu = menu,
            source = entry.source,
        )
    }

    private fun hardwareLine(models: Report): String? {
        val hw = models.hardware ?: return null
        val parts = mutableListOf<String>()
        if (!hw.gpu.isNullOrEmpty()) parts += if (hw.vramMb != null && hw.vramMb != 0L) "${hw.gpu} ${gib(hw.vramMb)} GB" else hw.gpu
        if (hw.ramMb != null && hw.ramMb != 0L) parts += Copy.RAM.replace("{gb}", gib(hw.ramMb))
        return if (parts.isNotEmpty()) parts.joinToString(" · ") else null
    }

    private fun notice(ctx: Context): NoticeCopy? {
        if (ctx.local || !ctx.owner) return null
        fun fill(n: NoticeCopy) = NoticeCopy(n.type, n.title.replace("{device}", ctx.device), n.message.replace("{device}", ctx.device))
        if (!ctx.capable) return fill(Copy.NOTICE_UPDATE)
        if (!ctx.online) return fill(Copy.NOTICE_OFFLINE)
        return null
    }

    /** #EXP-2302: the report's items, then (owner only) the peer rows: every
     *  installed `ui` item with a sha256 on the owner's other devices whose id
     *  the report lacks, as `absent` with its source (the first online peer
     *  holding it, else the first). A non-owner (not local) gets no `ui` item
     *  at all, not even its name. */
    fun items(models: Report?, owner: Boolean, local: Boolean, peers: List<Peer>?): List<Entry> {
        val own = models?.items.orEmpty()
            .filter { owner || local || it.kind != "ui" }
            .map { Entry(it, null) }
        if (!owner || peers == null) return own
        val seen = own.mapTo(mutableSetOf()) { it.item.id }
        fun holds(peer: Peer, id: String) =
            peer.models?.items.orEmpty().any { it.id == id && it.kind == "ui" && it.state == "installed" && !it.sha256.isNullOrEmpty() }
        val out = own.toMutableList()
        for (peer in peers) {
            for (item in peer.models?.items.orEmpty()) {
                if (item.kind != "ui" || item.state != "installed" || item.sha256.isNullOrEmpty() || item.id in seen) continue
                seen += item.id
                val source = peers.firstOrNull { it.online && holds(it, item.id) } ?: peer
                out += Entry(
                    item.copy(state = "absent", active = false, received = null, error = null),
                    Source(source.deviceId, source.device),
                    source.online,
                )
            }
        }
        return out
    }

    fun items(models: Report?, ctx: Context): List<Entry> = items(models, ctx.owner, ctx.local, ctx.peers)

    /** The Models block for one device report; a null report (never
     *  reported) = no block at all. */
    fun view(models: Report?, ctx: Context): View? {
        if (models == null) return null
        val all = items(models, ctx)
        val groups = KINDS.mapNotNull { kind ->
            val items = all.filter { it.item.kind == kind.kind }
            if (items.isEmpty()) {
                null
            } else {
                Group(kind.kind, Copy.GROUPS.getValue(kind.kind), kind.icon, items.map { row(it, kind, ctx) })
            }
        }
        val segments = KINDS.map { kind ->
            Segment(
                kind = kind.kind,
                label = Copy.GROUPS.getValue(kind.kind),
                value = all.filter { it.item.kind == kind.kind && it.item.state == "installed" }.sumOf { it.item.bytes },
                tone = kind.tone,
            )
        }.filter { it.value > 0 }
        val used = segments.sumOf { it.value }
        return View(
            hardware = hardwareLine(models),
            meter = if (used > 0) {
                Meter(Copy.USED.replace("{size}", modelSize(used)), models.dir, used + maxOf(0L, models.freeBytes ?: 0L), segments)
            } else {
                null
            },
            notice = notice(ctx),
            groups = groups,
        )
    }

    /** The view as the fixture's JSON (`expect`): every key, nulls kept. */
    fun View.toJson(): JsonObject = buildJsonObject {
        put("hardware", hardware)
        put(
            "meter",
            meter?.let { m ->
                buildJsonObject {
                    put("label", m.label)
                    put("value", m.value)
                    put("max", m.max)
                    putJsonArray("segments") {
                        for (s in m.segments) {
                            add(buildJsonObject { put("kind", s.kind); put("label", s.label); put("value", s.value); put("tone", s.tone) })
                        }
                    }
                }
            } ?: JsonNull,
        )
        put("notice", notice?.let { n -> buildJsonObject { put("type", n.type); put("title", n.title); put("message", n.message) } } ?: JsonNull)
        putJsonArray("groups") {
            for (g in groups) {
                add(
                    buildJsonObject {
                        put("kind", g.kind)
                        put("title", g.title)
                        put("icon", g.icon)
                        putJsonArray("rows") { for (r in g.rows) add(r.toJson()) }
                    },
                )
            }
        }
    }

    private fun Row.toJson(): JsonObject = buildJsonObject {
        put("id", id)
        put("title", title)
        put("subtitle", subtitle)
        put("icon", icon)
        put("badge", badge?.let { b -> buildJsonObject { put("text", b.text); put("variant", b.variant) } } ?: JsonNull)
        put("button", button?.let { b -> buildJsonObject { put("action", b.action); put("label", b.label); put("icon", b.icon) } } ?: JsonNull)
        put("progress", progress?.let { p -> buildJsonObject { put("value", p.value); put("text", p.text) } } ?: JsonNull)
        put("alert", alert?.let { a -> buildJsonObject { put("title", a.title); put("message", a.message) } } ?: JsonNull)
        putJsonArray("menu") {
            for (m in menu) {
                add(buildJsonObject { put("action", m.action); put("label", m.label); put("icon", m.icon); put("destructive", m.destructive) })
            }
        }
        put("source", source?.let { s -> buildJsonObject { put("deviceId", s.deviceId); put("device", s.device) } } ?: JsonNull)
    }

    // ── parsing the synced jsonb ────────────────────────────────────────

    private val lenient = Json { ignoreUnknownKeys = true; isLenient = true }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull && it.isString }?.contentOrNull
    private fun JsonObject.long(key: String): Long? =
        (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.let { p -> p.longOrNull ?: p.doubleOrNull?.toLong() }
    private fun JsonObject.obj(key: String): JsonObject? = this[key] as? JsonObject

    /** One report item; null without id/kind/role/name/bytes/state. */
    fun itemFromJson(i: JsonObject): Item? = Item(
        id = i.str("id") ?: return null,
        kind = i.str("kind") ?: return null,
        role = i.str("role") ?: return null,
        name = i.str("name") ?: return null,
        version = i.str("version"),
        quant = i.str("quant"),
        bytes = i.long("bytes") ?: return null,
        state = i.str("state") ?: return null,
        received = i.long("received"),
        error = i.str("error"),
        active = (i["active"] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.booleanOrNull,
        needs = i.obj("needs")?.let { n -> Needs(n.long("vramMb"), n.long("ramMb")) },
        sha256 = i.str("sha256"),
    )

    /** #EXP-2302 (STORAGE): the owner-only `devices.privateModels` answer
     *  ({devices: [{deviceId, items}]}) as deviceId → its `ui` items. */
    fun privateItems(answer: JsonObject): Map<String, List<Item>> =
        (answer["devices"] as? JsonArray).orEmpty().mapNotNull { e ->
            val d = e as? JsonObject ?: return@mapNotNull null
            val id = d.str("deviceId") ?: return@mapNotNull null
            id to (d["items"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(::itemFromJson) }
        }.toMap()

    /** #EXP-2302: an OWN device's report with its private `ui` items put
     *  back (after the synced items; a synced id wins). Null stays null. */
    fun withPrivate(models: Report?, items: List<Item>?): Report? {
        if (models == null || items.isNullOrEmpty()) return models
        val seen = models.items.mapTo(mutableSetOf()) { it.id }
        return models.copy(items = models.items + items.filter { it.id !in seen })
    }

    /** One report object; null when it lacks `dir` or `items`. Items without
     *  id/kind/role/name/bytes/state are dropped. */
    fun fromJson(o: JsonObject): Report? {
        val dir = o.str("dir") ?: return null
        val items = (o["items"] as? JsonArray ?: return null).mapNotNull { it as? JsonObject }.mapNotNull(::itemFromJson)
        return Report(
            dir = dir,
            freeBytes = o.long("freeBytes"),
            hardware = o.obj("hardware")?.let { h -> Hardware(h.str("gpu"), h.long("vramMb"), h.long("ramMb")) },
            items = items,
        )
    }

    /** The synced `devices.models` jsonb text; null = never reported. */
    fun parse(raw: String?): Report? {
        if (raw.isNullOrBlank()) return null
        val o = runCatching { lenient.parseToJsonElement(raw) as? JsonObject }.getOrNull() ?: return null
        return fromJson(o)
    }

    // ── the genUI tree (web `deviceModelsTree`) ─────────────────────────

    /** The one event every row control fires: context {modelId}, plus
     *  {action} on a button; a menu pick carries the action as `value`. */
    const val EVENT = "device-model-action"

    private fun testId(template: String, id: String) = template.replace("{id}", id)

    private fun node(
        id: String,
        component: String,
        props: JsonObjectBuilder.() -> Unit,
        children: List<JsonElement>? = null,
        extra: JsonObjectBuilder.() -> Unit = {},
    ): JsonObject = buildJsonObject {
        put("id", id)
        put("component", component)
        putJsonObject("props", props)
        extra()
        if (children != null) put("children", JsonArray(children))
    }

    private fun JsonObjectBuilder.on(event: String, context: JsonObjectBuilder.() -> Unit) {
        putJsonObject("on") {
            putJsonObject(event) {
                putJsonObject("event") {
                    put("name", EVENT)
                    putJsonObject("context", context)
                }
            }
        }
    }

    private fun rowNode(row: Row): JsonObject {
        val trailing = mutableListOf<JsonObject>()
        row.badge?.let { b -> trailing += node("${row.id}.badge", "Badge", { put("text", b.text); put("variant", b.variant) }) }
        row.button?.let { b ->
            trailing += node(testId(TestIds.BUTTON, row.id), "Button", {
                put("label", b.label)
                put("icon", b.icon)
                put("variant", "outline")
                put("size", "sm")
            }) { on("press") { put("modelId", row.id); put("action", b.action) } }
        }
        if (row.menu.isNotEmpty()) {
            val menuId = testId(TestIds.MENU, row.id)
            trailing += node(
                menuId,
                "Menu",
                {
                    put("align", "end")
                    putJsonArray("items") {
                        for (m in row.menu) {
                            add(buildJsonObject { put("label", m.label); put("value", m.action); put("icon", m.icon); put("destructive", m.destructive) })
                        }
                    }
                },
                listOf(node("$menuId.button", "Button", { put("icon", "ellipsis"); put("variant", "ghost"); put("size", "icon") })),
            ) { on("select") { put("modelId", row.id) } }
        }
        val children = mutableListOf<JsonElement>()
        row.progress?.let { p -> children += node("${row.id}.progress", "Progress", { put("value", p.value); put("valueText", p.text) }) }
        row.alert?.let { a -> children += node("${row.id}.alert", "Alert", { put("type", "error"); put("title", a.title); put("message", a.message) }) }
        return node(
            testId(TestIds.ROW, row.id),
            "Row",
            {
                put("title", row.title)
                if (row.subtitle.isNotEmpty()) put("subtitle", row.subtitle)
                put("icon", row.icon)
                if (children.isNotEmpty()) put("open", true)
            },
            children.takeIf { it.isNotEmpty() },
        ) {
            if (trailing.isNotEmpty()) {
                putJsonObject("slots") {
                    put(
                        "trailing",
                        node(
                            "${row.id}.trailing",
                            "Stack",
                            { put("direction", "horizontal"); put("gap", "sm"); put("align", "center") },
                            trailing,
                        ),
                    )
                }
            }
        }
    }

    /** The section's genUI tree: a Section titled [Copy.TITLE] (hardware as
     *  its caption), the notice Alert, the Meter, then a Section per group. A
     *  remote client (never the device itself) has no reveal Toolbar. */
    /** #EXP-2519: the block as top-level Sections (web `deviceModelsTree`):
     *  Models (hardware as its caption) holding the inline notice row and the
     *  storage SettingsRow (size over folder, the Meter trailing), then one
     *  Section per group, never nested inside Models. */
    fun tree(view: View): JsonObject {
        val rows = mutableListOf<JsonElement>()
        view.notice?.let { n -> rows += CiRunView.inlineNotice("device-models-notice", n.type, n.title, n.message) }
        view.meter?.let { m ->
            val meter = node("device-models-meter", "Meter", {
                put("max", m.max)
                put("segments", buildJsonArray {
                    for (s in m.segments) add(buildJsonObject { put("value", s.value); put("tone", s.tone); put("label", s.label) })
                })
            })
            rows += node("device-models-meter-row", "SettingsRow", {
                put("label", m.label)
                put("description", m.value)
                put("stackBelow", "never")
            }, listOf(meter))
        }
        val sections = mutableListOf<JsonElement>()
        sections += node(TestIds.SECTION, "Section", {
            put("title", Copy.TITLE)
            view.hardware?.let { put("caption", it) }
        }, rows)
        for (g in view.groups) {
            sections += node(
                "device-models-group-${g.kind}",
                "Section",
                { put("title", g.title); put("icon", g.icon); put("count", g.rows.size) },
                g.rows.map(::rowNode),
            )
        }
        return node("device-models-sections", "Stack", { put("direction", "vertical"); put("gap", "lg"); put("align", "stretch") }, sections)
    }

    /** The remote command a surface event asks for: (action, modelId); null
     *  = not ours, or an action a remote client never runs (reveal). */
    fun eventAction(name: String, context: JsonObject?, payload: JsonObject?): Pair<String, String>? {
        if (name != EVENT) return null
        val modelId = context?.str("modelId") ?: return null
        val action = context.str("action") ?: payload?.str("value") ?: return null
        return if (action in REMOTE_ACTIONS) action to modelId else null
    }

    /** The Remove confirm (`copy.removeConfirm`, {name}): Cancel (focused) · Remove (destructive). */
    const val ACTION_REMOVE = "remove"

    fun removePrompt(name: String): Prompts.Prompt = Prompts.Prompt(
        title = Copy.REMOVE_CONFIRM.replace("{name}", name),
        body = null,
        actions = listOf(
            Prompts.Action("cancel", "Cancel", Prompts.Role.Cancel),
            Prompts.Action(ACTION_REMOVE, ACTIONS.getValue("remove").label, Prompts.Role.Destructive),
        ),
        focus = "cancel",
    )
}

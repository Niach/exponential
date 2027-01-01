package com.exponential.app.domain

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull

/**
 * #EXP-2329 (phase 2 of #EXP-2323): THE DESIGN SYSTEM SCREENS ×4, the Android
 * mirror of `packages/domain-contract/src/design-system-pages.ts` (web), the
 * desktop's and iOS ExpCore's. fixtures/design-system-pages.json's `$comment`
 * is the spec; `DesignSystemPagesTest` replays every case and proves the copy,
 * test ids, token groups and specimen below equal the fixture's. The model's
 * constants (catalogue major, platforms, built-in themes…) come from
 * design-systems.json (#EXP-2328).
 */
object DesignSystemPages {

    object Copy {
        const val TITLE = "Design systems"
        const val NEW = "New"
        val NEW_MENU: Map<String, String> = linkedMapOf("new" to "New design system", "css" to "Import CSS variables", "tailwind" to "Import Tailwind config", "app" to "Import from an app", "package" to "Import App Express package", "screenshot" to "Import a screenshot")
        const val UNTITLED = "Untitled design system"
        const val EMPTY = "No design systems yet"
        const val DEFAULT_PILL = "Default"
        const val DRAFT = "Draft"
        const val VERSION = "v{n}"
        const val VERSION_WITH_DRAFT = "v{n} · Draft"
        const val EDIT = "Edit"
        const val SAVE = "Save draft"
        const val SAVED_TOAST = "Draft saved"
        const val PUBLISH = "Publish"
        const val PUBLISHED_TOAST = "Published v{n}"
        val MENU: Map<String, String> = linkedMapOf("publish" to "Publish draft", "setDefault" to "Make team default", "clearDefault" to "Remove as team default", "delete" to "Delete design system")
        const val DELETE_TITLE = "Delete {name}?"
        const val DELETE_BODY = "Its published versions go too. Sessions that use it continue without a design system."
        const val DELETE_CONFIRM = "Delete"
        val MODES: Map<String, String> = linkedMapOf("light" to "Light", "dark" to "Dark")
        val SECTIONS: Map<String, String> = linkedMapOf("components" to "Components", "screens" to "Screens", "sources" to "Sources", "extensions" to "Extensions")
        val TABS: Map<String, String> = linkedMapOf("chat" to "Chat", "preview" to "Preview", "tokens" to "Tokens", "details" to "Details")
        val TOKEN_GROUPS: Map<String, String> = linkedMapOf("base" to "Base", "color" to "Colour", "type" to "Type", "radius" to "Radius", "spacing" to "Spacing", "motion" to "Motion", "icons" to "Icons")
        val DETAILS: Map<String, String> = linkedMapOf("name" to "Name", "description" to "Description", "guidance" to "Guidance")
        const val RESET = "Reset"
        const val COLOR_INVALID = "Use a hex colour like #ea580c"
        const val UNLINK = "Unlink"
        const val LINKED = "Linked"
        val WARNINGS: Map<String, String> = linkedMapOf("one" to "1 warning", "other" to "{n} warnings")
        val SOURCE_KINDS: Map<String, String> = linkedMapOf("manual" to "Manual", "app" to "App", "css" to "CSS variables", "tailwind" to "Tailwind config", "screenshot" to "Screenshot", "erechner" to "erechner theme", "app-express-package" to "App Express package")
        const val CHAT_EMPTY = "Describe the look you want or attach a screenshot"
        const val NO_DEVICE = "Start a device to chat about this design system"
        val IMPORT_TITLES: Map<String, String> = linkedMapOf("css" to "Import CSS variables", "tailwind" to "Import Tailwind config", "app" to "Import from an app", "package" to "Import App Express package", "screenshot" to "Import a screenshot")
        const val IMPORT_PASTE = "Paste it here"
        const val IMPORT_NAME = "Name"
        const val IMPORT_APP = "App"
        const val IMPORT_SUBMIT = "Import"
        const val IMPORTED_TOAST = "Imported with {n} warnings to review"
        const val IMPORTED_TOAST_CLEAN = "Imported"
        const val EXTENSION_INCOMPATIBLE = "Written for catalogue {requires}, this one is {major}"
        const val EXTENSION_PLATFORMS = "Not on {platforms}"
    }

    object TestIds {
const val LIST = "design-systems-list"
        const val NEW = "design-systems-new"
        const val ROW = "design-system-row"
        const val PAGE = "design-system-page"
        const val EDIT = "design-system-edit"
        const val VERSION = "design-system-version"
        const val MODE = "design-system-mode"
        const val SPECIMEN = "design-system-specimen"
        const val EDITOR = "design-system-editor"
        const val TABS = "design-system-tabs"
        const val SAVE = "design-system-save"
        const val PUBLISH = "design-system-publish"
        const val IMPORT_SHEET = "design-system-import"
    }

    /** The `New` pill's menu, in order (`newMenu`), and its icons (concepts). */
    val NEW_MENU: List<String> = listOf("new", "separator", "css", "tailwind", "app", "package", "screenshot")
    val NEW_MENU_ICONS: Map<String, String> = linkedMapOf("new" to "ui-add", "css" to "ui-file", "tailwind" to "ui-file", "app" to "nav-apps", "package" to "ui-file", "screenshot" to "ui-photos")

    /** The `…` menu's icons (concepts). */
    val MENU_ICONS: Map<String, String> = linkedMapOf("publish" to "ui-submit", "setDefault" to "ui-favorite-off", "clearDefault" to "ui-favorite-off", "delete" to "ui-delete")

    val MODES: List<String> = listOf("light", "dark")
    const val DEFAULT_MODE = "dark"

    val TABS_WIDE: List<String> = listOf("preview", "tokens", "details")
    val TABS_PHONE: List<String> = listOf("chat", "preview", "tokens", "details")
    const val TAB_DEFAULT = "preview"
    const val TAB_PHONE_DEFAULT = "chat"
    /** The editor route's query parameter naming the tab. */
    const val TAB_SEARCH = "tab"

    const val THEME_SCHEMA = "https://ui.exponential.at/schemas/theme/v1.json"
    const val EDITOR_TITLE = "{name} design system"
    const val BRIEF = "## Design system editor\nThis chat edits the team design system **{name}** (id {id}); the person sees its live preview beside you. Read it with exponential_design_systems {op: \"get\", id: \"{id}\", version: \"draft\"} (no draft = the newest published) and change its DRAFT with exponential_design_systems_write {op: \"update\", id: \"{id}\", expectedRevision, patch} (a JSON merge patch; a conflict = read again). Keep `theme.extends`, use lowercase #rrggbb colours and eUI colour names, and record where values came from in `sources` (a guessed value = a warning on its source). Never publish or change a default unless the person asks."

    val FONT_FAMILIES: List<String> = listOf("Geist", "Inter", "ui-sans-serif", "ui-serif")
    val MONO_FAMILIES: List<String> = listOf("Geist Mono", "JetBrains Mono", "ui-monospace")

    /** `fontSpecs`: the fonts entry a named family gets when the theme declares none. */
    val FONT_SPECS: Map<String, JsonObject> by lazy {
        fun spec(fallback: String, source: String, weights: List<Int>? = null) = JsonObject(
            buildMap {
                put("fallback", JsonPrimitive(fallback))
                weights?.let { put("weights", kotlinx.serialization.json.JsonArray(it.map(::JsonPrimitive))) }
                put("source", JsonPrimitive(source))
            },
        )
        linkedMapOf(
            "Geist" to spec("ui-sans-serif, system-ui, sans-serif", "host", listOf(400, 500, 600, 700)),
            "Geist Mono" to spec("ui-monospace, SFMono-Regular, Menlo, monospace", "host", listOf(400, 500)),
            "Inter" to spec("ui-sans-serif, system-ui, sans-serif", "host", listOf(400, 500, 600, 700)),
            "JetBrains Mono" to spec("ui-monospace, SFMono-Regular, Menlo, Consolas, monospace", "host"),
            "ui-sans-serif" to spec("system-ui, sans-serif", "system"),
            "ui-serif" to spec("Georgia, serif", "system"),
            "ui-monospace" to spec("Menlo, monospace", "system"),
        )
    }
    /** `fontFallbacks`: an unknown family's fallback by its slot (mono, else sans). */
    val FONT_FALLBACKS: Map<String, String> = linkedMapOf("sans" to "ui-sans-serif, system-ui, sans-serif", "mono" to "ui-monospace, Menlo, monospace")

    // ── design-systems.json (the model) ──────────────────────────────────
    const val CATALOG_MAJOR = 1
    val PLATFORMS: List<String> = listOf("web", "desktop", "ios", "android")
    val BUILTIN_THEMES: List<String> = listOf("neutral", "exponential", "playful", "orange")
    const val DEFAULT_THEME = "exponential"
    val DENSITIES: List<String> = listOf("compact", "default", "comfortable")
    val ICON_STYLES: List<String> = listOf("outline", "filled")
    /** `errors.revisionConflict`: a save against a stale revision. */
    const val ERROR_REVISION_CONFLICT = "Someone else changed this design system; reload and try again"

    // ── Imports ──────────────────────────────────────────────────────────
    object Imports {
        val KINDS: List<String> = listOf("css", "tailwind", "app", "package", "screenshot")
        val SOURCE_KIND: Map<String, String> = linkedMapOf("css" to "css", "tailwind" to "tailwind", "app" to "app", "package" to "app-express-package", "screenshot" to "screenshot")
        const val CONTENT_MAX_BYTES = 262144
        const val SCREENSHOT_WARNING_PATH = "theme"
        const val SCREENSHOT_WARNING_MESSAGE = "Extracted by an agent from a screenshot: every value is uncertain"
        const val SCREENSHOT_PROMPT = "Extract the design tokens of the attached screenshot into this design system's draft: colours (light and, if visible, dark), type, radius, spacing and density. Every value is a guess: add a warning for each on the screenshot source."
    }

    // ── The token editor's groups ────────────────────────────────────────
    data class TokenField(
        val path: String,
        val label: String,
        /** `select` | `color` | `number`. */
        val kind: String,
        val options: String? = null,
        val min: Double? = null,
        val max: Double? = null,
        val step: Double? = null,
        val unit: String? = null,
        val resettable: Boolean? = null,
    )

    data class TokenGroup(val id: String, val modeSwitch: Boolean, val fields: List<TokenField>)

    val TOKEN_GROUPS: List<TokenGroup> = listOf(
        TokenGroup("base", modeSwitch = false, fields = listOf(
            TokenField("theme.extends", "Based on", "select", options = "\$builtinThemes", resettable = false),
            TokenField("density", "Density", "select", options = "\$densities"),
        )),
        TokenGroup("color", modeSwitch = true, fields = listOf(
            TokenField("theme.modes.{mode}.color.background", "Background", "color"),
            TokenField("theme.modes.{mode}.color.foreground", "Foreground", "color"),
            TokenField("theme.modes.{mode}.color.primary", "Primary", "color"),
            TokenField("theme.modes.{mode}.color.primaryForeground", "On primary", "color"),
            TokenField("theme.modes.{mode}.color.secondary", "Secondary", "color"),
            TokenField("theme.modes.{mode}.color.muted", "Muted", "color"),
            TokenField("theme.modes.{mode}.color.mutedForeground", "Muted text", "color"),
            TokenField("theme.modes.{mode}.color.accent", "Accent", "color"),
            TokenField("theme.modes.{mode}.color.card", "Card", "color"),
            TokenField("theme.modes.{mode}.color.border", "Border", "color"),
            TokenField("theme.modes.{mode}.color.ring", "Focus ring", "color"),
            TokenField("theme.modes.{mode}.color.destructive", "Destructive", "color"),
            TokenField("theme.modes.{mode}.color.success", "Success", "color"),
            TokenField("theme.modes.{mode}.color.warning", "Warning", "color"),
        )),
        TokenGroup("type", modeSwitch = false, fields = listOf(
            TokenField("theme.tokens.type.family.sans", "Sans family", "select", options = "\$fontFamilies"),
            TokenField("theme.tokens.type.family.mono", "Mono family", "select", options = "\$monoFamilies"),
            TokenField("theme.tokens.type.size.base", "Base size", "number", min = 12.0, max = 20.0, step = 1.0, unit = "px"),
            TokenField("theme.tokens.type.weight.semibold", "Heading weight", "number", min = 500.0, max = 800.0, step = 100.0),
        )),
        TokenGroup("radius", modeSwitch = false, fields = listOf(
            TokenField("theme.tokens.radius.sm", "Small", "number", min = 0.0, max = 32.0, step = 1.0, unit = "px"),
            TokenField("theme.tokens.radius.md", "Medium", "number", min = 0.0, max = 32.0, step = 1.0, unit = "px"),
            TokenField("theme.tokens.radius.lg", "Large", "number", min = 0.0, max = 40.0, step = 1.0, unit = "px"),
        )),
        TokenGroup("spacing", modeSwitch = false, fields = listOf(
            TokenField("theme.tokens.spacing.sm", "Small", "number", min = 0.0, max = 32.0, step = 1.0, unit = "px"),
            TokenField("theme.tokens.spacing.md", "Medium", "number", min = 0.0, max = 48.0, step = 1.0, unit = "px"),
            TokenField("theme.tokens.spacing.lg", "Large", "number", min = 0.0, max = 64.0, step = 1.0, unit = "px"),
        )),
        TokenGroup("motion", modeSwitch = false, fields = listOf(
            TokenField("theme.tokens.motion.fast", "Fast", "number", min = 0.0, max = 1000.0, step = 10.0, unit = "ms"),
            TokenField("theme.tokens.motion.standard", "Standard", "number", min = 0.0, max = 1000.0, step = 10.0, unit = "ms"),
            TokenField("theme.tokens.motion.slow", "Slow", "number", min = 0.0, max = 2000.0, step = 10.0, unit = "ms"),
        )),
        TokenGroup("icons", modeSwitch = false, fields = listOf(
            TokenField("icons.style", "Style", "select", options = "\$iconStyles"),
            TokenField("icons.stroke", "Stroke", "number", min = 1.0, max = 3.0, step = 0.25),
        )),
    )

    // ── The specimen ─────────────────────────────────────────────────────
    data class Screen(val id: String, val title: String, val surfaceJson: String)

    const val SPECIMEN_SCREEN_HEIGHT = 420
    /** `specimen.components`: THE component specimen (a genUI surface). */
    const val SPECIMEN_COMPONENTS_JSON = "{\"version\":\"1.0\",\"root\":{\"id\":\"ds_components\",\"component\":\"Stack\",\"props\":{\"gap\":\"lg\"},\"children\":[{\"id\":\"ds_h\",\"component\":\"Heading\",\"props\":{\"text\":\"Heading\",\"level\":\"h2\"}},{\"id\":\"ds_lead\",\"component\":\"Text\",\"props\":{\"text\":\"Body text in the base size. Muted text sits under it.\",\"variant\":\"body\"}},{\"id\":\"ds_muted\",\"component\":\"Text\",\"props\":{\"text\":\"Muted caption\",\"variant\":\"muted\"}},{\"id\":\"ds_buttons\",\"component\":\"Toolbar\",\"children\":[{\"id\":\"ds_b1\",\"component\":\"Button\",\"props\":{\"label\":\"Primary\"}},{\"id\":\"ds_b2\",\"component\":\"Button\",\"props\":{\"label\":\"Secondary\",\"variant\":\"secondary\"}},{\"id\":\"ds_b3\",\"component\":\"Button\",\"props\":{\"label\":\"Outline\",\"variant\":\"outline\"}},{\"id\":\"ds_b4\",\"component\":\"Button\",\"props\":{\"label\":\"Ghost\",\"variant\":\"ghost\"}},{\"id\":\"ds_b5\",\"component\":\"Button\",\"props\":{\"label\":\"Delete\",\"variant\":\"destructive\"}}]},{\"id\":\"ds_badges\",\"component\":\"Stack\",\"props\":{\"direction\":\"horizontal\",\"gap\":\"sm\",\"align\":\"center\"},\"children\":[{\"id\":\"ds_bd1\",\"component\":\"Badge\",\"props\":{\"text\":\"Default\"}},{\"id\":\"ds_bd2\",\"component\":\"Badge\",\"props\":{\"text\":\"Secondary\",\"variant\":\"secondary\"}},{\"id\":\"ds_bd3\",\"component\":\"Badge\",\"props\":{\"text\":\"Outline\",\"variant\":\"outline\"}},{\"id\":\"ds_ch1\",\"component\":\"Chip\",\"props\":{\"label\":\"Selected\",\"selected\":true}},{\"id\":\"ds_ch2\",\"component\":\"Chip\",\"props\":{\"label\":\"Filter\"}},{\"id\":\"ds_av\",\"component\":\"Avatar\",\"props\":{\"name\":\"Ada Lovelace\",\"size\":\"sm\"}}]},{\"id\":\"ds_input\",\"component\":\"Input\",\"props\":{\"label\":\"Email\",\"name\":\"email\",\"value\":\"ada@example.com\"}},{\"id\":\"ds_controls\",\"component\":\"Stack\",\"props\":{\"direction\":\"horizontal\",\"gap\":\"lg\",\"align\":\"center\"},\"children\":[{\"id\":\"ds_sw\",\"component\":\"Switch\",\"props\":{\"label\":\"Notifications\",\"name\":\"notify\",\"checked\":true}},{\"id\":\"ds_cb\",\"component\":\"Checkbox\",\"props\":{\"label\":\"Remember me\",\"name\":\"remember\",\"checked\":true}}]},{\"id\":\"ds_seg\",\"component\":\"Segmented\",\"props\":{\"items\":[{\"label\":\"Day\",\"value\":\"day\"},{\"label\":\"Week\",\"value\":\"week\"},{\"label\":\"Month\",\"value\":\"month\"}],\"value\":\"week\"}},{\"id\":\"ds_progress\",\"component\":\"Progress\",\"props\":{\"value\":64,\"label\":\"Upload\"}},{\"id\":\"ds_alert\",\"component\":\"Alert\",\"props\":{\"title\":\"Heads up\",\"message\":\"Alerts use the info colour.\",\"type\":\"info\"}},{\"id\":\"ds_card\",\"component\":\"Card\",\"props\":{\"title\":\"Card\"},\"children\":[{\"id\":\"ds_r1\",\"component\":\"Row\",\"props\":{\"title\":\"Row title\",\"subtitle\":\"Subtitle\",\"icon\":\"inbox\",\"meta\":\"2m\",\"chevron\":\"right\"}},{\"id\":\"ds_r2\",\"component\":\"Row\",\"props\":{\"title\":\"Another row\",\"subtitle\":\"With a badge\",\"icon\":\"star\",\"chevron\":\"right\"},\"slots\":{\"trailing\":{\"id\":\"ds_r2b\",\"component\":\"Badge\",\"props\":{\"text\":\"New\"}}}}]}]}}"
    val SPECIMEN_SCREENS: List<Screen> = listOf(
        Screen("inbox", "Inbox", "{\"version\":\"1.0\",\"root\":{\"id\":\"ds_inbox\",\"component\":\"Page\",\"props\":{\"title\":\"Inbox\"},\"children\":[{\"id\":\"ds_inbox_stats\",\"component\":\"Grid\",\"props\":{\"columns\":{\"base\":2}},\"children\":[{\"id\":\"ds_st1\",\"component\":\"StatTile\",\"props\":{\"label\":\"Open\",\"value\":\"12\",\"delta\":\"+2\",\"tone\":\"primary\"}},{\"id\":\"ds_st2\",\"component\":\"StatTile\",\"props\":{\"label\":\"Done\",\"value\":\"48\",\"tone\":\"success\"}}]},{\"id\":\"ds_inbox_list\",\"component\":\"List\",\"props\":{\"divided\":true},\"children\":[{\"id\":\"ds_i1\",\"component\":\"Row\",\"props\":{\"title\":\"Review the onboarding copy\",\"subtitle\":\"Ada · 5 min ago\",\"icon\":\"message-circle\",\"meta\":\"High\"}},{\"id\":\"ds_i2\",\"component\":\"Row\",\"props\":{\"title\":\"Dark mode contrast\",\"subtitle\":\"Grace · 1 h ago\",\"icon\":\"moon\",\"meta\":\"Medium\"}},{\"id\":\"ds_i3\",\"component\":\"Row\",\"props\":{\"title\":\"Release notes\",\"subtitle\":\"Linus · yesterday\",\"icon\":\"file-text\",\"meta\":\"Low\"}}]}]}}"),
        Screen("settings", "Settings", "{\"version\":\"1.0\",\"root\":{\"id\":\"ds_settings\",\"component\":\"Page\",\"props\":{\"title\":\"Settings\"},\"children\":[{\"id\":\"ds_settings_card\",\"component\":\"Card\",\"props\":{\"title\":\"Profile\"},\"children\":[{\"id\":\"ds_s_name\",\"component\":\"Input\",\"props\":{\"label\":\"Name\",\"name\":\"name\",\"value\":\"Ada Lovelace\"}},{\"id\":\"ds_s_bio\",\"component\":\"Textarea\",\"props\":{\"label\":\"Bio\",\"name\":\"bio\",\"value\":\"Writes the first programs.\",\"rows\":2}},{\"id\":\"ds_s_sw\",\"component\":\"Switch\",\"props\":{\"label\":\"Show me as online\",\"name\":\"online\",\"checked\":false}},{\"id\":\"ds_s_actions\",\"component\":\"FormActions\",\"props\":{\"submit\":\"Save\",\"cancel\":true}}]}]}}"),
    )

    private fun fill(template: String, values: Map<String, Any>): String =
        Regex("""\{(\w+)\}""").replace(template) { m -> values[m.groupValues[1]]?.toString() ?: m.value }

    // ── The list ─────────────────────────────────────────────────────────

    data class ListInput(
        val id: String,
        val name: String,
        val description: String,
        val publishedVersion: Int,
        val hasDraft: Boolean,
    )

    data class ListRow(
        val id: String,
        val title: String,
        val caption: String?,
        val pill: String?,
        val meta: String,
    )

    /** The meta label: `Draft` (never published), `v{n}`, `v{n} · Draft`. */
    fun versionLabel(publishedVersion: Int, hasDraft: Boolean): String {
        if (publishedVersion <= 0) return Copy.DRAFT
        return fill(if (hasDraft) Copy.VERSION_WITH_DRAFT else Copy.VERSION, mapOf("n" to publishedVersion))
    }

    /** THE LIST's rows (`listCases`): by name (case-insensitive), then id. */
    fun listRows(systems: List<ListInput>, teamDefaultId: String?): List<ListRow> =
        systems.sortedWith(compareBy<ListInput>({ it.name.lowercase() }, { it.id })).map { system ->
            ListRow(
                id = system.id,
                title = system.name,
                caption = system.description.takeIf { it.isNotBlank() },
                pill = if (system.id == teamDefaultId) Copy.DEFAULT_PILL else null,
                meta = versionLabel(system.publishedVersion, system.hasDraft),
            )
        }

    // ── The specimen page ────────────────────────────────────────────────

    /** One version Select option; [value] null = the draft. */
    data class VersionOption(val value: Int?, val label: String)

    /** The version Select (`versionCases`): Draft first, then newest first. */
    fun versionOptions(publishedVersion: Int, hasDraft: Boolean): List<VersionOption> = buildList {
        if (hasDraft) add(VersionOption(null, Copy.DRAFT))
        for (n in publishedVersion downTo 1) add(VersionOption(n, fill(Copy.VERSION, mapOf("n" to n))))
    }

    /** `publish` | `setDefault` | `clearDefault` | `separator` | `delete`. */
    fun detailMenu(hasDraft: Boolean, isDefault: Boolean, editor: Boolean): List<String> = buildList {
        if (hasDraft && !editor) add("publish")
        add(if (isDefault) "clearDefault" else "setDefault")
        add("separator")
        add("delete")
    }

    /** A source's warning count (`warningCountCases`); none at 0. */
    fun warningCount(n: Int): String? = when {
        n <= 0 -> null
        n == 1 -> Copy.WARNINGS.getValue("one")
        else -> fill(Copy.WARNINGS.getValue("other"), mapOf("n" to n))
    }

    /** An extension's one warning line (`extensionCases`), or null. */
    fun extensionWarning(requires: String, platforms: List<String>?): String? {
        val major = Regex("""^\^(\d+)""").find(requires)?.groupValues?.get(1)?.toIntOrNull()
        if (major != CATALOG_MAJOR) {
            return fill(Copy.EXTENSION_INCOMPATIBLE, mapOf("requires" to requires, "major" to CATALOG_MAJOR))
        }
        if (platforms != null) {
            val missing = PLATFORMS.filter { it !in platforms }
            if (missing.isNotEmpty()) return fill(Copy.EXTENSION_PLATFORMS, mapOf("platforms" to missing.joinToString(", ")))
        }
        return null
    }

    fun publishedToast(n: Int): String = fill(Copy.PUBLISHED_TOAST, mapOf("n" to n))
    fun deleteTitle(name: String): String = fill(Copy.DELETE_TITLE, mapOf("name" to name.ifEmpty { Copy.UNTITLED }))
    fun importedToast(warnings: Int): String =
        if (warnings <= 0) Copy.IMPORTED_TOAST_CLEAN else fill(Copy.IMPORTED_TOAST, mapOf("n" to warnings))

    // ── The editor ───────────────────────────────────────────────────────

    /** The tab an editor opens (`tabCases`): a requested tab of this width, else the default. */
    fun editorTab(phone: Boolean, requested: String?): String {
        val tabs = if (phone) TABS_PHONE else TABS_WIDE
        if (requested != null && requested in tabs) return requested
        return if (phone) TAB_PHONE_DEFAULT else TAB_DEFAULT
    }

    /** The editor chat's title. */
    fun editorTitle(name: String): String = fill(EDITOR_TITLE, mapOf("name" to name.ifEmpty { Copy.UNTITLED }))

    /** The editor chat's brief section. */
    fun editorBrief(id: String, name: String): String = fill(BRIEF, mapOf("id" to id, "name" to name.ifEmpty { Copy.UNTITLED }))

    // ── The themed render ────────────────────────────────────────────────

    /** The eUI theme file a renderer paints a version with (`stampCases`);
     *  [version] null = the draft. */
    fun stampTheme(document: JsonObject?, systemId: String, name: String, version: Int?): JsonObject {
        val out = LinkedHashMap<String, JsonElement>()
        out["\$schema"] = JsonPrimitive(THEME_SCHEMA)
        out["id"] = JsonPrimitive("ds-${systemId.take(8).lowercase()}-${if (version == null) "draft" else "v$version"}")
        out["name"] = JsonPrimitive(name.ifEmpty { Copy.UNTITLED })
        val theme = document?.get("theme") as? JsonObject
        theme?.forEach { (k, v) -> out[k] = v }
        // FONTS: every named family gets an entry (eUI refuses one without).
        val fonts = LinkedHashMap<String, JsonElement>((theme?.get("fonts") as? JsonObject).orEmpty())
        val families = ((theme?.get("tokens") as? JsonObject)?.get("type") as? JsonObject)?.get("family") as? JsonObject
        families?.forEach { (slot, family) ->
            val name = (family as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return@forEach
            if (name in fonts) return@forEach
            fonts[name] = FONT_SPECS[name] ?: JsonObject(
                linkedMapOf(
                    "fallback" to JsonPrimitive(FONT_FALLBACKS.getValue(if (slot == "mono") "mono" else "sans")),
                    "source" to JsonPrimitive("system"),
                ),
            )
        }
        if (fonts.isNotEmpty()) out["fonts"] = JsonObject(fonts)
        return JsonObject(out)
    }

    /** A typed colour (`hexCases`): `#rgb` / `#rrggbb`, any case, trimmed →
     *  lowercase `#rrggbb`; anything else → null (not applied). */
    fun normalizeHex(input: String): String? {
        val m = Regex("^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$").find(input.trim()) ?: return null
        val hex = m.groupValues[1].lowercase()
        return "#" + if (hex.length == 3) hex.map { "$it$it" }.joinToString("") else hex
    }

    /** A document's surface density (`density`, default `default`). */
    fun density(document: JsonObject?): String =
        (document?.get("density") as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it in DENSITIES } ?: "default"

    // ── The token editor ─────────────────────────────────────────────────

    private fun segments(path: String, mode: String): List<String> = path.replace("{mode}", mode).split(".")

    /** A field's options (`$builtinThemes`, … → the fixture list). */
    fun fieldOptions(field: TokenField): List<String> = when (field.options) {
        "\$builtinThemes" -> BUILTIN_THEMES
        "\$densities" -> DENSITIES
        "\$iconStyles" -> ICON_STYLES
        "\$fontFamilies" -> FONT_FAMILIES
        "\$monoFamilies" -> MONO_FAMILIES
        else -> emptyList()
    }

    /** The document's value at a field path (`{mode}` substituted), or null. */
    fun fieldValue(document: JsonElement?, path: String, mode: String): JsonElement? {
        var at: JsonElement? = document
        for (key in segments(path, mode)) {
            val obj = at as? JsonObject ?: return null
            if (key !in obj) return null
            at = obj[key]
        }
        return at?.takeUnless { it is JsonNull }
    }

    /** The token field of a path (for its clamp), if any. */
    fun tokenField(path: String): TokenField? =
        TOKEN_GROUPS.firstNotNullOfOrNull { group -> group.fields.firstOrNull { it.path == path } }

    /** A whole number as a JSON integer (`32`, never `32.0`), else the double. */
    private fun numberPrimitive(value: Double): JsonPrimitive =
        if (value == Math.floor(value) && !value.isInfinite() && Math.abs(value) < 1e15) JsonPrimitive(value.toLong()) else JsonPrimitive(value)

    /** An edit (`fieldCases`): a copy with the value set (numbers clamped to
     *  the field), or deleted when null, pruning the objects left empty. */
    fun setField(document: JsonObject, path: String, mode: String, value: JsonElement?): JsonObject {
        val field = tokenField(path)
        var next: JsonElement? = value?.takeUnless { it is JsonNull }
        val number = (next as? JsonPrimitive)?.takeIf { !it.isString && it.booleanOrNull == null }?.doubleOrNull
        if (number != null && field != null) {
            var clamped: Double = number
            field.min?.let { clamped = maxOf(it, clamped) }
            field.max?.let { clamped = minOf(it, clamped) }
            next = numberPrimitive(clamped)
        }
        val keys = segments(path, mode)
        fun walk(obj: Map<String, JsonElement>, i: Int): Map<String, JsonElement> {
            val key = keys[i]
            val copy = LinkedHashMap(obj)
            if (i == keys.size - 1) {
                if (next == null) copy.remove(key) else copy[key] = next!!
                return copy
            }
            val child = copy[key] as? JsonObject
            if (child == null && next == null) return copy
            val walked = walk(child ?: JsonObject(emptyMap()), i + 1)
            if (walked.isEmpty()) copy.remove(key) else copy[key] = JsonObject(walked)
            return copy
        }
        return JsonObject(walk(document, 0))
    }

    // ── The document's sources and extensions ───────────────────────────

    data class SourceWarning(val path: String, val message: String)
    data class Source(val kind: String, val ref: String, val linked: Boolean, val warnings: List<SourceWarning>)
    data class Extension(
        val name: String,
        val version: String,
        val requires: String,
        val platforms: List<String>?,
        val components: List<String>,
    )

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    /** The document's `sources` (malformed entries skipped). */
    fun sources(document: JsonObject?): List<Source> = (document?.get("sources") as? JsonArray).orEmpty().mapNotNull { raw ->
        val o = raw as? JsonObject ?: return@mapNotNull null
        Source(
            kind = o.str("kind") ?: "manual",
            ref = o.str("ref").orEmpty(),
            linked = (o["linked"] as? JsonPrimitive)?.booleanOrNull == true,
            warnings = (o["warnings"] as? JsonArray).orEmpty().mapNotNull { w ->
                val wo = w as? JsonObject ?: return@mapNotNull null
                SourceWarning(wo.str("path").orEmpty(), wo.str("message").orEmpty())
            },
        )
    }

    /** The document's `extensions` (malformed entries skipped). */
    fun extensions(document: JsonObject?): List<Extension> = (document?.get("extensions") as? JsonArray).orEmpty().mapNotNull { raw ->
        val o = raw as? JsonObject ?: return@mapNotNull null
        Extension(
            name = o.str("name") ?: return@mapNotNull null,
            version = o.str("version").orEmpty(),
            requires = o.str("requires").orEmpty(),
            platforms = (o["platforms"] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.content },
            components = (o["components"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.content },
        )
    }

    /** Unlink: the document without the source [ref] (the next save's `unlink`). */
    fun withoutSource(document: JsonObject, ref: String): JsonObject {
        val list = (document["sources"] as? JsonArray) ?: return document
        val kept = list.filterNot { ((it as? JsonObject)?.get("ref") as? JsonPrimitive)?.content == ref }
        return JsonObject(LinkedHashMap(document).apply { put("sources", JsonArray(kept)) })
    }

    /** The document's guidance (markdown) or empty. */
    fun guidance(document: JsonObject?): String = document?.str("guidance").orEmpty()

    fun withGuidance(document: JsonObject, guidance: String): JsonObject =
        JsonObject(LinkedHashMap(document).apply { if (guidance.isEmpty()) remove("guidance") else put("guidance", JsonPrimitive(guidance)) })
}

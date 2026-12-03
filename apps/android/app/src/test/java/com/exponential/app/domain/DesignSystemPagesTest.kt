package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2329: design-system-pages.json replays against [DesignSystemPages]
 * (TS `design-system-pages.test.ts`, desktop and iOS ExpCore the same cases).
 */
class DesignSystemPagesTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("design-system-pages.json")).jsonObject }
    private val model: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("design-systems.json")).jsonObject }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content
    private fun cases(key: String): List<JsonObject> = fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }
    private fun strings(e: JsonElement?): List<String> = (e as JsonArray).map { it.jsonPrimitive.content }

    /** Numbers compared by value (`32` = `32.0`), objects by key. */
    private fun norm(e: JsonElement?): Any? = when (e) {
        null, is JsonNull -> null
        is JsonObject -> e.mapValues { norm(it.value) }
        is JsonArray -> e.map(::norm)
        is JsonPrimitive -> if (e.isString) e.content else e.content.toDoubleOrNull() ?: e.content
    }

    @Test
    fun `hex cases`() {
        for (case in cases("hexCases")) {
            val expected = case.getValue("expected").let { if (it is kotlinx.serialization.json.JsonNull) null else it.jsonPrimitive.content }
            assertEquals(case.getValue("input").jsonPrimitive.content, expected, DesignSystemPages.normalizeHex(case.getValue("input").jsonPrimitive.content))
        }
    }

    @Test
    fun `copy equals the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        val mine: Map<String, Any> = linkedMapOf(
            "title" to DesignSystemPages.Copy.TITLE,
            "new" to DesignSystemPages.Copy.NEW,
            "newMenu" to DesignSystemPages.Copy.NEW_MENU,
            "untitled" to DesignSystemPages.Copy.UNTITLED,
            "empty" to DesignSystemPages.Copy.EMPTY,
            "defaultPill" to DesignSystemPages.Copy.DEFAULT_PILL,
            "draft" to DesignSystemPages.Copy.DRAFT,
            "version" to DesignSystemPages.Copy.VERSION,
            "versionWithDraft" to DesignSystemPages.Copy.VERSION_WITH_DRAFT,
            "edit" to DesignSystemPages.Copy.EDIT,
            "save" to DesignSystemPages.Copy.SAVE,
            "savedToast" to DesignSystemPages.Copy.SAVED_TOAST,
            "publish" to DesignSystemPages.Copy.PUBLISH,
            "publishedToast" to DesignSystemPages.Copy.PUBLISHED_TOAST,
            "menu" to DesignSystemPages.Copy.MENU,
            "deleteTitle" to DesignSystemPages.Copy.DELETE_TITLE,
            "deleteBody" to DesignSystemPages.Copy.DELETE_BODY,
            "deleteConfirm" to DesignSystemPages.Copy.DELETE_CONFIRM,
            "modes" to DesignSystemPages.Copy.MODES,
            "sections" to DesignSystemPages.Copy.SECTIONS,
            "tabs" to DesignSystemPages.Copy.TABS,
            "tokenGroups" to DesignSystemPages.Copy.TOKEN_GROUPS,
            "details" to DesignSystemPages.Copy.DETAILS,
            "reset" to DesignSystemPages.Copy.RESET,
            "colorInvalid" to DesignSystemPages.Copy.COLOR_INVALID,
            "unlink" to DesignSystemPages.Copy.UNLINK,
            "linked" to DesignSystemPages.Copy.LINKED,
            "warnings" to DesignSystemPages.Copy.WARNINGS,
            "sourceKinds" to DesignSystemPages.Copy.SOURCE_KINDS,
            "chatEmpty" to DesignSystemPages.Copy.CHAT_EMPTY,
            "noDevice" to DesignSystemPages.Copy.NO_DEVICE,
            "importTitles" to DesignSystemPages.Copy.IMPORT_TITLES,
            "importPaste" to DesignSystemPages.Copy.IMPORT_PASTE,
            "importName" to DesignSystemPages.Copy.IMPORT_NAME,
            "importApp" to DesignSystemPages.Copy.IMPORT_APP,
            "importSubmit" to DesignSystemPages.Copy.IMPORT_SUBMIT,
            "importedToast" to DesignSystemPages.Copy.IMPORTED_TOAST,
            "importedToastClean" to DesignSystemPages.Copy.IMPORTED_TOAST_CLEAN,
            "extensionIncompatible" to DesignSystemPages.Copy.EXTENSION_INCOMPATIBLE,
            "extensionPlatforms" to DesignSystemPages.Copy.EXTENSION_PLATFORMS,
        )
        assertEquals(copy.keys, mine.keys)
        for ((key, value) in mine) {
            val expected: Any = when (val raw = copy.getValue(key)) {
                is JsonObject -> raw.mapValues { it.value.jsonPrimitive.content }
                else -> raw.jsonPrimitive.content
            }
            assertEquals(key, expected, value)
        }
    }

    @Test
    fun `test ids equal the fixture`() {
        val ids = fixture.getValue("testIds").jsonObject
        val mine = linkedMapOf(
            "list" to DesignSystemPages.TestIds.LIST,
            "new" to DesignSystemPages.TestIds.NEW,
            "row" to DesignSystemPages.TestIds.ROW,
            "page" to DesignSystemPages.TestIds.PAGE,
            "edit" to DesignSystemPages.TestIds.EDIT,
            "version" to DesignSystemPages.TestIds.VERSION,
            "mode" to DesignSystemPages.TestIds.MODE,
            "specimen" to DesignSystemPages.TestIds.SPECIMEN,
            "editor" to DesignSystemPages.TestIds.EDITOR,
            "tabs" to DesignSystemPages.TestIds.TABS,
            "save" to DesignSystemPages.TestIds.SAVE,
            "publish" to DesignSystemPages.TestIds.PUBLISH,
            "importSheet" to DesignSystemPages.TestIds.IMPORT_SHEET,
        )
        assertEquals(ids.mapValues { it.value.jsonPrimitive.content }, mine)
    }

    @Test
    fun `constants equal the fixture and the model`() {
        assertEquals(strings(fixture["newMenu"]), DesignSystemPages.NEW_MENU)
        assertEquals(fixture.getValue("newMenuIcons").jsonObject.mapValues { it.value.jsonPrimitive.content }, DesignSystemPages.NEW_MENU_ICONS)
        assertEquals(fixture.getValue("menuIcons").jsonObject.mapValues { it.value.jsonPrimitive.content }, DesignSystemPages.MENU_ICONS)
        assertEquals(strings(fixture["modes"]), DesignSystemPages.MODES)
        assertEquals(fixture.str("defaultMode"), DesignSystemPages.DEFAULT_MODE)
        val tabs = fixture.getValue("tabs").jsonObject
        assertEquals(strings(tabs["wide"]), DesignSystemPages.TABS_WIDE)
        assertEquals(strings(tabs["phone"]), DesignSystemPages.TABS_PHONE)
        assertEquals(tabs.str("default"), DesignSystemPages.TAB_DEFAULT)
        assertEquals(tabs.str("phoneDefault"), DesignSystemPages.TAB_PHONE_DEFAULT)
        assertEquals(tabs.str("search"), DesignSystemPages.TAB_SEARCH)
        assertEquals(fixture.str("themeSchema"), DesignSystemPages.THEME_SCHEMA)
        assertEquals(fixture.str("editorTitle"), DesignSystemPages.EDITOR_TITLE)
        assertEquals(fixture.str("brief"), DesignSystemPages.BRIEF)
        assertEquals(strings(fixture["fontFamilies"]), DesignSystemPages.FONT_FAMILIES)
        assertEquals(strings(fixture["monoFamilies"]), DesignSystemPages.MONO_FAMILIES)
        assertEquals(model.getValue("catalogMajor").jsonPrimitive.int, DesignSystemPages.CATALOG_MAJOR)
        assertEquals(strings(model["platforms"]), DesignSystemPages.PLATFORMS)
        assertEquals(strings(model["builtinThemes"]), DesignSystemPages.BUILTIN_THEMES)
        assertEquals(model.str("defaultTheme"), DesignSystemPages.DEFAULT_THEME)
        assertEquals(strings(model["densities"]), DesignSystemPages.DENSITIES)
        assertEquals(strings(model["iconStyles"]), DesignSystemPages.ICON_STYLES)
        assertEquals(model.getValue("errors").jsonObject.str("revisionConflict"), DesignSystemPages.ERROR_REVISION_CONFLICT)
        val imports = fixture.getValue("imports").jsonObject
        assertEquals(strings(imports["kinds"]), DesignSystemPages.Imports.KINDS)
        assertEquals(imports.getValue("sourceKind").jsonObject.mapValues { it.value.jsonPrimitive.content }, DesignSystemPages.Imports.SOURCE_KIND)
        assertEquals(imports.getValue("contentMaxBytes").jsonPrimitive.int, DesignSystemPages.Imports.CONTENT_MAX_BYTES)
        val warning = imports.getValue("screenshotWarning").jsonObject
        assertEquals(warning.str("path"), DesignSystemPages.Imports.SCREENSHOT_WARNING_PATH)
        assertEquals(warning.str("message"), DesignSystemPages.Imports.SCREENSHOT_WARNING_MESSAGE)
        assertEquals(imports.str("screenshotPrompt"), DesignSystemPages.Imports.SCREENSHOT_PROMPT)
        // Every icon is a concept the app draws.
        for (concept in DesignSystemPages.NEW_MENU_ICONS.values + DesignSystemPages.MENU_ICONS.values) {
            assertTrue(concept, com.exponential.app.ui.icons.ExpIcons.byConcept(concept) != null)
        }
    }

    @Test
    fun `token groups equal the fixture`() {
        val groups = fixture.getValue("tokenGroups").jsonArray.map { it.jsonObject }
        assertEquals(groups.size, DesignSystemPages.TOKEN_GROUPS.size)
        groups.zip(DesignSystemPages.TOKEN_GROUPS).forEach { (json, group) ->
            assertEquals(json.str("id"), group.id)
            assertEquals((json["modeSwitch"] as? JsonPrimitive)?.boolean ?: false, group.modeSwitch)
            val fields = json.getValue("fields").jsonArray.map { it.jsonObject }
            assertEquals(fields.size, group.fields.size)
            fields.zip(group.fields).forEach { (f, field) ->
                val expected = DesignSystemPages.TokenField(
                    path = f.str("path")!!,
                    label = f.str("label")!!,
                    kind = f.str("kind")!!,
                    options = f.str("options"),
                    min = f.str("min")?.toDouble(),
                    max = f.str("max")?.toDouble(),
                    step = f.str("step")?.toDouble(),
                    unit = f.str("unit"),
                    resettable = (f["resettable"] as? JsonPrimitive)?.boolean,
                )
                assertEquals(expected, field)
                if (field.options != null) assertTrue(field.path, DesignSystemPages.fieldOptions(field).isNotEmpty())
            }
            assertTrue(group.id, DesignSystemPages.Copy.TOKEN_GROUPS.containsKey(group.id))
        }
    }

    @Test
    fun `specimen equals the fixture`() {
        val specimen = fixture.getValue("specimen").jsonObject
        assertEquals(specimen.getValue("screenHeight").jsonPrimitive.int, DesignSystemPages.SPECIMEN_SCREEN_HEIGHT)
        assertEquals(specimen["components"], Json.parseToJsonElement(DesignSystemPages.SPECIMEN_COMPONENTS_JSON))
        val screens = specimen.getValue("screens").jsonArray.map { it.jsonObject }
        assertEquals(screens.map { it.str("id") }, DesignSystemPages.SPECIMEN_SCREENS.map { it.id })
        assertEquals(screens.map { it.str("title") }, DesignSystemPages.SPECIMEN_SCREENS.map { it.title })
        assertEquals(screens.map { it["surface"] }, DesignSystemPages.SPECIMEN_SCREENS.map { Json.parseToJsonElement(it.surfaceJson) })
        // Every specimen surface parses as a card surface the renderer paints.
        val all = listOf(DesignSystemPages.SPECIMEN_COMPONENTS_JSON) + DesignSystemPages.SPECIMEN_SCREENS.map { it.surfaceJson }
        for (json in all) assertTrue(SessionTree.cardSurface(Json.parseToJsonElement(json))?.readable == true)
    }

    @Test
    fun `navRow equals settings-nav`() {
        val nav = fixture.getValue("navRow").jsonObject
        val row = SettingsNav.row(nav.str("id")!!)
        assertEquals(nav.str("label"), row.label)
        assertEquals(nav.str("icon"), row.icon)
        assertEquals(nav.str("group"), row.group)
        assertEquals(nav.str("visible"), row.visible)
        assertEquals(nav.getValue("phone").jsonPrimitive.boolean, row.phone)
        val team = SettingsNavGroups.PHONE_TEAM
        assertEquals(team.indexOf(nav.str("after")!!) + 1, team.indexOf(nav.str("id")!!))
        assertEquals(nav.str("label"), DesignSystemPages.Copy.TITLE)
    }

    @Test
    fun listCases() {
        for (case in cases("listCases")) {
            val systems = case.getValue("systems").jsonArray.map { it.jsonObject }.map {
                DesignSystemPages.ListInput(
                    id = it.str("id")!!,
                    name = it.str("name")!!,
                    description = it.str("description")!!,
                    publishedVersion = it.getValue("publishedVersion").jsonPrimitive.int,
                    hasDraft = it.getValue("hasDraft").jsonPrimitive.boolean,
                )
            }
            val expected = case.getValue("expected").jsonArray.map { it.jsonObject }.map {
                DesignSystemPages.ListRow(it.str("id")!!, it.str("title")!!, it.str("caption"), it.str("pill"), it.str("meta")!!)
            }
            assertEquals(case.str("name"), expected, DesignSystemPages.listRows(systems, case.str("teamDefaultId")))
        }
    }

    @Test
    fun versionCases() {
        for (case in cases("versionCases")) {
            val expected = case.getValue("expected").jsonArray.map { it.jsonObject }.map {
                val value = it.getValue("value").jsonPrimitive
                DesignSystemPages.VersionOption(if (value.isString) null else value.int, it.str("label")!!)
            }
            // `draft` is the only string value.
            case.getValue("expected").jsonArray.map { it.jsonObject.getValue("value").jsonPrimitive }
                .filter { it.isString }.forEach { assertEquals("draft", it.content) }
            val actual = DesignSystemPages.versionOptions(
                case.getValue("publishedVersion").jsonPrimitive.int,
                case.getValue("hasDraft").jsonPrimitive.boolean,
            )
            assertEquals(case.str("name"), expected, actual)
        }
    }

    @Test
    fun menuCases() {
        for (case in cases("menuCases")) {
            val actual = DesignSystemPages.detailMenu(
                hasDraft = case.getValue("hasDraft").jsonPrimitive.boolean,
                isDefault = case.getValue("isDefault").jsonPrimitive.boolean,
                editor = case.getValue("editor").jsonPrimitive.boolean,
            )
            assertEquals(case.str("name"), strings(case["expected"]), actual)
            for (item in actual.filter { it != "separator" }) assertTrue(item, DesignSystemPages.Copy.MENU.containsKey(item))
        }
    }

    @Test
    fun tabCases() {
        for (case in cases("tabCases")) {
            val actual = DesignSystemPages.editorTab(case.getValue("phone").jsonPrimitive.boolean, case.str("requested"))
            assertEquals(case.str("name"), case.str("expected"), actual)
        }
    }

    @Test
    fun stampCases() {
        for (case in cases("stampCases")) {
            val version = case.getValue("version").jsonPrimitive.let { if (it.isString) null else it.int }
            val actual = DesignSystemPages.stampTheme(
                case.getValue("document").jsonObject,
                case.str("systemId")!!,
                case.str("systemName")!!,
                version,
            )
            assertEquals(case.str("name"), case.getValue("expected"), actual)
            // `$schema`, id, name first.
            assertEquals(listOf("\$schema", "id", "name"), actual.keys.take(3))
        }
    }

    @Test
    fun fieldCases() {
        for (case in cases("fieldCases")) {
            val document = case.getValue("document").jsonObject
            val path = case.str("path")!!
            val mode = case.str("mode")!!
            val actual = DesignSystemPages.setField(document, path, mode, case["value"])
            assertEquals(case.str("name"), norm(case["expected"]), norm(actual))
            assertEquals(case.str("name"), norm(case["expectedValue"]), norm(DesignSystemPages.fieldValue(actual, path, mode)))
            // The input document is never changed.
            assertEquals(case.getValue("document"), document)
        }
    }

    @Test
    fun warningCountCases() {
        for (case in cases("warningCountCases")) {
            assertEquals(case.str("expected"), DesignSystemPages.warningCount(case.getValue("n").jsonPrimitive.int))
        }
    }

    @Test
    fun extensionCases() {
        for (case in cases("extensionCases")) {
            val ext = case.getValue("extension").jsonObject
            val platforms = (ext["platforms"] as? JsonArray)?.map { it.jsonPrimitive.content }
            assertEquals(case.str("name"), case.str("expected"), DesignSystemPages.extensionWarning(ext.str("requires")!!, platforms))
        }
    }

    @Test
    fun `editor title and brief`() {
        assertEquals("Brand design system", DesignSystemPages.editorTitle("Brand"))
        assertEquals("Untitled design system design system", DesignSystemPages.editorTitle(""))
        val brief = DesignSystemPages.editorBrief("abc", "Brand")
        assertTrue(brief.contains("**Brand** (id abc)"))
        assertTrue(!brief.contains("{id}") && !brief.contains("{name}"))
    }

    @Test
    fun `sources, extensions and unlink`() {
        val doc = Json.parseToJsonElement(
            """{"format":1,"theme":{"extends":"exponential"},"sources":[{"kind":"app-express-package","ref":"kit@1.0.0","linked":true,"warnings":[{"path":"theme.recipes","message":"m"}]},{"kind":"css","ref":"a.css","linked":false,"warnings":[]}],"extensions":[{"name":"kit","version":"1.0.0","requires":"^1","components":["A","B"]}]}""",
        ).jsonObject
        val sources = DesignSystemPages.sources(doc)
        assertEquals(listOf("kit@1.0.0", "a.css"), sources.map { it.ref })
        assertEquals(listOf(true, false), sources.map { it.linked })
        assertEquals(1, sources[0].warnings.size)
        assertEquals(listOf("A", "B"), DesignSystemPages.extensions(doc).single().components)
        val unlinked = DesignSystemPages.withoutSource(doc, "kit@1.0.0")
        assertEquals(listOf("a.css"), DesignSystemPages.sources(unlinked).map { it.ref })
        assertEquals("compact", DesignSystemPages.density(Json.parseToJsonElement("""{"density":"compact"}""").jsonObject))
        assertEquals("default", DesignSystemPages.density(null))
        assertEquals("Published v3", DesignSystemPages.publishedToast(3))
        assertEquals("Imported", DesignSystemPages.importedToast(0))
        assertEquals("Imported with 2 warnings to review", DesignSystemPages.importedToast(2))
    }
}

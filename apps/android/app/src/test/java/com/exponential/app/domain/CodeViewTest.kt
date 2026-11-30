package com.exponential.app.domain

import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2227: [CodeView] builds the SAME genUI trees and rule values as web
 * `apps/web/src/lib/code-view.ts`: `fixtures/code-view.json` replayed whole
 * (`cases`, `commitsCases`, `splitCases`, `hrefCases`, `bytesCases`,
 * `ageCases`, `locCases`, `infoCases`, `treeItemCases`, the copy). A case's
 * input is built from `world` like web `code-view-replay.ts`.
 */
class CodeViewTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("code-view.json")).jsonObject }
    private val json = Json { ignoreUnknownKeys = true }

    private class World(
        val now: String,
        val repo: CodeView.Repo,
        val refs: CodeRefs,
        val commitCount: Int?,
        val folders: Map<String, CodeTree>,
        val lastCommits: Map<String, CodeLastCommits>,
        val blobs: Map<String, CodeBlob>,
        val blame: Map<String, CodeBlame>,
        val files: CodeFiles,
        val log: CodeLog,
    )

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.contentOrNull

    private val base: World by lazy {
        val w = fixture.getValue("world").jsonObject
        val r = w.getValue("repo").jsonObject
        World(
            now = w.str("now")!!,
            repo = CodeView.Repo(r.str("fullName")!!, r.str("cloneUrl")!!),
            refs = json.decodeFromJsonElement(CodeRefs.serializer(), w.getValue("refs")),
            commitCount = (w["commitCount"] as? JsonPrimitive)?.intOrNull,
            folders = json.decodeFromJsonElement(MapSerializer(String.serializer(), CodeTree.serializer()), w.getValue("folders")),
            lastCommits = json.decodeFromJsonElement(MapSerializer(String.serializer(), CodeLastCommits.serializer()), w.getValue("lastCommits")),
            blobs = json.decodeFromJsonElement(MapSerializer(String.serializer(), CodeBlob.serializer()), w.getValue("blobs")),
            blame = json.decodeFromJsonElement(MapSerializer(String.serializer(), CodeBlame.serializer()), w.getValue("blame")),
            files = json.decodeFromJsonElement(CodeFiles.serializer(), w.getValue("files")),
            log = json.decodeFromJsonElement(CodeLog.serializer(), w.getValue("log")),
        )
    }

    private fun world(name: String?): World = when (name) {
        "empty" -> World(
            base.now, base.repo, CodeRefs(null, emptyList(), 0, 0), null, emptyMap(), emptyMap(), emptyMap(), emptyMap(),
            CodeFiles("", emptyList(), false), CodeLog(emptyList(), null),
        )
        "github" -> World(
            base.now, CodeView.Repo("acme/engine", "https://github.com/acme/engine.git"), base.refs, null,
            base.folders, base.lastCommits, base.blobs, base.blame, base.files, base.log,
        )
        else -> base
    }

    private fun strings(e: JsonElement?): List<String> = (e as? JsonArray)?.map { it.jsonPrimitive.content } ?: emptyList()

    /** A case's own `refMatches` (absent = null). */
    private fun refMatches(c: JsonObject): List<CodeRef>? =
        (c["refMatches"] as? JsonArray)?.let { json.decodeFromJsonElement(ListSerializer(CodeRef.serializer()), it) }

    private fun route(o: JsonObject) = CodeView.Route(
        kind = o.str("kind")!!,
        ref = o.str("ref")!!,
        path = o.str("path") ?: "",
        selection = o.str("selection"),
        plain = (o["plain"] as? JsonPrimitive)?.booleanOrNull == true,
    )

    private fun caseInput(c: JsonObject): CodeView.Input {
        val w = world(c.str("world"))
        val route = route(c.getValue("route").jsonObject)
        val pending = strings(c["pending"])
        val file = route.kind == "blob" || route.kind == "blame"
        val folder = if (route.kind == "tree") w.folders[route.path] else null
        val readmeEntry = folder?.entries?.firstOrNull { it.kind == "file" && it.name.lowercase() == "readme.md" }
        fun <T> unless(key: String, value: T?): T? = if (key in pending) null else value
        return CodeView.Input(
            repo = w.repo,
            route = route,
            phone = (c["phone"] as? JsonPrimitive)?.booleanOrNull == true,
            now = w.now,
            refs = unless("refs", w.refs),
            refMatches = refMatches(c),
            folder = unless("folder", folder),
            lastCommits = unless(
                "lastCommits",
                if (route.kind == "tree") w.lastCommits[route.path] else if (file) w.lastCommits[CodeView.parentPath(route.path)] else null,
            ),
            readme = unless("readme", readmeEntry?.let { w.blobs[it.path] }),
            blob = unless("blob", if (file) w.blobs[route.path] else null),
            blame = unless("blame", if (route.kind == "blame") w.blame[route.path] else null),
            files = unless("files", w.files),
            expanded = strings(c["expanded"]),
            query = c.str("query") ?: "",
            commitCount = w.commitCount,
            pending = pending,
        )
    }

    /** Numbers compare by value (140 == 140.0). */
    private fun normalize(e: JsonElement): JsonElement = when (e) {
        is JsonObject -> JsonObject(e.mapValues { normalize(it.value) })
        is JsonArray -> JsonArray(e.map(::normalize))
        is JsonPrimitive -> if (!e.isString && e !is JsonNull) e.content.toDoubleOrNull()?.let(::JsonPrimitive) ?: e else e
    }

    private fun cases(key: String): List<JsonObject> = fixture.getValue(key).jsonArray.map { it.jsonObject }

    @Test
    fun `the Code tab screens are web's`() {
        val all = cases("cases")
        assertTrue(all.size >= 35)
        for (c in all) {
            val screen = CodeView.codeViewScreen(caseInput(c))
            val actual = buildJsonObject {
                put("title", screen.title)
                put("tabs", screen.tabs)
                put("tree", screen.tree)
            }
            assertEquals(c.str("name"), normalize(c.getValue("screen")), normalize(actual))
        }
    }

    @Test
    fun `the Commits tab trees are web's`() {
        val all = cases("commitsCases")
        assertTrue(all.isNotEmpty())
        for (c in all) {
            val w = world(c.str("world"))
            val pending = strings(c["pending"])
            val lastPage = (c["lastPage"] as? JsonPrimitive)?.booleanOrNull == true
            val log = if ("log" in pending) null else if (lastPage) w.log.copy(next = null) else w.log
            val tree = CodeView.codeCommitsTree(
                CodeView.CommitsInput(
                    repo = w.repo,
                    ref = c.str("ref")!!,
                    path = c.str("path") ?: "",
                    phone = (c["phone"] as? JsonPrimitive)?.booleanOrNull == true,
                    utcOffsetMinutes = (c["utcOffsetMinutes"] as? JsonPrimitive)?.intOrNull ?: 60,
                    refs = w.refs,
                    refMatches = refMatches(c),
                    log = log,
                    loadingMore = false,
                    pending = pending,
                ),
            )
            assertEquals(c.str("name"), normalize(c.getValue("tree")), normalize(tree))
        }
    }

    @Test
    fun `split cases`() {
        val all = cases("splitCases")
        assertTrue(all.isNotEmpty())
        for (c in all) {
            val (ref, path) = CodeView.parseCodeSplat(c.str("splat")!!, strings(c["refs"]))
            assertEquals(c.str("splat"), c.getValue("expected"), buildJsonObject { put("ref", ref); put("path", path) })
        }
    }

    @Test
    fun `candidate cases`() {
        val all = cases("candidateCases")
        assertTrue(all.isNotEmpty())
        for (c in all) assertEquals(c.str("splat"), strings(c["expected"]), CodeView.codeSplatCandidates(c.str("splat")!!))
    }

    @Test
    fun `old servers without counts count the page`() {
        val refs = json.decodeFromString(CodeRefs.serializer(), """{"defaultBranch":"main","refs":[{"name":"main","kind":"branch","sha":"a"},{"name":"v1","kind":"tag","sha":"b"},{"name":"dev","kind":"branch","sha":"c"}]}""")
        assertEquals(2, refs.branchCount)
        assertEquals(1, refs.tagCount)
    }

    @Test
    fun `href cases`() {
        val all = cases("hrefCases")
        assertTrue(all.isNotEmpty())
        for (c in all) {
            assertEquals(c.toString(), c.str("expected"), CodeView.codeHref(c.str("kind")!!, c.str("ref")!!, c.str("path") ?: "", c.str("selection")))
        }
    }

    @Test
    fun `bytes cases`() {
        val all = fixture.getValue("bytesCases").jsonArray
        assertTrue(all.isNotEmpty())
        for (c in all) {
            val o = c.jsonObject
            val bytes = o.getValue("bytes").jsonPrimitive.long
            assertEquals("$bytes", o.str("expected"), CodeView.formatBytes(bytes))
        }
    }

    @Test
    fun `age cases`() {
        val all = cases("ageCases")
        assertTrue(all.isNotEmpty())
        for (c in all) assertEquals(c.toString(), c.str("expected"), CodeView.shortAge(c.str("at")!!, c.str("now")!!))
    }

    @Test
    fun `loc cases`() {
        val all = cases("locCases")
        assertTrue(all.isNotEmpty())
        for (c in all) assertEquals(c.str("text"), c.getValue("expected").jsonPrimitive.content.toInt(), CodeView.codeLoc(c.str("text")!!))
    }

    @Test
    fun `rank cases`() {
        val all = cases("rankCases")
        assertTrue(all.isNotEmpty())
        for (c in all) {
            val paths = (c["paths"] as? JsonArray)?.map { it.jsonPrimitive.content } ?: base.files!!.paths
            val want = (c.getValue("expected") as JsonArray).map { it.jsonPrimitive.content }
            assertEquals(c.toString(), want, CodeView.rankGotoPaths(paths, c.str("query")!!))
        }
    }

    @Test
    fun `info cases`() {
        val expected = cases("infoCases")
        assertTrue(expected.isNotEmpty())
        // web replays every world blob, in the world's order.
        assertEquals(
            expected.map { it.str("path") to it.str("expected") },
            base.blobs.values.map { it.path to CodeView.blobInfo(it) },
        )
    }

    @Test
    fun `tree item cases`() {
        val all = cases("treeItemCases")
        assertTrue(all.isNotEmpty())
        for (c in all) {
            val route = route(c.getValue("route").jsonObject)
            val open = CodeView.codeTreeOpen(route, strings(c["expanded"]))
            assertEquals(c.toString(), strings(c["open"]), open)
            assertEquals(c.toString(), normalize(c.getValue("items")), normalize(JsonArray(CodeView.codeTreeItems(base.files.paths, open.toSet()))))
        }
    }

    @Test
    fun `copy matches the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        val c = CodeView.Copy
        val flat = mapOf(
            "ref" to c.REF, "clone" to c.CLONE, "copyClone" to c.COPY_CLONE, "copyCloneUrl" to c.COPY_CLONE_URL,
            "branch" to c.BRANCH, "branches" to c.BRANCHES, "tag" to c.TAG, "tags" to c.TAGS, "goToFile" to c.GO_TO_FILE,
            "commit" to c.COMMIT, "commits" to c.COMMITS, "history" to c.HISTORY, "historyFor" to c.HISTORY_FOR,
            "files" to c.FILES, "file" to c.FILE, "filesCount" to c.FILES_COUNT, "notFound" to c.NOT_FOUND,
            "preview" to c.PREVIEW, "code" to c.CODE, "blame" to c.BLAME, "raw" to c.RAW, "viewRaw" to c.VIEW_RAW,
            "copy" to c.COPY, "download" to c.DOWNLOAD, "copyLink" to c.COPY_LINK, "copyLinkTo" to c.COPY_LINK_TO,
            "more" to c.MORE, "line" to c.LINE, "lines" to c.LINES, "loc" to c.LOC, "lfs" to c.LFS, "binary" to c.BINARY,
            "tooLarge" to c.TOO_LARGE, "empty" to c.EMPTY, "emptyHint" to c.EMPTY_HINT, "unknownAuthor" to c.UNKNOWN_AUTHOR,
            "justNow" to c.JUST_NOW, "commitsOn" to c.COMMITS_ON, "noCommits" to c.NO_COMMITS, "loadMore" to c.LOAD_MORE,
            "copiedClone" to c.COPIED_CLONE, "copiedFile" to c.COPIED_FILE, "copiedLink" to c.COPIED_LINK, "copiedPath" to c.COPIED_PATH,
        )
        assertEquals(flat, copy.filterValues { it is JsonPrimitive }.mapValues { it.value.jsonPrimitive.content })
        assertEquals(
            mapOf("name" to c.COLUMN_NAME, "message" to c.COLUMN_MESSAGE, "age" to c.COLUMN_AGE),
            copy.getValue("columns").jsonObject.mapValues { it.value.jsonPrimitive.content },
        )
        assertEquals(
            mapOf("code" to c.TAB_CODE, "commits" to c.TAB_COMMITS),
            copy.getValue("tabs").jsonObject.mapValues { it.value.jsonPrimitive.content },
        )
        assertEquals(setOf("columns", "tabs"), copy.filterValues { it !is JsonPrimitive }.keys)
    }

    /** #EXP-2233: `repositories.lastCommits` / `log` carry the path's commit count (absent on an older server = null). */
    @Test
    fun theReadsCarryTheCommitCount() {
        val last = json.decodeFromString(CodeLastCommits.serializer(), """{"commit":"c","path":"","folder":null,"entries":{},"count":1284}""")
        assertEquals(1284, last.count)
        assertEquals(null, json.decodeFromString(CodeLastCommits.serializer(), """{"commit":"c","path":"","entries":{}}""").count)
        assertEquals(7, json.decodeFromString(CodeLog.serializer(), """{"commits":[],"next":null,"count":7}""").count)
    }

    /** #EXP-2235: the host finds Go to file's SearchList in either layout (the field to focus is its `search` part). */
    @Test
    fun goToFileFindsItsSearchList() {
        val ids = fixture.getValue("cases").jsonArray.map { it.jsonObject }
            .filter { it.getValue("route").jsonObject.str("kind") == "find" }
            .map { (it["phone"] as? JsonPrimitive)?.booleanOrNull to com.exponential.app.ui.repo.searchListId(it.getValue("screen").jsonObject.getValue("tree")) }
        assertTrue(ids.isNotEmpty())
        for ((phone, id) in ids) assertEquals(if (phone == true) "code-find" else "code-find.list", id)
        assertEquals(null, com.exponential.app.ui.repo.searchListId(fixture.getValue("cases").jsonArray[0].jsonObject.getValue("screen").jsonObject.getValue("tree")))
    }
}

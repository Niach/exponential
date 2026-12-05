package com.exponential.app.domain

import java.io.File as JavaFile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2452: [Diff] and [DiffTree] are thin wrappers over the Rust core,
 * which replays `fixtures/diff/{cases,summary,tree}.json` itself. This is ONE
 * thin replay THROUGH the wrappers: it proves the Kotlin model survives the
 * mapping both ways (`render` of every case byte exact, merged, summary,
 * unchanged runs, the tree).
 *
 * A case: `form: "pullFile"` → [Diff.fromPullFile]; `form: "hunks"` with a
 * `path` → [Diff.parsePatch]; every other → [Diff.parse].
 */
class DiffTest {

    private fun cases(name: String): List<JsonObject> =
        Json.parseToJsonElement(fixtureJson(name)).jsonArray.map { it.jsonObject }

    private fun JsonObject.text(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun parseCase(case: JsonObject): Diff.Parsed {
        val form = case.text("form")
        val pull = case["pullFile"]?.takeUnless { it is JsonNull }?.jsonObject
        if (form == "pullFile" && pull != null) {
            return Diff.Parsed(
                listOf(
                    Diff.fromPullFile(
                        pull.text("filename")!!,
                        pull.text("previous_filename"),
                        pull.text("status")!!,
                        pull.getValue("additions").jsonPrimitive.long,
                        pull.getValue("deletions").jsonPrimitive.long,
                        pull.text("patch"),
                    ),
                ),
            )
        }
        val path = case.text("path")
        if (form == "hunks" && path != null) {
            val status = case.text("status")?.let { Diff.Status.fromPullFile(it) } ?: Diff.Status.MODIFIED
            return Diff.Parsed(listOf(Diff.parsePatch(path, status, case.text("input") ?: "")))
        }
        return Diff.parse(case.text("input") ?: "")
    }

    @Test
    fun `every fixture case replays through the wrapper`() {
        val all = cases("cases.json")
        assertTrue(all.size >= 18)
        for (case in all) {
            val name = case.text("name")
            val parsed = parseCase(case)
            assertEquals(name, case.getValue("expected").jsonArray.map { it.jsonPrimitive.content }, Diff.render(parsed))
            case["expectedMerged"]?.takeUnless { it is JsonNull }?.jsonArray?.let { merged ->
                assertEquals("$name (merged)", merged.map { it.jsonPrimitive.content }, Diff.render(parsed.copy(files = Diff.mergeFilesByPath(parsed.files))))
            }
            val totals = Diff.totals(parsed.files)
            assertEquals(name, case.text("summary"), Diff.summaryLabel(totals.files, totals.additions, totals.deletions))
            val first = parsed.files.firstOrNull()
            val unchanged = first?.hunks?.mapIndexed { i, hunk ->
                if (i == 0) Diff.unchangedBefore(hunk) else Diff.unchangedBetween(first.hunks[i - 1], hunk)
            } ?: emptyList()
            assertEquals(name, case.getValue("unchanged").jsonArray.map { it.jsonPrimitive.int }, unchanged)
        }
        for (row in cases("summary.json")) {
            assertEquals(
                row.toString(),
                row.text("expected"),
                Diff.summaryLabel(row.getValue("files").jsonPrimitive.int, row.getValue("additions").jsonPrimitive.int, row.getValue("deletions").jsonPrimitive.int),
            )
        }
    }

    @Test
    fun `every tree case replays through the wrapper`() {
        for (case in cases("tree.json")) {
            val files = case.getValue("files").jsonArray.map { row ->
                val file = row.jsonObject
                Diff.File(path = file.text("path")!!, additions = file.getValue("additions").jsonPrimitive.int, deletions = file.getValue("deletions").jsonPrimitive.int)
            }
            assertEquals(
                case.text("name"),
                case.getValue("expected").jsonArray.map { it.jsonPrimitive.content },
                DiffTree.renderDiffTree(DiffTree.diffFileTree(files, case.text("query") ?: "")),
            )
        }
        // A directory's index is -1, a file keeps its input index.
        val tree = DiffTree.diffFileTree(listOf("src/b.ts", "src/a.ts", "top.ts").map { Diff.File(path = it, additions = 1) })
        assertEquals(
            listOf(Triple(DiffTree.Kind.DIR, "src", -1), Triple(DiffTree.Kind.FILE, "top.ts", 2)),
            tree.map { Triple(it.kind, it.path, it.index) },
        )
        assertEquals(listOf("src/a.ts" to 1, "src/b.ts" to 0), tree[0].children.map { it.path to it.index })
    }

    /** Kotlin-side (no core export): GitHub's status vocabulary. */
    @Test
    fun `githubs status vocabulary maps onto ours`() {
        assertEquals(Diff.Status.ADDED, Diff.Status.fromPullFile("added"))
        assertEquals(Diff.Status.REMOVED, Diff.Status.fromPullFile("removed"))
        assertEquals(Diff.Status.RENAMED, Diff.Status.fromPullFile("renamed"))
        assertEquals(Diff.Status.COPIED, Diff.Status.fromPullFile("copied"))
        assertEquals(Diff.Status.MODIFIED, Diff.Status.fromPullFile("changed"))
        assertEquals(Diff.Status.MODIFIED, Diff.Status.fromPullFile("something-new"))
    }
}

/**
 * The contract fixture, located relative to the Gradle test working directory
 * (the `app` module dir) with fallbacks so the suite also runs from the
 * `apps/android` dir or the repo root.
 */
private fun fixtureJson(name: String): String {
    val candidates = listOf(
        "../../../packages/domain-contract/fixtures/diff/$name",
        "../../packages/domain-contract/fixtures/diff/$name",
        "packages/domain-contract/fixtures/diff/$name",
    )
    val file = candidates.map(::JavaFile).firstOrNull { it.isFile }
        ?: error("$name not found from ${JavaFile(".").absolutePath}")
    return file.readText()
}

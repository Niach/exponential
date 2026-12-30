package com.exponential.app.domain

import java.io.File
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2975: replays `fixtures/diff/viewed.json`, then the marks' own rules. */
class DiffViewedTest {
    @Serializable
    private data class Fixture(val cases: List<Case>)

    @Serializable
    private data class Row(val key: String?, val viewed: Boolean)

    @Serializable
    private data class Expected(
        val viewed: List<Boolean>,
        val label: String,
        val all: Boolean,
        val next: Int?,
        val action: String,
        val resume: Int?,
    )

    @Serializable
    private data class Case(
        val name: String,
        val files: List<Row>,
        val overrides: Map<String, Boolean>,
        val complete: Boolean,
        val from: Int?,
        val expected: Expected,
    )

    private fun fixture(): Fixture {
        val path = "packages/domain-contract/fixtures/diff/viewed.json"
        val file = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, path) }.first { it.exists() }
        return Json { ignoreUnknownKeys = true }.decodeFromString(Fixture.serializer(), file.readText())
    }

    @Test
    fun `every fixture case replays`() {
        val cases = fixture().cases
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val viewed = DiffViewed.resolve(case.files.map { DiffViewed.File(it.key, it.viewed) }, case.overrides)
            assertEquals(
                case.name,
                case.expected,
                Expected(
                    viewed = viewed,
                    label = DiffViewed.label(viewed, case.complete),
                    all = DiffViewed.all(viewed, case.complete),
                    next = DiffViewed.next(viewed, case.from),
                    action = DiffViewed.action(viewed, case.from),
                    resume = DiffViewed.resume(viewed),
                ),
            )
        }
        assertEquals("2 of 3", DiffViewed.position(1, 3))
    }

    private fun loaded(vararg keys: String) =
        DiffViewed.Marks().loaded(keys.map { DiffViewed.File(it, false) }, complete = true, known = emptySet())

    private fun DiffViewed.Marks.marked(key: String) = set(key, true).let { it.settled(key, it.lastId, saved = true) }

    @Test
    fun `a new commit makes a changed file unread again`() {
        val both = loaded("a", "b").marked("a").marked("b")
        assertTrue(both.all)
        val after = both.loaded(
            listOf(DiffViewed.File("a2", false), DiffViewed.File("b", true)),
            complete = true,
            known = both.settledMarks,
        )
        assertEquals(listOf(false, true), after.viewed)
        assertEquals("1 of 2 viewed", after.label)
    }

    @Test
    fun `a refused mark goes back and a late answer never undoes a newer one`() {
        val first = loaded("a").set("a", true)
        val second = first.set("a", false)
        assertEquals(second, second.settled("a", first.lastId, saved = false))
        val third = second.set("a", true)
        assertEquals(listOf(true), third.settled("a", second.lastId, saved = false).viewed)
        assertEquals(listOf(false), third.settled("a", third.lastId, saved = false).viewed)
    }

    @Test
    fun `a read that started before a mark keeps it`() {
        val before = loaded("a")
        val marked = before.marked("a")
        val unread = listOf(DiffViewed.File("a", false))
        val kept = marked.loaded(unread, complete = true, known = before.settledMarks)
        assertEquals(listOf(true), kept.viewed)
        // Taken back on another device: the next read says so.
        assertEquals(listOf(false), kept.loaded(unread, complete = true, known = kept.settledMarks).viewed)
    }
}

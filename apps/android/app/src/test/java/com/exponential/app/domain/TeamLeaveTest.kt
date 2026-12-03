package com.exponential.app.domain

import at.exponential.ui.json.JsonValue
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #FEED-328: replays `packages/domain-contract/fixtures/team-leave.json`'s
// `dropCases` whole (TS `team-leave.test.ts`, desktop `domain::team_leave`,
// iOS `TeamLeaveTests`) and locks the landing + failure copy.
class TeamLeaveTest {
    private fun read(relative: String): JsonValue {
        val candidates = listOf("../../../$relative", "../../$relative", relative)
        val file = candidates.map(::File).firstOrNull { it.isFile } ?: error("$relative not found from ${File(".").absolutePath}")
        return JsonValue.parse(file.readText())
    }

    private val fixture = read("packages/domain-contract/fixtures/team-leave.json")

    @Test
    fun `dropCases`() {
        val cases = fixture["dropCases"]!!.array!!
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val tables = case["tables"]!!.array!!.map { t ->
                TeamLeave.SyncedTable(t["name"]!!.string!!, t["columns"]!!.array!!.map { it.string!! })
            }
            val expected = case["drops"]!!.array!!.map { d ->
                TeamLeave.Drop(d["table"]!!.string!!, d["column"]!!.string!!)
            }
            assertEquals(case["name"]!!.string, expected, TeamLeave.drops(tables))
        }
    }

    @Test
    fun `the landing and the failure toast match the fixture`() {
        assertEquals(TeamLeave.LANDING, fixture["landing"]!!["phone"]!!.string)
        assertEquals(TeamLeave.FAILURE_VERB, fixture["failure"]!!["verb"]!!.string)
        assertEquals(TeamLeave.FAILURE_THING, fixture["failure"]!!["thing"]!!.string)
    }
}

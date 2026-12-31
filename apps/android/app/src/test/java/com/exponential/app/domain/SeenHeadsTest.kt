package com.exponential.app.domain

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-3000 (merge-train.json `approvalChanges`, web `seen-head.ts`). */
class SeenHeadsTest {
    private fun call(id: String, vararg checks: String) =
        MergeTrain.approvalCall(listOf(MergeTrain.ApprovalPr(id, SeenHeads.of(id), checks.toList())), stack = false)

    @Test
    fun `after a refusal a press looks at the changes until they were on screen again`() {
        SeenHeads.shown("second-press", "a1")
        assertEquals("a1", call("second-press", "b2").headSha)
        SeenHeads.refused("second-press")
        assertEquals(MergeTrain.ApprovalCall(look = "second-press"), call("second-press", "b2"))
        // Loaded again, but only counted on the tab.
        SeenHeads.loaded("second-press", "b2", files = 3)
        assertEquals(MergeTrain.ApprovalCall(look = "second-press"), call("second-press", "b2"))
        SeenHeads.shown("second-press", "b2")
        assertEquals(MergeTrain.ApprovalCall(headSha = "b2"), call("second-press", "b2"))
    }

    @Test
    fun `changes of an unknown commit are never what an approval names`() {
        SeenHeads.refused("unknown-commit")
        SeenHeads.loaded("unknown-commit", null, files = 3)
        SeenHeads.shown("unknown-commit", null)
        assertEquals(MergeTrain.ApprovalCall(look = "unknown-commit"), call("unknown-commit", "b2"))
    }

    @Test
    fun `a refused stack marks the PR the server names`() {
        val landing = listOf(MergeTrain.LandingPr("stack-b", 1), MergeTrain.LandingPr("stack-t", 2))
        SeenHeads.shown("stack-b", "a1")
        SeenHeads.shown("stack-t", "c3")
        MergeTrain.approvalRefused("#1 has new commits. Look at them, then approve again.", landing).forEach(SeenHeads::refused)
        val prs = landing.map { MergeTrain.ApprovalPr(it.id, SeenHeads.of(it.id), listOf("z9")) }
        assertEquals(MergeTrain.ApprovalCall(look = "stack-b"), MergeTrain.approvalCall(prs, stack = true))
        assertEquals("c3", SeenHeads.of("stack-t").changes)
    }

    @Test
    fun `changes load again when refused, when another commit was shown, and on a press after a failure`() {
        val id = "loads-again"
        SeenHeads.shown(id, "b2")
        assertTrue(SeenHeads.loadsAgain(id, SeenHeads.Change.Refused, headSha = "b2", failed = false))
        assertTrue(SeenHeads.loadsAgain(id, SeenHeads.Change.Shown, headSha = "a1", failed = false))
        assertFalse(SeenHeads.loadsAgain(id, SeenHeads.Change.Shown, headSha = "b2", failed = false))
        assertTrue(SeenHeads.loadsAgain(id, SeenHeads.Change.Look, headSha = null, failed = true))
        assertFalse(SeenHeads.loadsAgain(id, SeenHeads.Change.Look, headSha = "b2", failed = false))
    }
}

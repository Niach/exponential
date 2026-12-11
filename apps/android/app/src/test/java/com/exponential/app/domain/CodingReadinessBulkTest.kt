package com.exponential.app.domain

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2207: the issue list's selection bar offers Start coding on a board
 * without a default repository once the TEAM has one (coding-readiness.json
 * `chatRepo` READINESS: `teamRepositoryCount` > 0 meets the repository step).
 */
class CodingReadinessBulkTest {
    @Test
    fun `a board without a default still codes when the team has a repository`() {
        assertTrue(CodingReadiness.bulkStartCodingVisible(null, 1, true))
        assertTrue(CodingReadiness.bulkStartCodingVisible(null, 2, null))
    }

    @Test
    fun `a board default alone is enough`() {
        assertTrue(CodingReadiness.bulkStartCodingVisible("r-1", 0, true))
    }

    @Test
    fun `no repository anywhere or a relay known off hides it`() {
        assertFalse(CodingReadiness.bulkStartCodingVisible(null, 0, true))
        assertFalse(CodingReadiness.bulkStartCodingVisible("r-1", 1, false))
    }
}

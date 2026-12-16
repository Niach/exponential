package com.exponential.app.data.ci

import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2782: the CI page reads every server; each row opens on its own. */
class CiOwnersTest {
    @Test
    fun `every id a row names maps to the server it came from`() {
        val owners = ciOwners(
            listOf(
                "acct-a" to listOf("pr1" to "chat1", "pr2" to null),
                "acct-b" to listOf("pr3" to "chat3"),
            ),
        ) { (id, chat) -> listOfNotNull(id, chat) }
        assertEquals(
            mapOf("pr1" to "acct-a", "chat1" to "acct-a", "pr2" to "acct-a", "pr3" to "acct-b", "chat3" to "acct-b"),
            owners,
        )
    }
}

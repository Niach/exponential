package com.exponential.app.ui.chat

import at.exponential.ui.host.MediaRule
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #FEED-323: the chat card host reads the instance account's Bearer at each
 * media request, never once at construction. A card built before the
 * accounts load (or before a sign-in rotates the token) got no rule, so an
 * AudioPlayer of `/api/attachments/<id>` streamed without auth (401) and stayed
 * silent, while the card's images (the interceptor reads the token late) worked.
 */
class CardSurfaceHostMediaTest {
    private fun host(token: () -> String?) = CardSurfaceHost("https://app.example.at/", token)

    @Test
    fun aTokenThatArrivesAfterTheHostIsBuiltIsUsed() {
        var token: String? = null
        val h = host { token }
        assertEquals(emptyList<MediaRule>(), h.mediaOptions.rules)
        token = "t1"
        assertEquals(listOf(MediaRule("https://app.example.at/api/attachments/", mapOf("Authorization" to "Bearer t1"))), h.mediaOptions.rules)
    }

    @Test
    fun aRotatedTokenReplacesTheOldOne() {
        var token: String? = "old"
        val h = host { token }
        token = "new"
        assertEquals("Bearer new", h.mediaOptions.rules.single().headers["Authorization"])
    }

    @Test
    fun theOriginIsTheInstanceWithoutItsTrailingSlash() {
        val o = host { "t" }.mediaOptions
        assertEquals("https://app.example.at", o.baseUrl)
        assertEquals(listOf("https"), o.schemes)
    }
}

package com.exponential.app.data.api

import com.exponential.app.data.net.NetworkStatus
import com.exponential.app.domain.TransportErrors
import io.ktor.http.HttpStatusCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// Server cap messages carry plan language that must never render in
// the app — trpcUserMessageFromBody swaps them for the neutral copy. Ordinary
// errors keep passing the server message through verbatim. Since EXP-219 this
// sanitization runs at TrpcClient's throw site, so every TrpcException message
// is user-presentable and trpcErrorMessage only supplies the non-tRPC fallback.
class TrpcErrorMessageTest {
    private fun trpcBody(message: String, code: String = "PRECONDITION_FAILED") =
        """{"error": {"data": {"code": "$code"}, "message": "$message"}}"""

    @Test
    fun storageCapReadsStorageFull() {
        val body = trpcBody("Your plan allows up to 500 MB of storage (attachments, session results, repositories and CI logs).")
        assertEquals("Team storage is full.", trpcUserMessageFromBody(body))
    }

    @Test
    fun teamCapIsNeutralizedInNestedJsonEnvelope() {
        val body = """{"error": {"json": {"message": "Your plan allows up to 10 teams."}}}"""
        assertEquals(LIMIT_NEUTRAL_MESSAGE, trpcUserMessageFromBody(body))
    }

    @Test
    fun ordinaryPreconditionFailedPassesThroughVerbatim() {
        val body = trpcBody("No repository linked to this board")
        assertEquals("No repository linked to this board", trpcUserMessageFromBody(body))
    }

    @Test
    fun unparsableBodyYieldsNull() {
        assertNull(trpcUserMessageFromBody("<html>bad gateway</html>"))
        assertNull(trpcUserMessageFromBody("""{"unrelated": true}"""))
        assertNull(trpcUserMessageFromBody(""))
    }

    @Test
    fun trpcExceptionMessagePassesThroughVerbatim() {
        val error = TrpcException("No repository linked to this board")
        assertEquals("No repository linked to this board", trpcErrorMessage(error, "fallback"))
    }

    @Test
    fun nonTrpcExceptionFallsBackToFallback() {
        assertEquals("fallback", trpcErrorMessage(RuntimeException("boom"), "fallback"))
    }

    // EXP-533: the New Issue screen rendered okhttp's `Unable to resolve host
    // "app.exponential.at": No address associated with hostname`. #EXP-2937:
    // and a slow server read as "You're offline" on a phone with Wi-Fi.
    @Test
    fun aRequestWithoutAnAnswerSaysWhatFailed() {
        val timeouts = listOf(
            java.net.SocketTimeoutException("timeout"),
            io.ktor.client.plugins.HttpRequestTimeoutException("https://x.test", 30_000),
        )
        val unreachable = listOf(
            java.net.UnknownHostException("Unable to resolve host"),
            java.nio.channels.UnresolvedAddressException(),
            java.net.ConnectException("Failed to connect to /10.0.2.2:3000"),
            java.net.NoRouteToHostException(),
            java.net.PortUnreachableException(),
            io.ktor.client.network.sockets.ConnectTimeoutException("Connect timeout has expired"),
            java.io.IOException("unexpected end of stream"),
            // ktor wraps engine exceptions: the cause chain decides.
            RuntimeException("request failed", java.net.UnknownHostException("no dns")),
        )
        for ((errors, kind) in listOf(timeouts to TransportErrors.Kind.Timeout, unreachable to TransportErrors.Kind.Unreachable)) {
            for (error in errors) {
                assertTrue(error.javaClass.simpleName, isTransportError(error))
                assertEquals(error.javaClass.simpleName, kind.copy, trpcErrorMessage(error, "fallback"))
                withoutNetwork {
                    assertEquals(TransportErrors.Kind.Offline.copy, trpcErrorMessage(error, "fallback"))
                }
            }
        }
    }

    private fun withoutNetwork(block: () -> Unit) {
        NetworkStatus.probe = { false }
        try {
            block()
        } finally {
            NetworkStatus.probe = { true }
        }
    }

    // A tRPC failure came back FROM the server, which proves it was reachable
    // — even a 5xx, and even when some IOException sits in its cause chain.
    @Test
    fun trpcExceptionIsNeverATransportFailure() {
        val error = TrpcException("Something went wrong", HttpStatusCode.InternalServerError)
        assertFalse(isTransportError(error))
        withoutNetwork { assertEquals("Something went wrong", trpcErrorMessage(error, "fallback")) }
    }

    @Test
    fun nonTransportThrowableIsNotOne() {
        assertFalse(isTransportError(IllegalStateException("No active account")))
        assertFalse(isTransportError(null))
        assertEquals("fallback", trpcErrorMessage(IllegalStateException("x"), "fallback"))
    }

    // EXP-725: a team create has to tell a cap from every other
    // refusal, and the message it renders deliberately no longer says which it
    // was — so the flag is decided at the throw site off the RAW body: the
    // shared prefix AND the PRECONDITION_FAILED code, never one alone.
    @Test
    fun planLimitFlagNeedsBothThePrefixAndTheCode() {
        val cap = trpcBody("Your plan allows up to 10 teams.")
        assertTrue(trpcErrorInfoFromBody(cap).isPlanLimit)
        assertEquals(LIMIT_NEUTRAL_MESSAGE, trpcErrorInfoFromBody(cap).message)
        assertEquals("PRECONDITION_FAILED", trpcErrorInfoFromBody(cap).code)

        // The prefix under a different code is not a cap.
        val wrongCode = trpcBody(
            "Your plan allows up to 10 teams.",
            code = "FORBIDDEN",
        )
        assertFalse(trpcErrorInfoFromBody(wrongCode).isPlanLimit)

        // …and an ordinary precondition failure is not one either.
        val ordinary = trpcBody("No repository linked to this board")
        assertFalse(trpcErrorInfoFromBody(ordinary).isPlanLimit)
    }

    // The nested `{error:{json:{…}}}` envelope carries the code in the same
    // place; the flag must survive it.
    @Test
    fun planLimitFlagSurvivesTheNestedJsonEnvelope() {
        val body = """{"error": {"json": {"message": "Your plan allows up to 10 teams.",""" +
            """ "data": {"code": "PRECONDITION_FAILED"}}}}"""
        val info = trpcErrorInfoFromBody(body)
        assertTrue(info.isPlanLimit)
        assertEquals(LIMIT_NEUTRAL_MESSAGE, info.message)
    }

    @Test
    fun isPlanLimitErrorOnlyFiresForAFlaggedTrpcException() {
        assertTrue(
            isPlanLimitError(
                TrpcException(
                    LIMIT_NEUTRAL_MESSAGE,
                    HttpStatusCode.PreconditionFailed,
                    code = "PRECONDITION_FAILED",
                    isPlanLimit = true,
                )
            )
        )
        assertFalse(isPlanLimitError(TrpcException("No repository linked to this board")))
        assertFalse(isPlanLimitError(java.net.UnknownHostException("offline")))
        assertFalse(isPlanLimitError(null))
    }
}

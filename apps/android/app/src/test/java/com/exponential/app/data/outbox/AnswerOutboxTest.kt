package com.exponential.app.data.outbox

import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.net.NetworkStatus
import com.exponential.app.domain.TransportErrors
import io.ktor.http.HttpStatusCode
import java.io.File
import java.io.IOException
import java.net.SocketTimeoutException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** #EXP-2937 (transport-errors.json THE ANSWER OUTBOX): an answer is never lost to a server that can't be reached. */
@OptIn(ExperimentalCoroutinesApi::class)
class AnswerOutboxTest {
    @get:Rule val folder = TemporaryFolder()

    private val file: File get() = File(folder.root, "answer-outbox.json")
    private val sent = mutableListOf<AnswerInput>()
    private var server: suspend (AnswerInput) -> Unit = {}
    private var accounts = setOf("a")
    private var card = AnswerOutbox.Card.Waiting

    private fun TestScope.outbox() = AnswerOutbox(
        file = file,
        scope = backgroundScope,
        send = { _, input ->
            server(input)
            sent += input
        },
        signedIn = { accounts },
        card = { _, _ -> card },
    )

    private val input = AnswerInput(messageId = "m", answer = "Ship it", answers = AnswerInput.questionAnswers(listOf("Ship it")))
    private val conflict = TrpcException("Already answered", HttpStatusCode.Conflict, code = "CONFLICT")

    @After
    fun network() {
        NetworkStatus.probe = { true }
    }

    @Test
    fun aTimedOutAnswerIsKeptAndGoesOutByItself() = runTest {
        val outbox = outbox()
        val notices = mutableListOf<AnswerOutbox.Notice>()
        backgroundScope.launch { outbox.notices.collect { notices += it } }
        runCurrent()
        server = { throw SocketTimeoutException("timeout") }
        assertEquals(AnswerOutbox.Result.Kept(TransportErrors.Kind.Timeout), outbox.answer("a", input, "the question"))
        runCurrent()
        assertEquals("one toast", listOf<AnswerOutbox.Notice>(AnswerOutbox.Notice.Kept(TransportErrors.Kind.Timeout)), notices)
        assertEquals("the card is locked", setOf("m"), outbox.locked.value)
        assertTrue(file.exists())

        advanceTimeBy(5_001)
        assertEquals("still down", emptyList<AnswerInput>(), sent)
        server = {}
        advanceTimeBy(10_001)
        assertEquals(listOf(input), sent)
        assertFalse("nothing left on the phone", file.exists())
        assertEquals("locked until its row syncs", setOf("m"), outbox.locked.value)
        assertEquals("no second toast", 1, notices.size)
    }

    @Test
    fun offlineIsSaidOnlyWithoutANetworkAndTheNetworkComingBackSends() = runTest {
        val outbox = outbox()
        NetworkStatus.probe = { false }
        server = { throw IOException("no route") }
        assertEquals(AnswerOutbox.Result.Kept(TransportErrors.Kind.Offline), outbox.answer("a", input, "the question"))
        server = {}
        outbox.kick()
        runCurrent()
        assertEquals("at once, not after the wait", listOf(input), sent)
    }

    @Test
    fun aRestartSendsWhatAnEarlierRunLeft() = runTest {
        server = { throw TrpcException("Request failed (HTTP 502)", HttpStatusCode.BadGateway) }
        assertEquals(AnswerOutbox.Result.Kept(TransportErrors.Kind.Unreachable), outbox().answer("a", input, "the question"))
        server = {}
        val next = outbox()
        next.start()
        runCurrent()
        assertEquals(listOf(input), sent)
        assertTrue(next.flush())
    }

    @Test
    fun leavingTheScreenDoesNotCancelTheSend() = runTest {
        val outbox = outbox()
        val gate = CompletableDeferred<Unit>()
        server = { gate.await() }
        val screen = launch { outbox.answer("a", input, "the question") }
        runCurrent()
        assertTrue("stored before it is sent", file.exists())
        screen.cancelAndJoin()
        gate.complete(Unit)
        runCurrent()
        assertEquals(listOf(input), sent)
    }

    @Test
    fun aRefusalIsThrownAndUnlocksTheCard() = runTest {
        val outbox = outbox()
        server = { throw conflict }
        try {
            outbox.answer("a", input, "the question")
            fail("refused")
        } catch (e: TrpcException) {
            assertEquals("Already answered", e.message)
        }
        assertEquals(emptySet<String>(), outbox.locked.value)
        assertFalse(file.exists())
    }

    @Test
    fun aLostTryThatLandedIsDoneNotAnError() = runTest {
        for (synced in listOf(false, true)) {
            val outbox = outbox()
            val notices = mutableListOf<AnswerOutbox.Notice>()
            backgroundScope.launch { outbox.notices.collect { notices += it } }
            runCurrent()
            card = AnswerOutbox.Card.Waiting
            server = { throw SocketTimeoutException("timeout") }
            outbox.answer("a", input, "the question")
            if (synced) card = AnswerOutbox.Card.Answered
            server = { throw if (synced) AssertionError("sent again") else conflict }
            assertTrue(outbox.flush())
            runCurrent()
            assertEquals("only the kept toast", 1, notices.size)
        }
    }

    @Test
    fun aLaterRefusalSaysSo() = runTest {
        val outbox = outbox()
        server = { throw SocketTimeoutException("timeout") }
        outbox.answer("a", input, "the plan")
        val notices = mutableListOf<AnswerOutbox.Notice>()
        backgroundScope.launch { outbox.notices.collect { notices += it } }
        server = { throw TrpcException("No access", HttpStatusCode.Forbidden, code = "FORBIDDEN") }
        assertTrue(outbox.flush())
        runCurrent()
        assertEquals(listOf<AnswerOutbox.Notice>(AnswerOutbox.Notice.Refused("answer", "the plan", "No access")), notices)
        assertEquals(emptySet<String>(), outbox.locked.value)
    }

    @Test
    fun aNewerAnswerTakesTheKeptOnesPlaceAndASignedOutAccountsGo() = runTest {
        val outbox = outbox()
        server = { throw SocketTimeoutException("timeout") }
        outbox.answer("a", input, "the question")
        val newer = input.copy(answer = "Wait")
        outbox.answer("a", newer, "the question")
        outbox.answer("gone", input.copy(messageId = "other"), "the question")
        server = {}
        assertTrue(outbox.flush())
        assertEquals(listOf(newer), sent)
    }
}

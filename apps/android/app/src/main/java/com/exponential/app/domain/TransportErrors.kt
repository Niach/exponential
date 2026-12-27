package com.exponential.app.domain

/**
 * #EXP-2937 (`fixtures/transport-errors.json`, its `$comment` is the spec):
 * what a request without an answer says, and the rules of the answer outbox
 * ([com.exponential.app.data.outbox.AnswerOutbox]). Mirrors: TS
 * `transport-errors.ts`, Swift ExpCore `TransportErrors`.
 */
object TransportErrors {
    enum class Failure { Timeout, Dns, Refused, Dropped }

    enum class Kind(val copy: String, val kept: String) {
        Offline(
            "You're offline. Check your connection and try again.",
            "You're offline. It goes out by itself when you're back online.",
        ),
        Timeout(
            "The server took too long to answer. Try again.",
            "The server took too long to answer. It goes out by itself.",
        ),
        Unreachable(
            "Couldn't reach the server. Try again.",
            "The server can't be reached right now. It goes out by itself.",
        ),
    }

    /** `Offline` only while the device itself has no network. */
    fun kind(failure: Failure, online: Boolean): Kind = when {
        !online -> Kind.Offline
        failure == Failure.Timeout -> Kind.Timeout
        else -> Kind.Unreachable
    }

    const val KEPT_TITLE = "Answer saved, not sent yet"

    val RETRY_SECONDS = listOf(5, 10, 20, 40, 60)

    val KEEP_STATUSES = setOf(502, 503, 504)

    enum class Outcome { Done, Keep, Refuse }

    /** [status] null = no response; [retry] = an earlier try got no answer. */
    fun outcome(status: Int?, code: String?, retry: Boolean): Outcome = when {
        status == null || status in KEEP_STATUSES -> Outcome.Keep
        status in 200..299 -> Outcome.Done
        retry && code == "CONFLICT" -> Outcome.Done
        else -> Outcome.Refuse
    }
}

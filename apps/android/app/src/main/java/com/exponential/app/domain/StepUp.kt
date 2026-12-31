package com.exponential.app.domain

/**
 * #EXP-2143 follow-up: "Confirm it's you" — the step-up sheet's reducer,
 * locked ×4 by `packages/domain-contract/fixtures/step-up.json` (web
 * `@exp/domain-contract/step-up`, desktop `domain::step_up`, iOS ExpCore
 * `StepUp`). A SESSION_NOT_FRESH refusal opens the sheet in place; a proof
 * marks the SAME session fresh and the refused action runs again.
 */
object StepUp {
    const val NOT_FRESH = "SESSION_NOT_FRESH"

    /** The person dismissed the system passkey prompt: no error. */
    const val CANCELLED = "CANCELLED"

    const val TITLE = "Confirm it's you"
    const val PASSKEY_BUTTON = "Use passkey"
    const val CONFIRM = "Continue"
    const val RESEND = "Send a new code"
    const val NOT_FRESH_COPY = "Sign in again to do this (your current session is older than a day)."

    /** The codes whose sentence is the server's own (it names the minutes). */
    val SERVER_MESSAGE = setOf("TOO_MANY_TRIES", "TOO_MANY_CODES")

    /** The code step of the Change email sheet (`changeEmail`). */
    object ChangeEmail {
        fun sent(email: String): String = "Enter the code we sent to $email. It expires in 10 minutes."

        /** What the new address ends, said before it is confirmed. */
        const val ENDS = "All other devices, API keys and connected apps will be signed out. " +
            "Computers that run agents have to be signed in again."
    }

    /** The sign-in screen's (`signIn`). */
    object SignIn {
        fun sent(email: String): String = "We sent a code to $email."

        /** The send is refused, the latest mailed code still signs in. */
        const val TOO_MANY_CODES = "TOO_MANY_CODES"
        const val ACCOUNT_NOT_LINKED = "An account with this email already exists but couldn't be linked to that " +
            "sign-in. Sign in another way, for example with a sign-in code, and add it under Account, or ask your admin."
    }

    /** `users.mintSignInLinkTicket` behind the gate: FORBIDDEN with this very sentence. */
    fun isNotFresh(trpcCode: String?, message: String?): Boolean =
        trpcCode == "FORBIDDEN" && message == NOT_FRESH_COPY

    enum class Method(val wire: String, val switchLabel: String, val field: String?) {
        Passkey("passkey", "Use a passkey", null),
        Email("email", "Email me a code", "Code"),
        Password("password", "Use my password", "Password"),
        ;

        fun description(email: String): String = when (this) {
            Passkey -> "Use your passkey to continue."
            Email -> "Enter the code we sent to $email."
            Password -> "Enter your password to continue."
        }

        companion object {
            fun fromWire(value: String): Method? = entries.firstOrNull { it.wire == value }
        }
    }

    enum class Sheet { Closed, Open, Busy }

    enum class Action { Idle, Waiting, Resume, Dropped, Failed }

    data class State(
        val sheet: Sheet = Sheet.Closed,
        val method: Method? = null,
        val methods: List<Method> = emptyList(),
        val error: String? = null,
        val action: Action = Action.Idle,
        val retried: Boolean = false,
    )

    sealed interface Event {
        data class Refused(val code: String, val methods: List<Method>) : Event
        data class Choose(val method: Method) : Event
        data object Submit : Event
        data object Proved : Event
        data class Rejected(val code: String, val message: String? = null) : Event
        data object Cancel : Event
        data object Done : Event
    }

    private const val DEFAULT_ERROR = "Couldn't confirm it's you. Try again."

    /** The sentence for a refused proof (`CANCELLED` = none). */
    fun errorCopy(code: String, message: String? = null): String? = when (code) {
        CANCELLED -> null
        in SERVER_MESSAGE -> message?.takeIf { it.isNotBlank() } ?: DEFAULT_ERROR
        "INVALID_OTP" -> "That code is not right. Check the email and try again."
        "OTP_EXPIRED" -> "That code expired. Request a new one."
        "TOO_MANY_ATTEMPTS" -> "Too many attempts. Request a new code."
        "INVALID_PASSWORD" -> "That password is not right."
        "PASSKEY_FAILED" -> "Couldn't confirm it with that passkey."
        else -> DEFAULT_ERROR
    }

    fun reduce(state: State, event: Event): State = when (event) {
        is Event.Refused -> when {
            event.code != NOT_FRESH -> state.copy(sheet = Sheet.Closed, action = Action.Failed, error = null)
            state.retried || event.methods.isEmpty() -> state.copy(
                sheet = Sheet.Closed,
                action = Action.Failed,
                error = NOT_FRESH_COPY,
                methods = if (state.retried) state.methods else emptyList(),
            )
            else -> state.copy(
                sheet = Sheet.Open,
                method = event.methods.first(),
                methods = event.methods,
                error = null,
                action = Action.Waiting,
            )
        }
        is Event.Choose ->
            if (state.sheet != Sheet.Open || event.method !in state.methods) state
            else state.copy(method = event.method, error = null)
        Event.Submit ->
            if (state.sheet != Sheet.Open) state else state.copy(sheet = Sheet.Busy, error = null)
        Event.Proved ->
            if (state.sheet != Sheet.Busy) state
            else state.copy(sheet = Sheet.Closed, error = null, action = Action.Resume, retried = true)
        is Event.Rejected ->
            if (state.sheet != Sheet.Busy) state else state.copy(sheet = Sheet.Open, error = errorCopy(event.code, event.message))
        Event.Cancel ->
            if (state.sheet == Sheet.Closed) state
            else state.copy(sheet = Sheet.Closed, error = null, action = Action.Dropped)
        Event.Done -> state.copy(action = Action.Idle, retried = false)
    }
}

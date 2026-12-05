package com.exponential.app.domain

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * #EXP-1561 / #EXP-1562: WAITING question and plan cards ×4
 * (fixtures/waiting-cards.json; TS reference
 * `packages/domain-contract/src/waiting-cards.ts`, desktop
 * `domain::waiting_cards`, iOS ExpCore `WaitingCards.swift`): a card's state,
 * the dismiss ×, the session screen header's waiting chips and a pick's
 * target, and THE deep link's step. `WaitingCardsTest` replays `stateCases`,
 * `chipCases`, `targetCases` and `deepLinkCases`, comparing whole values.
 */
object WaitingCards {

    object Copy {
        const val DISMISS = "Dismiss"
        const val DISMISSED = "Dismissed"
        const val WAITING = "Waiting on you"
        const val WAITING_COUNT = "{count} waiting"
    }

    /** #FEED-344: `withdraw` (the withdrawn line's copy, the reason cap). */
    object Withdraw {
        const val WITHDRAWN = "Withdrawn"
        const val REASON_MAX = 500
        const val SPECIMEN_REASON = "Superseded by the next plan."
    }

    /** #FEED-344 (`dismissedLineCases`): THE dismissed line's label
     *  (`Withdrawn` for a card its session withdrew, else `Dismissed`) and
     *  the withdrawal's reason (null = none). */
    data class DismissedLine(val label: String, val reason: String?)

    fun dismissedLine(withdrawn: Boolean, reason: String?): DismissedLine =
        if (!withdrawn) DismissedLine(Copy.DISMISSED, null)
        else DismissedLine(Withdraw.WITHDRAWN, reason?.takeIf { it.isNotEmpty() })

    /** [dismissedLine] of a raw card (`withdrawn`, `withdrawnReason`). */
    fun dismissedLine(card: JsonObject): DismissedLine =
        dismissedLine(
            (card["withdrawn"] as? JsonPrimitive)?.takeIf { !it.isString }?.content == "true",
            card.str("withdrawnReason"),
        )

    /** Icon CONCEPT names (icons.json). */
    object Icons {
        const val PLAN = "coding-plan"
        const val QUESTION = "ui-help"
        const val DISMISS = "ui-close"
        const val WAITING = "ui-help"

        fun of(kind: AskDock.Kind): String = if (kind == AskDock.Kind.Plan) PLAN else QUESTION
    }

    object Constants {
        const val LABEL_MAX = 24
        const val ELLIPSIS = "…"
        const val HIGHLIGHT_MS = 1600L
        const val DEEP_LINK_MS = 10_000L
    }

    object TestIds {
        const val DISMISS = "card-dismiss"
        const val DISMISSED = "card-dismissed"
        const val CHIP = "waiting-chip"
        const val BUTTON = "waiting-button"
        const val MENU = "waiting-menu"
    }

    enum class CardState(val wire: String) {
        Waiting("waiting"),
        Answered("answered"),
        Dismissed("dismissed"),
        Superseded("superseded"),
    }

    private fun JsonObject.str(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

    /** `card.dismissed === true || card.decision === 'dismissed'`. */
    fun isDismissed(card: JsonObject): Boolean =
        (card["dismissed"] as? JsonPrimitive)?.takeIf { !it.isString }?.content == "true" ||
            card.str("decision") == AskDock.DECISION_DISMISSED

    /** A question/plan card's state; null = not a question or plan. */
    fun cardState(card: JsonObject?, answeredAt: String?): CardState? {
        if (card == null) return null
        val kind = card.str("kind")
        if (kind != "plan" && kind != "question") return null
        if (isDismissed(card)) return CardState.Dismissed
        if (kind == "plan") {
            val decision = card.str("decision")
            if (decision == AskDock.DECISION_SUPERSEDED) return CardState.Superseded
            return if (decision != null) CardState.Answered else CardState.Waiting
        }
        return if (answeredAt != null || card.str("answer") != null) CardState.Answered else CardState.Waiting
    }

    /** One waiting card as the chips read it ([sessionId] = the asking
     *  session, #EXP-1785; the pick's [waitingTarget] reads it). */
    data class Input(val id: String, val kind: AskDock.Kind, val text: String, val sessionId: String = "")

    data class Chip(
        val id: String,
        val kind: AskDock.Kind,
        val icon: String,
        val label: String,
        /** The asking session (not part of the fixture's chip value). */
        val sessionId: String = "",
    )

    enum class Layout(val wire: String) { Hidden("hidden"), Chips("chips"), Button("button") }

    data class Chips(val layout: Layout, val count: Int, val chips: List<Chip>)

    /** A title clipped to [Constants.LABEL_MAX] characters (code points). */
    fun clipLabel(title: String): String {
        val points = title.codePoints().toArray()
        if (points.size <= Constants.LABEL_MAX) return title
        val head = String(points, 0, Constants.LABEL_MAX - 1).trimEnd()
        return head + Constants.ELLIPSIS
    }

    /** The header's waiting chips (Conversation order kept): hidden when none
     *  waits, ONE button on phones, else one chip per card. */
    fun waitingChips(cards: List<Input>, phone: Boolean): Chips {
        val chips = cards.map { card ->
            Chip(
                id = card.id,
                kind = card.kind,
                icon = Icons.of(card.kind),
                label = clipLabel(AskDock.askDockTitle(card.text)).ifEmpty { AskDock.label(card.kind) },
                sessionId = card.sessionId,
            )
        }
        val layout = when {
            chips.isEmpty() -> Layout.Hidden
            phone -> Layout.Button
            else -> Layout.Chips
        }
        return Chips(layout, chips.size, chips)
    }

    /** A chat's chip inputs: ask-dock `chatPendingAsks` (Conversation order). */
    fun inputs(pending: List<AskDock.Pending>): List<Input> =
        pending.map { Input(it.id, it.kind, it.text, it.sessionId.orEmpty()) }

    /** #EXP-1785: where a pick goes (`targetCases`). */
    enum class Open(val wire: String) { Plan("plan"), Card("card"), Session("session") }

    data class Target(val open: Open, val sessionId: String)

    /** #EXP-1785 `waitingTarget(card, rootId)`: a plan = THE plan page
     *  (any session's); the root's question = the Chat tab at its card; a
     *  question under the root = that session opened in place at its card. */
    fun waitingTarget(kind: AskDock.Kind, sessionId: String, rootId: String): Target = when {
        kind == AskDock.Kind.Plan -> Target(Open.Plan, sessionId)
        sessionId == rootId -> Target(Open.Card, sessionId)
        else -> Target(Open.Session, sessionId)
    }

    /** DEEP LINKS (`deepLinkCases`): what a pending jump into a message does next. */
    enum class DeepLinkStep(val wire: String) {
        Ring("ring"),
        Scroll("scroll"),
        Wait("wait"),
        Page("page"),
        Missing("missing"),
    }

    /** [found] = the target's row is LOADED; [laidOut] = measured at its real
     *  height; [centred] = its centre sits within 2 px of the viewport's (or
     *  the list cannot scroll further toward it); [paging] = an older page is
     *  in flight; [more] = older rows can still page in. */
    data class DeepLinkInput(
        val found: Boolean,
        val laidOut: Boolean,
        val centred: Boolean,
        val paging: Boolean,
        val more: Boolean,
        val elapsedMs: Long,
    )

    /** TS `deepLinkStep`: past [Constants.DEEP_LINK_MS] a found row rings
     *  where it stands, else `missing`. */
    fun deepLinkStep(input: DeepLinkInput): DeepLinkStep {
        if (input.elapsedMs >= Constants.DEEP_LINK_MS) return if (input.found) DeepLinkStep.Ring else DeepLinkStep.Missing
        if (input.found) {
            return when {
                !input.laidOut -> DeepLinkStep.Wait
                input.centred -> DeepLinkStep.Ring
                else -> DeepLinkStep.Scroll
            }
        }
        if (input.paging) return DeepLinkStep.Wait
        return if (input.more) DeepLinkStep.Page else DeepLinkStep.Missing
    }

    /** The phone button's accessible name. */
    fun waitingCountLabel(count: Int): String = Copy.WAITING_COUNT.replace("{count}", count.toString())
}

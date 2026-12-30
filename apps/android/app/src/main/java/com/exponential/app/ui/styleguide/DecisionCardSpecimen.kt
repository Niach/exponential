package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.Dock
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.components.CollectedReviewButton
import com.exponential.app.ui.components.DecisionActions
import com.exponential.app.ui.components.DecisionAsk
import com.exponential.app.ui.components.DecisionCardView
import com.exponential.app.ui.components.DecisionDrafts
import com.exponential.app.ui.components.DockPile
import com.exponential.app.ui.components.collectedDockRow
import com.exponential.app.ui.components.foldedRow
import com.exponential.app.ui.theme.AppBackground
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject

// #EXP-2293: THE decision card's specimen (decision-card.json; web
// decision-card specimen, iOS DecisionCard previews): the plan open on its
// question page (a pick made: THE solid radio dot), the question card, and
// both folded to THE one-row DockCard. A capture-only screen.

const val DecisionCardSpecimenTestId = "decision-card-specimen"

enum class DecisionCardSpecimenKind { Plan, Review, Question, Folded }

// THE canonical content: packages/ui ask-dock-specimen.tsx, as a stored
// plan card (#EXP-2296: pages only; the row reads it through askRow).
private const val SPECIMEN_PLAN_CARD = """{"kind": "plan", "pages": [{"title": null, "text": "# Lazy-load the markdown editor", "pictures": [], "question": null}, {"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.", "pictures": [], "question": null, "surface": {"version": "1.0", "root": {"id": "draft", "component": "Stack", "props": {"gap": "sm"}, "children": [{"id": "draft-row", "component": "Row", "props": {"title": "Board", "subtitle": "Paints before the editor loads", "meta": "lazy"}}, {"id": "draft-button", "component": "Button", "props": {"label": "Open the PR"}}]}}}, {"title": "The markdown editor", "text": "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.", "pictures": [], "question": null}, {"title": null, "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null, "picture": null}, {"label": "Separate PR", "description": null, "picture": null}]}}, {"title": null, "text": null, "pictures": [], "question": {"id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [{"label": "Pixel 6a", "description": "CI device", "picture": null}, {"label": "Galaxy A54", "description": "Slowest we support", "picture": null}]}}], "decision": null, "pictures": [], "designSystem": {"id": "sg-design-system", "name": "Acme", "version": 3}}"""

// #EXP-2331 (plan-card.json `designSystem.specimen`): the waiting plan is
// pinned (above), its "Where we are" page carries a view, and the pinned
// version's theme is primed here (no network).
private const val SPECIMEN_DESIGN_SYSTEM_DOCUMENT = """{"format": 1, "theme": {"extends": "neutral", "modes": {"dark": {"color": {"primary": "#ea580c"}}}}, "density": "comfortable"}"""

internal fun specimenPlan(id: String): SessionTree.SessionChatRow.Plan = SessionTree.askRow(
    SessionTree.Message(
        id = id,
        sessionId = "a",
        authorKind = "agent",
        authorId = null,
        body = "",
        card = Json.parseToJsonElement(SPECIMEN_PLAN_CARD).jsonObject,
        answeredAt = null,
        consumedAt = null,
        createdAt = "2027-01-15T08:00:00.000Z",
    ),
) as SessionTree.SessionChatRow.Plan

private val PLAN = specimenPlan("specimen-plan-page")
private val REVIEW = specimenPlan("specimen-plan-review")
internal val SPECIMEN_FOLDED = specimenPlan("specimen-plan-folded")

internal val SPECIMEN_QUESTION = SessionTree.SessionChatRow.Question(
    id = "specimen-question",
    sessionId = "a",
    question = "Cold start is at **740 ms** on the Pixel 6a, under the 800 ms target, and the Galaxy A54 run is still going (about two more minutes). Lazy-loading the markdown editor would save another ~90 ms, but it touches the editor entry point that #EXP-2283 also changes, so the diff gets bigger and the review slower.\n\nOpen the PR now with what we have, or also lazy-load the editor first?",
    options = listOf(
        SessionTree.SessionChatRow.QuestionChoice("Also lazy-load the editor", "~90 ms more, touches the editor entry point"),
        SessionTree.SessionChatRow.QuestionChoice("Open the PR with what we have", "Target is met; keep the diff small"),
    ),
    custom = false,
    answer = null,
    answered = false,
)
private val QUESTION = SPECIMEN_QUESTION

/** The specimen's drafts (web `initialDraft`). */
internal fun seedSpecimenDrafts() {
    val document = Json.parseToJsonElement(SPECIMEN_DESIGN_SYSTEM_DOCUMENT).jsonObject
    val pin = PLAN.pages.firstNotNullOfOrNull { it.surface?.designSystem }
    if (pin != null) {
        val theme = com.exponential.app.domain.DesignSystemPages.stampTheme(document, pin.id, pin.name.orEmpty(), pin.version)
        val density = (document["density"] as? kotlinx.serialization.json.JsonPrimitive)?.content ?: "default"
        com.exponential.app.ui.chat.CardThemes.loads["${pin.id}:${pin.version}"] =
            com.exponential.app.ui.chat.CardThemes.Load.Ready(theme.toString(), density)
    }
    DecisionDrafts.of(PLAN.id).picks["q-lazy"] = setOf("Yes, in this PR")
    DecisionDrafts.of(REVIEW.id).picks["q-lazy"] = setOf("Yes, in this PR")
    DecisionDrafts.of(REVIEW.id).picks["q-devices"] = setOf("Pixel 6a", "Galaxy A54")
    // #EXP-2550: Review's notes expanded in place, holding text (×4 specimen).
    DecisionDrafts.of(REVIEW.id).fields[com.exponential.app.domain.DecisionCard.NOTES_FIELD] =
        androidx.compose.ui.text.input.TextFieldValue("Keep the A54 numbers in the PR description.\nMeasure cold start twice.")
    DecisionDrafts.of(REVIEW.id).expanded += com.exponential.app.domain.DecisionCard.NOTES_FIELD
    DecisionDrafts.of(QUESTION.id).picks["question"] = setOf("Open the PR with what we have")
}

internal val SPECIMEN_ACTIONS = DecisionActions(
    onAnswer = { _, _, settled -> settled(false) },
    onDecidePlan = { _, _, settled -> settled(false) },
    onDismiss = { _, settled -> settled(false) },
    onOpenFull = { _, _ -> },
)

/** The four canonical cases' cards. */
@Composable
internal fun SpecimenDecisionPage() = DecisionCardView(DecisionAsk(PLAN), SPECIMEN_ACTIONS, onFold = {}, initialStep = 1)

@Composable
internal fun SpecimenDecisionReview() = DecisionCardView(DecisionAsk(REVIEW), SPECIMEN_ACTIONS, onFold = {}, initialStep = 5)

@Composable
internal fun SpecimenDecisionQuestion() = DecisionCardView(DecisionAsk(QUESTION), SPECIMEN_ACTIONS, onFold = {})

@Composable
fun DecisionCardSpecimenScreen(kind: DecisionCardSpecimenKind) {
    remember { seedSpecimenDrafts(); true } // seeded once, in the first composition (lint: remember must not return Unit)
    AppBackground {
        Box(Modifier.fillMaxSize().statusBarsPadding().padding(16.dp).testTag(DecisionCardSpecimenTestId)) {
            Column(
                modifier = Modifier.align(Alignment.BottomCenter),
                verticalArrangement = Arrangement.spacedBy(Dock.STACK.gap.dp),
            ) {
                when (kind) {
                    DecisionCardSpecimenKind.Plan -> SpecimenDecisionPage()
                    DecisionCardSpecimenKind.Review -> SpecimenDecisionReview()
                    DecisionCardSpecimenKind.Question -> SpecimenDecisionQuestion()
                    DecisionCardSpecimenKind.Folded -> SpecimenFoldedPile()
                }
            }
        }
    }
}

/** The band with the plan folded to its one-row DockCard in the pile
 *  (fanned), under THE Queue card. */
@Composable
internal fun SpecimenFoldedPile() {
    val rows = Dock.dockRows(
        listOf(
            Dock.Source.Tasks(
                com.exponential.app.domain.TaskQueue(
                    todo = com.exponential.app.domain.TaskQueueSection(
                        "3 to do",
                        "",
                        listOf(
                            com.exponential.app.domain.TaskQueueItem(
                                "task:0",
                                com.exponential.app.domain.TaskQueueItemKind.Task,
                                com.exponential.app.domain.TaskQueueItemState.Running,
                                "",
                                "Measuring on the Galaxy A54",
                                "2m 35s",
                            ),
                        ),
                    ),
                    completed = com.exponential.app.domain.TaskQueueSection("2 completed", "", emptyList()),
                ),
            ),
        ),
    ) + foldedRow(DecisionAsk(SPECIMEN_FOLDED))
    DockPile(rows = rows, expanded = true, onExpandedChange = {}, onOpen = {})
}

/** #EXP-2974: a plan and a question that arrived while reading, one row. */
@Composable
internal fun SpecimenCollectedRow() {
    val rows = listOfNotNull(collectedDockRow(listOf(DecisionAsk(SPECIMEN_FOLDED), DecisionAsk(QUESTION))))
    DockPile(rows = rows, expanded = true, onExpandedChange = {}, onOpen = {}, action = { CollectedReviewButton {} })
}

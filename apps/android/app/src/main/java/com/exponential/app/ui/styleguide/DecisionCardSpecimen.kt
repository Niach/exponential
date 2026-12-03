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
import com.exponential.app.ui.components.DecisionActions
import com.exponential.app.ui.components.DecisionAsk
import com.exponential.app.ui.components.DecisionCardView
import com.exponential.app.ui.components.DecisionDrafts
import com.exponential.app.ui.components.DockPile
import com.exponential.app.ui.components.foldedRow
import com.exponential.app.ui.theme.AppBackground

// #EXP-2293: THE decision card's specimen (decision-card.json; web
// decision-card specimen, iOS DecisionCard previews): the plan open on its
// question page (a pick made: THE solid radio dot), the question card, and
// both folded to THE one-row DockCard. A capture-only screen.

const val DecisionCardSpecimenTestId = "decision-card-specimen"

enum class DecisionCardSpecimenKind { Plan, Review, Question, Folded }

// THE canonical content: packages/ui ask-dock-specimen.tsx.
internal val SPECIMEN_PLAN_TEXT = listOf(
    "# Lazy-load the markdown editor",
    "",
    "## Where we are",
    "",
    "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.",
    "",
    "## The markdown editor",
    "",
    "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.",
).joinToString("\n")

internal fun specimenPlan(id: String) = SessionTree.SessionChatRow.Plan(
    id = id,
    sessionId = "a",
    plan = SPECIMEN_PLAN_TEXT,
    decision = null,
    questions = listOf(
        SessionTree.SessionChatRow.PlanQuestion(
            id = "q-lazy",
            prompt = "Lazy-load the markdown editor in this PR?",
            multi = false,
            custom = true,
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Yes, in this PR", null),
                SessionTree.SessionChatRow.QuestionChoice("Separate PR", null),
            ),
        ),
        SessionTree.SessionChatRow.PlanQuestion(
            id = "q-devices",
            prompt = "Which devices must pass before merge?",
            multi = true,
            custom = false,
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Pixel 6a", "CI device"),
                SessionTree.SessionChatRow.QuestionChoice("Galaxy A54", "Slowest we support"),
            ),
        ),
    ),
)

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
    DecisionDrafts.of(PLAN.id).picks["q-lazy"] = setOf("Yes, in this PR")
    DecisionDrafts.of(REVIEW.id).picks["q-lazy"] = setOf("Yes, in this PR")
    DecisionDrafts.of(REVIEW.id).picks["q-devices"] = setOf("Pixel 6a", "Galaxy A54")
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

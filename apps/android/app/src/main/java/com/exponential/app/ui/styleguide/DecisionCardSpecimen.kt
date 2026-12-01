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
import com.exponential.app.ui.components.DockCard
import com.exponential.app.ui.components.foldedRow
import com.exponential.app.ui.theme.AppBackground

// #EXP-2293: THE decision card's specimen (decision-card.json; web
// decision-card specimen, iOS DecisionCard previews): the plan open on its
// question page (a pick made: THE solid radio dot), the question card, and
// both folded to THE one-row DockCard. A capture-only screen.

const val DecisionCardSpecimenTestId = "decision-card-specimen"

enum class DecisionCardSpecimenKind { Plan, Review, Question, Folded }

private val PLAN = SessionTree.SessionChatRow.Plan(
    id = "sg-decision-plan",
    sessionId = "sg",
    plan = listOf(
        "# Lazy-load the markdown editor",
        "",
        "Deferred the shape subscribe and added a board snapshot cache: **740 ms** on the Pixel 6a.",
        "",
        "## The markdown editor",
        "",
        "It loads eagerly with the first screen. Lazy-loading it saves another ~90 ms but touches the editor entry point.",
    ).joinToString("\n"),
    decision = null,
    questions = listOf(
        SessionTree.SessionChatRow.PlanQuestion(
            id = "q1",
            prompt = "Lazy-load the markdown editor in this PR?",
            multi = false,
            custom = true,
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Yes, in this PR", null),
                SessionTree.SessionChatRow.QuestionChoice("Separate PR", null),
            ),
        ),
        SessionTree.SessionChatRow.PlanQuestion(
            id = "q2",
            prompt = "Which devices before merge?",
            multi = true,
            custom = false,
            options = listOf(
                SessionTree.SessionChatRow.QuestionChoice("Pixel 6a", "The cold-start reference"),
                SessionTree.SessionChatRow.QuestionChoice("Galaxy A54", null),
            ),
        ),
    ),
)

private val QUESTION = SessionTree.SessionChatRow.Question(
    id = "sg-decision-question",
    sessionId = "sg",
    question = "Open the PR now?\n\nCold start is at 740 ms (target < 800 ms).",
    options = listOf(
        SessionTree.SessionChatRow.QuestionChoice("Also lazy-load the editor", null),
        SessionTree.SessionChatRow.QuestionChoice("Open the PR with what we have", null),
    ),
    custom = false,
    answer = null,
    answered = false,
)

private val NO_ACTIONS = DecisionActions(
    onAnswer = { _, _, settled -> settled(false) },
    onDecidePlan = { _, _, settled -> settled(false) },
    onDismiss = { _, settled -> settled(false) },
    onOpenFull = { _, _ -> },
)

@Composable
fun DecisionCardSpecimenScreen(kind: DecisionCardSpecimenKind) {
    remember {
        DecisionDrafts.of(PLAN.id).picks["q1"] = setOf("Yes, in this PR")
        DecisionDrafts.of(PLAN.id).picks["q2"] = setOf("Pixel 6a")
        DecisionDrafts.of(QUESTION.id).picks["question"] = setOf("Open the PR with what we have")
    }
    AppBackground {
        Box(Modifier.fillMaxSize().statusBarsPadding().padding(16.dp).testTag(DecisionCardSpecimenTestId)) {
            Column(
                modifier = Modifier.align(Alignment.BottomCenter),
                verticalArrangement = Arrangement.spacedBy(Dock.STACK.gap.dp),
            ) {
                when (kind) {
                    DecisionCardSpecimenKind.Plan -> DecisionCardView(DecisionAsk(PLAN), NO_ACTIONS, onFold = {}, initialStep = 2)
                    DecisionCardSpecimenKind.Review -> DecisionCardView(DecisionAsk(PLAN), NO_ACTIONS, onFold = {}, initialStep = 4)
                    DecisionCardSpecimenKind.Question -> DecisionCardView(DecisionAsk(QUESTION), NO_ACTIONS, onFold = {})
                    DecisionCardSpecimenKind.Folded -> {
                        DockCard(row = foldedRow(DecisionAsk(QUESTION, "Dock polish")), onOpen = {})
                        DockCard(row = foldedRow(DecisionAsk(PLAN)), onOpen = {})
                    }
                }
            }
        }
    }
}

package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.Dock
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.TaskQueue
import com.exponential.app.domain.TaskQueueItem
import com.exponential.app.domain.TaskQueueItemKind
import com.exponential.app.domain.TaskQueueItemState
import com.exponential.app.domain.TaskQueueSection
import com.exponential.app.ui.components.DockCard
import com.exponential.app.ui.components.DockPile
import com.exponential.app.ui.components.DockSheetSpecimenFrame
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.chat.PlanAskCard

/** The capture's anchor (shot `sg_ask-dock`). */
const val AskDockSpecimenScreenTestId = "ask-dock-specimen-screen"

/**
 * #EXP-2293: THE decision card specimen (decision-card.json ×4; EXACTLY the
 * canonical web `AskDockSpecimen`, packages/ui ask-dock-specimen.tsx): a
 * waiting plan over the composer on its second page, the same plan on Review,
 * a question card, and the band with the plan folded in the pile, drawn by
 * the REAL [DecisionCardView] / [DockPile]. A capture-only screen, shot
 * `sg_ask-dock`.
 */
@Composable
fun AskDockSpecimenScreen() {
    androidx.compose.runtime.remember { seedSpecimenDrafts(); true } // seeded once, in the first composition (lint: remember must not return Unit)
    // #EXP-2331: Review's seeded notes field opens expanded and takes focus;
    // the specimen shows it typed, never with the soft keyboard over it.
    val focusManager = LocalFocusManager.current
    LaunchedEffect(Unit) {
        kotlinx.coroutines.delay(300)
        focusManager.clearFocus(force = true)
    }
    AppBackground {
        Box(modifier = Modifier.fillMaxSize().testTag(AskDockSpecimenScreenTestId)) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .statusBarsPadding()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 72.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                SpecimenCase("Arrived while reading earlier messages: one row") { SpecimenCollectedRow() }
                SpecimenCase("A waiting plan over the composer: its second page") { SpecimenDecisionPage() }
                SpecimenCase("Review: the answers, notes, Request changes or Approve") { SpecimenDecisionReview() }
                SpecimenCase("A question") { SpecimenDecisionQuestion() }
                SpecimenCase("Folded: the one-row card in the pile") { SpecimenFoldedPile() }
            }
        }
    }
}

@Composable
private fun SpecimenCase(label: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        // #EXP-2331: a decision card's body is `weight(1f, fill = false)`
        // under its pinned header and footer: in this scrolling column it
        // needs a bounded height (the band's own), or the body measures 0.
        Box(Modifier.heightIn(max = 1600.dp)) { content() }
    }
}

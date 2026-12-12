package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.MergeTrain
import com.exponential.app.domain.NeedsYou
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.ResultsTab
import com.exponential.app.ui.chats.NeedsYouEntryRow
import com.exponential.app.ui.chats.NeedsYouRowItem
import com.exponential.app.ui.components.LocalSpecimenPicture
import com.exponential.app.ui.components.SpecimenSamples
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.chat.ResultsTabContent
import com.exponential.app.ui.chat.resultPictureSet
import com.exponential.app.ui.work.PictureViewer
import com.exponential.app.ui.work.PictureViewerSet

/*
 * #FEED-191 styleguide `needs-you` (needs-you.json `cases[1]`, hardcoded ×4) and
 * `results-tab` (results-tab.json `tab.specimen` = `cases[1]`, hardcoded ×4;
 * ResultsNeedsYouSpecimenTest compares both to the fixture). Capture only
 * (StyleguideScreenshotsTest `captureOnlyScreens`).
 */

const val NeedsYouSpecimenTestId = "needs-you-specimen"
const val ResultsTabSpecimenTestId = "results-tab-specimen"

internal val NEEDS_YOU_SPECIMEN_ROWS = listOf(
    NeedsYou.Row(
        messageId = "p1", sessionId = "r1", rootId = "r1", kind = NeedsYou.Kind.Plan, opens = NeedsYou.Opens.Plan,
        title = "Plan: Group by assignee", chat = "Assignee groups", meta = "", age = "24m",
        createdAt = "2027-01-15T07:36:00.000Z",
    ),
    NeedsYou.Row(
        messageId = "q1", sessionId = "r2", rootId = "r2", kind = NeedsYou.Kind.Question, opens = NeedsYou.Opens.Card,
        title = "Which palette?", chat = "Palette", meta = "", age = "1h",
        createdAt = "2027-01-15T07:00:00.000Z",
    ),
)

/**
 * #EXP-1710: ONE stuck PR row under `cases[1]`'s rows: merge-train.json
 * `stuckRow` cases[0] (`Auto-merge stuck on #12`, `3 bounces`, Retry · Merge
 * now · Close PR) as a `pr` row of the `Palette` chat (web `pr12`).
 */
internal val NEEDS_YOU_SPECIMEN_STUCK: NeedsYou.Row = MergeTrain.stuckRow(
    number = 12,
    state = "held",
    holdReason = "bounces",
    deviceOfflineSince = null,
    nowMs = WireTimestamps.parseEpochMs("2027-01-15T10:00:00.000Z")!!,
    owner = true,
)!!.let { stuck ->
    NeedsYou.Row(
        messageId = "pr12", sessionId = "r2", rootId = "r2", kind = NeedsYou.Kind.Pr, opens = NeedsYou.Opens.Results,
        title = stuck.title, chat = "Palette", meta = stuck.meta, age = "3h",
        createdAt = "2027-01-15T05:00:00.000Z", actions = stuck.actions, pullRequestNumber = 12,
    )
}

/**
 * #EXP-2739: a person's Hold above the stuck row: merge-train.json
 * `stuckRow`'s `holdReason: person` case as `#14` (`Waiting for you on #14`,
 * `On hold`, Resume auto-merge · Merge now · Close PR; web `pr14`).
 */
internal val NEEDS_YOU_SPECIMEN_HELD: NeedsYou.Row = MergeTrain.stuckRow(
    number = 14,
    state = "held",
    holdReason = "person",
    deviceOfflineSince = null,
    nowMs = WireTimestamps.parseEpochMs("2027-01-15T10:00:00.000Z")!!,
    owner = true,
)!!.let { held ->
    NeedsYou.Row(
        messageId = "pr14", sessionId = "r2", rootId = "r2", kind = NeedsYou.Kind.Pr, opens = NeedsYou.Opens.Results,
        title = held.title, chat = "Palette", meta = held.meta, age = "2h",
        createdAt = "2027-01-15T06:00:00.000Z", actions = held.actions, pullRequestNumber = 14,
    )
}

/** `needs-you`: the phone entry row, then THE list (shot `sg_needs-you`). */
@Composable
fun NeedsYouSpecimenScreen() {
    val rows = NEEDS_YOU_SPECIMEN_ROWS + NEEDS_YOU_SPECIMEN_HELD + NEEDS_YOU_SPECIMEN_STUCK
    AppBackground(Modifier.testTag(NeedsYouSpecimenTestId)) {
        Column(Modifier.fillMaxSize().statusBarsPadding().padding(vertical = 16.dp)) {
            NeedsYouEntryRow(count = rows.size, onClick = {})
            Column(Modifier.padding(start = 8.dp, end = 8.dp, top = 16.dp)) {
                rows.forEach { row -> NeedsYouRowItem(row, onClick = {}) }
            }
        }
    }
}

internal val RESULTS_SPECIMEN = listOf(
    ResultsTab.Result(
        id = "res-web", sessionId = "c1", sessionName = "Web draft", createdAt = 1_799_992_800_000L, age = "2h",
        title = "Label picker", description = null,
        pictures = listOf(
            ResultsTab.Picture("web picker", "att-w", 1600.0, 1000.0, "Mixed state"),
            ResultsTab.Picture("ios picker", "att-i", 1179.0, 2556.0, null),
        ),
        surface = true,
    ),
    ResultsTab.Result(
        id = "old-result", sessionId = "r1", sessionName = "Batch-edit labels", createdAt = 1_799_222_400_000L, age = "9d",
        title = "First draft", description = null, pictures = emptyList(), surface = true,
    ),
)

/** `results-tab`: the tab body, no PR block, THE committed sample pictures (shot
 *  `sg_results-tab`); a thumbnail opens THE lightbox. */
@Composable
fun ResultsTabSpecimenScreen() {
    val samples = SpecimenSamples.resolver(LocalContext.current)
    var opened by remember { mutableStateOf<PictureViewerSet?>(null) }
    AppBackground(Modifier.testTag(ResultsTabSpecimenTestId)) {
        CompositionLocalProvider(LocalSpecimenPicture provides samples) {
            Box(Modifier.fillMaxSize().statusBarsPadding().verticalScroll(rememberScrollState()).padding(16.dp)) {
                ResultsTabContent(
                    results = RESULTS_SPECIMEN,
                    onOpenPicture = { result, index -> opened = resultPictureSet(result, index) },
                )
            }
            opened?.let { set -> PictureViewer(items = set.items, start = set.start, onClose = { opened = null }) }
        }
    }
}

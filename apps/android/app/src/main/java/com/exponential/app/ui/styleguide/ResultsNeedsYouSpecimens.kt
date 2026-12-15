package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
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
import com.exponential.app.domain.NeedsYou
import com.exponential.app.domain.ResultsTab
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chats.NeedsYouEntry
import com.exponential.app.ui.chats.NeedsYouEntryRow
import com.exponential.app.ui.chats.needsYouList
import com.exponential.app.ui.components.DecisionAsk
import com.exponential.app.ui.components.DecisionDrafts
import com.exponential.app.ui.components.LocalSpecimenPicture
import com.exponential.app.ui.components.SpecimenSamples
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.chat.ResultsTabContent
import com.exponential.app.ui.chat.resultPictureSet
import com.exponential.app.ui.work.PictureViewer
import com.exponential.app.ui.work.PictureViewerSet
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/*
 * #FEED-191 styleguide `needs-you` (needs-you.json `specimenCases`, hardcoded ×4) and
 * `results-tab` (results-tab.json `tab.specimen` = `cases[1]`, hardcoded ×4;
 * NeedsYouResultsUiTest compares both to the fixture). Capture only
 * (StyleguideScreenshotsTest `captureOnlyScreens`).
 */

const val NeedsYouSpecimenTestId = "needs-you-specimen"
const val ResultsTabSpecimenTestId = "results-tab-specimen"

internal const val NEEDS_YOU_SPECIMEN_CASES = """[
    {"messageId": "ny-plan", "chat": "Cold start", "age": "24m", "card": {"kind": "plan", "title": "Lazy-load the markdown editor", "pages": [{"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.\n\nThe editor still loads eagerly with the first screen. Loading it on first focus saves another ~90 ms, but it touches the editor entry point.", "pictures": [], "question": null}, {"title": "The markdown editor", "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null}, {"label": "Separate PR", "description": null}]}}, {"title": "Devices", "text": null, "pictures": [], "question": {"id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [{"label": "Pixel 6a", "description": "CI device"}, {"label": "Galaxy A54", "description": "Slowest we support"}]}}]}, "draft": {"step": 0, "picks": {}}},
    {"messageId": "ny-question", "chat": "Release page", "age": "1h", "card": {"kind": "question", "question": "Which palette should the release page use?", "multi": false, "custom": true, "options": ["Keep zinc", "Warm gray"], "optionDescriptions": ["Matches the app today", "Closer to the new website"]}, "draft": {"step": 0, "picks": {"question": ["Keep zinc"]}}},
    {"messageId": "ny-review", "chat": "Galaxy A54", "age": "2h", "card": {"kind": "plan", "title": "Ship the editor change", "pages": [{"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.\n\nThe editor still loads eagerly with the first screen. Loading it on first focus saves another ~90 ms, but it touches the editor entry point.", "pictures": [], "question": null}, {"title": "The markdown editor", "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null}, {"label": "Separate PR", "description": null}]}}, {"title": "Devices", "text": null, "pictures": [], "question": {"id": "q-devices", "prompt": "Which devices must pass before merge?", "multi": true, "custom": false, "options": [{"label": "Pixel 6a", "description": "CI device"}, {"label": "Galaxy A54", "description": "Slowest we support"}]}}]}, "draft": {"step": 3, "picks": {"q-lazy": ["Yes, in this PR"], "q-devices": ["Pixel 6a", "Galaxy A54"]}}}
]"""

/** The cases as THE list's entries, their picks in the cards' drafts. */
internal fun needsYouSpecimenEntries(): List<NeedsYouEntry> =
    Json.parseToJsonElement(NEEDS_YOU_SPECIMEN_CASES).jsonArray.map { it.jsonObject }.map { case ->
        val id = case.getValue("messageId").jsonPrimitive.content
        val chat = case.getValue("chat").jsonPrimitive.content
        val draft = case.getValue("draft").jsonObject
        draft.getValue("picks").jsonObject.forEach { (question, labels) ->
            DecisionDrafts.of(id).picks[question] = labels.jsonArray.map { it.jsonPrimitive.content }.toSet()
        }
        val card = SessionTree.askRow(
            SessionTree.Message(
                id = id, sessionId = id, authorKind = "agent", authorId = null, body = "",
                card = case.getValue("card").jsonObject, answeredAt = null, consumedAt = null, createdAt = "",
            ),
        )!!
        val plan = card is SessionTree.SessionChatRow.Plan
        NeedsYouEntry(
            row = NeedsYou.Row(
                messageId = id, sessionId = id, rootId = id,
                kind = if (plan) NeedsYou.Kind.Plan else NeedsYou.Kind.Question,
                opens = if (plan) NeedsYou.Opens.Plan else NeedsYou.Opens.Card,
                title = "", chat = chat, meta = "", age = case.getValue("age").jsonPrimitive.content, createdAt = "",
            ),
            ask = DecisionAsk(card, chat),
            initialStep = draft.getValue("step").jsonPrimitive.int,
        )
    }

/** `needs-you`: the phone entry row, then THE list (shot `sg_needs-you`). */
@Composable
fun NeedsYouSpecimenScreen() {
    val entries = remember { needsYouSpecimenEntries() }
    AppBackground(Modifier.testTag(NeedsYouSpecimenTestId)) {
        LazyColumn(Modifier.fillMaxSize().statusBarsPadding(), contentPadding = PaddingValues(vertical = 16.dp)) {
            item { NeedsYouEntryRow(count = entries.size, onClick = {}, modifier = Modifier.padding(bottom = 16.dp)) }
            needsYouList(entries, SPECIMEN_ACTIONS, onOpen = {}, viewport = { 0 })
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

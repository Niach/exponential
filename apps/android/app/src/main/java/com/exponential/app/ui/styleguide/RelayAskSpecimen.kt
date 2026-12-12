package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.TranscriptGrouping
import com.exponential.app.ui.chat.ChatAskCard
import com.exponential.app.ui.session.ActivityFeed
import com.exponential.app.ui.session.FeedAskOrigins
import com.exponential.app.ui.session.FeedSenders
import com.exponential.app.ui.theme.AppBackground
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject

// #EXP-2741 (transcript-grouping.json ASK INPUTS): an agent chat whose feed
// relays its children's forwarded asks, by the real ActivityFeed: a waiting
// plan = THE decision card under the relay's name line, an answered question
// = the Conversation's card, a private plan with no synced origin = the
// relay's bubble without the agent-only lines. A capture-only screen
// (`sg_relay-ask`).

const val RelayAskSpecimenTestId = "relay-ask-specimen"

private const val DECIDE =
    "Decide with exponential_sessions_send({sessionId: \"c1\", answer: {…}}) where answer = {decision: \"approved\" | \"rejected\", " +
        "answers: {\"<question id>\": [\"<option>\"]}, feedback: \"<text>\"} if it is yours to decide; otherwise end your turn, a person decides in the card."

private const val PLAN_BODY =
    "Proposes a plan:\n\n# Lazy-load the markdown editor\n\nCold start is down to 740 ms on the Pixel 6a.\n\n" +
        "Questions:\n- q-lazy: Lazy-load the markdown editor in this PR? (Yes, in this PR | Separate PR)\n\n$DECIDE"

private const val QUESTION_BODY =
    "Asks: Which branch should the onboarding screens land on?\nOptions: main | release/1.4 (free text allowed)\n" +
        "Answer with exponential_sessions_send({sessionId: \"c2\", answer: {…}}) where answer = {answers: [\"<option>\"]} or {answer: \"<text>\"} if you know it; otherwise end your turn, a person answers in the card."

private const val PRIVATE_BODY =
    "Proposes a plan in a private chat.\nRead it with exponential_sessions({op: \"get\", id: \"c3\"}) and answer with " +
        "exponential_sessions_send({sessionId: \"c3\", answer: {…}}) if you may see it; otherwise end your turn, a person answers in the card."

private fun relay(name: String, sessionId: String, body: String) = "Message from $name (session $sessionId): $body"

private val FEED: List<AgentFeedItem> = listOf(
    AgentFeedItem.UserMessage(1, "Speed up cold start and ship the onboarding screens. Split it up."),
    AgentFeedItem.Narration(2, "Started **Cold start** and **Onboarding screens**. They check back here when they need a decision."),
    AgentFeedItem.UserMessage(3, relay("Onboarding screens", "c2", QUESTION_BODY)),
    AgentFeedItem.Narration(4, "Onboarding lands on `main`."),
    AgentFeedItem.UserMessage(5, relay("Billing spike", "c3", PRIVATE_BODY)),
    AgentFeedItem.Narration(6, "That plan lives in a private chat; its owner decides it."),
    AgentFeedItem.UserMessage(7, relay("Cold start", "c1", PLAN_BODY)),
)

private fun json(text: String) = Json.parseToJsonElement(text).jsonObject

private fun mirror(id: String, child: String, origin: String, body: String) = TranscriptGrouping.AskMirror(
    id = id,
    body = body,
    card = json("""{"kind": "ask", "sessionId": "$child", "messageId": "$origin"}"""),
    createdAt = "2027-01-15T08:00:00.000Z",
)

private val ORIGINS = FeedAskOrigins.of(
    mirrors = listOf(mirror("a1", "c1", "p1", PLAN_BODY), mirror("a2", "c2", "q1", QUESTION_BODY)),
    origins = listOf(
        SessionTree.Message(
                id = "p1",
                sessionId = "c1",
                authorKind = "agent",
                authorId = null,
                body = "",
                card = json(
                    """{"kind": "plan", "pages": [{"title": null, "text": "# Lazy-load the markdown editor", "pictures": [], "question": null}, {"title": "Where we are", "text": "Cold start is down to **740 ms** on the Pixel 6a, under the 800 ms target.", "pictures": [], "question": null}, {"title": null, "text": null, "pictures": [], "question": {"id": "q-lazy", "prompt": "Lazy-load the markdown editor in this PR?", "multi": false, "custom": true, "options": [{"label": "Yes, in this PR", "description": null, "picture": null}, {"label": "Separate PR", "description": null, "picture": null}]}}], "decision": null, "pictures": []}""",
                ),
                answeredAt = null,
                consumedAt = null,
                createdAt = "2027-01-15T08:00:00.000Z",
            ),
        SessionTree.Message(
            id = "q1",
            sessionId = "c2",
            authorKind = "agent",
            authorId = null,
            body = "",
            card = json("""{"kind": "question", "question": "Which branch should the onboarding screens land on?", "options": ["main", "release/1.4"], "custom": true, "answer": "main", "answers": ["main"]}"""),
            answeredAt = "2027-01-15T08:01:00.000Z",
            consumedAt = null,
            createdAt = "2027-01-15T07:59:00.000Z",
        ),
    ),
)

@Composable
fun RelayAskSpecimenScreen() {
    AppBackground {
      androidx.compose.foundation.layout.Box(Modifier.fillMaxSize().statusBarsPadding().testTag(RelayAskSpecimenTestId)) {
        val listState = rememberLazyListState()
        val senders = remember {
            FeedSenders(
                chat = TranscriptGrouping.Chat(sessionId = "assistant", title = "Assistant", agentId = "assistant", originSessionId = null),
                origin = null,
                onOpen = {},
            )
        }
        ActivityFeed(
            feed = FEED,
            live = false,
            listState = listState,
            follow = false,
            onFollowChange = {},
            agentTab = null,
            onAgentTabChange = {},
            working = false,
            answerEnabled = false,
            answerStates = emptyMap(),
            answerLabels = emptyMap(),
            onAnswer = { _, _, _ -> },
            onPlanFollowUp = { _, _, _ -> },
            senders = senders,
            renderCard = { row -> ChatAskCard(row, { _, _, settled -> settled(false) }, { _, _, settled -> settled(false) }) },
            askOrigins = ORIGINS,
            askActions = SPECIMEN_ACTIONS,
            header = {},
        )
      }
    }
}

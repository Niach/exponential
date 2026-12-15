package com.exponential.app

import android.content.Intent
import android.net.Uri
import android.util.Log
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.exponential.app.data.db.MessageEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.TeamMemberEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.steer.SteerSocket
import com.exponential.app.data.steer.SteerTestHooks
import com.exponential.app.data.steer.SteerTransport
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.TailEvent
import dagger.hilt.android.EntryPointAccessors
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #FEED-327 CAPTURE (not a gate): opening a LONG chat (500 transcript events,
 * 25 answered plan cards) whose device's join replay pauses 1.5 s mid-burst,
 * with no server: a local account, its rows and its stored tail seeded
 * straight into the app's stores, the device scripted through
 * [SteerTestHooks.transport]. The host records the screen
 * (`screenrecord`, started from here) and reads the frames. Run by hand:
 * `am instrument -w -e class com.exponential.app.Feed327OpenDeviceTest …`.
 */
@RunWith(AndroidJUnit4::class)
class Feed327OpenDeviceTest {
    private companion object {
        const val TAG = "FEED327"
        const val TEAM = "f3270000-0000-4000-8000-000000000001"
        const val USER = "f3270000-0000-4000-8000-000000000002"
        const val SESSION = "f3270000-0000-4000-8000-000000000003"
        const val DEVICE = "f3270000-0000-4000-8000-000000000004"
        const val TURNS = 125
        const val PAUSE_AFTER = 250
        const val PAUSE_MS = 1_500L
        const val TAIL = 200
        val BASE_MS = Instant.parse("2026-11-20T08:00:00Z").toEpochMilli()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @After
    fun tearDown() {
        SteerTestHooks.transport = null
        scope.cancel()
    }

    private fun at(i: Int) = BASE_MS + i * 60_000L
    private fun iso(i: Int) = Instant.ofEpochMilli(at(i)).toString()
    private fun cardId(turn: Int) = "f327c000-0000-4000-8000-%012d".format(turn)

    /** One turn = a question, the agent's answer; every 5th posts a plan card. */
    private fun events(): List<JsonObject> {
        val out = ArrayList<JsonObject>()
        for (t in 0 until TURNS) {
            out += buildJsonObject {
                put("kind", "user_message"); put("text", "Question $t: how should the open of a long chat behave?"); put("at", at(t * 4))
            }
            if (t % 5 == 0) {
                out += buildJsonObject {
                    put("kind", "tool"); put("id", "call-$t"); put("name", "mcp__exponential__exponential_show"); put("detail", "plan"); put("at", at(t * 4 + 1))
                }
                out += buildJsonObject {
                    put("kind", "tool_update"); put("id", "call-$t"); put("status", "completed"); put("at", at(t * 4 + 1))
                    putJsonObject("preview") { put("id", cardId(t)) }
                }
            } else {
                out += buildJsonObject {
                    put("kind", "narration"); put("text", "Looking at turn $t."); put("messageId", "pre-$t"); put("at", at(t * 4 + 1))
                }
                out += buildJsonObject {
                    put("kind", "tool"); put("id", "read-$t"); put("name", "Read"); put("detail", "AgentSessionScreen.kt"); put("at", at(t * 4 + 1))
                }
            }
            out += buildJsonObject {
                put("kind", "narration")
                put("text", "Answer $t. The newest rows stay where they are while the replay lands; nothing jumps. " +
                    "This line is long enough to wrap over two or three lines on a phone, like a real answer does.")
                put("messageId", "ans-$t")
                put("at", at(t * 4 + 2))
            }
        }
        return out
    }

    private class ScriptedSocket(private val scope: CoroutineScope, private val replay: List<JsonObject>) : SteerSocket {
        private val frames = Channel<String>(Channel.UNLIMITED)
        override val incoming: ReceiveChannel<String> get() = frames
        override suspend fun send(text: String) {
            if (!text.contains("\"join\"")) return
            scope.launch {
                Log.i(TAG, "join: replay starts")
                frames.send("""{"t":"activity_reset"}""")
                replay.forEachIndexed { index, event ->
                    if (index == PAUSE_AFTER) {
                        Log.i(TAG, "replay pauses after $PAUSE_AFTER events")
                        delay(PAUSE_MS)
                        Log.i(TAG, "replay resumes")
                    }
                    frames.send("""{"t":"activity","seq":${index + 1},"event":$event}""")
                }
                frames.send("""{"t":"activity_synced","firstSeq":1,"lastSeq":${replay.size}}""")
                Log.i(TAG, "replay synced")
            }
        }
        override fun cancel() { frames.close() }
        override suspend fun closeReason(): String? = null
    }

    @Test
    fun openALongChatWhoseReplayPausesMidBurst() = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext.applicationContext
        val hooks = EntryPointAccessors.fromApplication(context, ScreenshotSessionEntryPoint::class.java)
        val auth = hooks.authRepository()
        auth.accounts.value.map { it.id }.forEach(auth::removeAccount)
        // No server: the account's syncs fail quietly, its rows are local.
        auth.setInstanceUrl("http://127.0.0.1:9")
        auth.setToken(token = "feed327-capture", email = "rig@feed327.test", userId = USER, name = "Danny")
        val accountId = withTimeout(10_000) {
            while (auth.defaultAccountId.value == null) delay(20)
            auth.defaultAccountId.value!!
        }
        val db = hooks.databaseHolder().database(accountId)
        val now = Instant.now().toString()
        db.teamDao().upsert(TeamEntity(id = TEAM, name = "Feedback", slug = "feedback", createdAt = now, updatedAt = now))
        db.userDao().upsert(UserEntity(id = USER, name = "Danny", email = "rig@feed327.test", createdAt = now, updatedAt = now))
        db.teamMemberDao().upsert(TeamMemberEntity(id = "f3270000-0000-4000-8000-000000000005", teamId = TEAM, userId = USER, role = "owner", createdAt = now, updatedAt = now))
        db.sessionDao().upsert(
            SessionEntity(
                id = SESSION, teamId = TEAM, rootId = SESSION, userId = USER, deviceId = DEVICE,
                status = DomainContract.sessionStatusRunning, startedAt = iso(0), title = "Assistant",
                createdAt = iso(0), updatedAt = iso(TURNS * 4),
            ),
        )
        for (t in 0 until TURNS) {
            db.messageDao().upsert(
                MessageEntity(
                    id = "f327a000-0000-4000-8000-%012d".format(t), sessionId = SESSION, rootId = SESSION, teamId = TEAM,
                    authorKind = DomainContract.messageAuthorKindUser, authorId = USER,
                    body = "Question $t: how should the open of a long chat behave?",
                    consumedAt = iso(t * 4), deliveredAt = iso(t * 4), createdAt = iso(t * 4), updatedAt = iso(t * 4),
                ),
            )
            if (t % 5 == 0) {
                db.messageDao().upsert(
                    MessageEntity(
                        id = cardId(t), sessionId = SESSION, rootId = SESSION, teamId = TEAM,
                        authorKind = DomainContract.messageAuthorKindAgent, authorSessionId = SESSION,
                        card = """{"kind":"plan","plan":"## Plan $t\n\n1. Reproduce the jump\n2. Fix the commit\n3. Prove it","decision":"approved","fresh":false}""",
                        answeredAt = iso(t * 4 + 2), createdAt = iso(t * 4 + 1), updatedAt = iso(t * 4 + 2),
                    ),
                )
            }
        }
        // The stored tail: the newest TAIL events, as a previous open left them.
        val replay = events()
        val store = hooks.chatStores()
        withTimeout(15_000) { while (!store.hasStore) delay(50) }
        store.feedStore(SESSION).record(
            replay.mapIndexed { index, event -> TailEvent(event, (index + 1).toLong()) }.takeLast(TAIL),
        )
        store.flushFeeds()
        Log.i(TAG, "seeded ${replay.size} events, ${TURNS / 5} plan cards; tail ${TAIL}")

        SteerTestHooks.transport = { _ ->
            object : SteerTransport {
                override suspend fun open(codingSessionId: String): SteerSocket = ScriptedSocket(scope, replay)
            }
        }
        // The app up first (a cold start is not what this shows), then the
        // recording, then the chat opens from a link.
        val home = Intent(Intent.ACTION_MAIN).setClassName(context, MainActivity::class.java.name)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val scenario = ActivityScenario.launch<MainActivity>(home)
        delay(8_000)
        val record = instrumentation.uiAutomation.executeShellCommand(
            "screenrecord --time-limit 16 --bit-rate 8000000 /sdcard/feed327.mp4",
        )
        delay(700)
        Log.i(TAG, "opening the chat")
        context.startActivity(
            Intent(Intent.ACTION_VIEW, Uri.parse("exponential://session/$SESSION"))
                .setClassName(context, MainActivity::class.java.name)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        delay(16_500)
        record.close()
        scenario.close()
    }
}

package at.exponential.ui

import at.exponential.ui.compose.AudioSession
import at.exponential.ui.compose.AudioSessionPlayer
import at.exponential.ui.compose.MediaFiles
import at.exponential.ui.compose.MediaPlayback
import at.exponential.ui.compose.start
import at.exponential.ui.host.MediaRequest
import at.exponential.ui.json.JsonValue
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * FEED-346 (fixtures/audio-session.json): AudioPlayer plays ONE AT A TIME
 * PER APP. Every case replays through [AudioSession] (the one the
 * AudioPlayer leaves and the Markdown audio join), then the wiring through
 * real [MediaPlayback]s: starting one pauses the other, which keeps its
 * player and resumes there.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AudioSessionTest {
    /** A fixture player: records the session's pauses. */
    private class Fake(val id: String, val pauses: MutableList<String>) : AudioSessionPlayer {
        override fun pauseForSession() {
            pauses += id
        }
    }

    @Test
    fun replaysTheFixture() {
        Fixtures.require()
        val cases = Fixtures.json("audio-session.json")["cases"]!!.array!!
        assertEquals(7, cases.size)
        for (case in cases) {
            val name = case["name"]!!.string!!
            val session = AudioSession<AudioSessionPlayer>()
            val pauses = mutableListOf<String>()
            val players = case["players"]!!.array!!.associate { p -> p["id"]!!.string!!.let { it to Fake(it, pauses) } }
            for ((i, step) in case["steps"]!!.array!!.withIndex()) {
                val at = "$name, step $i"
                pauses.clear()
                fun player(key: String) = step[key]?.string?.let { players.getValue(it) }
                player("play")?.let { session.start(it) }
                player("pause")?.let { session.stop(it) }
                player("end")?.let { session.stop(it) }
                player("remove")?.let { session.stop(it) }
                val playing = step["playing"]!!
                assertEquals(at, if (playing.isNull) null else playing.string, (session.playing as Fake?)?.id)
                step["paused"]?.array?.let { expected -> assertEquals(at, expected.map { it.string!! }, pauses.toList()) }
                if (step["paused"] == null) assertTrue("$at: nothing else pauses", pauses.isEmpty())
            }
        }
    }

    private val context get() = RuntimeEnvironment.getApplication()

    private fun dataClip(seed: Int) =
        MediaRequest("data:audio/wav;base64," + java.util.Base64.getEncoder().encodeToString(ByteArray(64) { (it + seed).toByte() }))

    @Before
    fun reset() = MediaFiles.reset()

    @Test
    fun playingOnePlaybackPausesTheOther() = runBlocking {
        val session = AudioSession<AudioSessionPlayer>()
        val a = MediaPlayback(context, session)
        val b = MediaPlayback(context, session)
        val video = MediaPlayback(context)
        a.play(dataClip(1))
        assertTrue(a.playing)
        b.play(dataClip(2))
        assertTrue(b.playing)
        assertFalse("starting b pauses a", a.playing)
        val aPlayer = a.player
        assertSame("a keeps its player (and position)", aPlayer, a.player)
        a.play(dataClip(1))
        assertTrue(a.playing)
        assertSame("a resumes on its player", aPlayer, a.player)
        assertFalse("resuming a pauses b", b.playing)
        video.play(dataClip(3))
        assertTrue("a video stays out of the session", a.playing && video.playing)
        a.pause()
        assertNull(session.playing)
        b.play(dataClip(2))
        b.stop()
        assertNull("a removed player leaves none playing", session.playing)
        a.stop()
        video.stop()
    }
}

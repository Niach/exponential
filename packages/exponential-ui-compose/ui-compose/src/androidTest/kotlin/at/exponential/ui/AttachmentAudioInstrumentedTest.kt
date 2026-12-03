package at.exponential.ui

import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.font.createFontFamilyResolver
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.media3.common.Player
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import at.exponential.ui.compose.MediaPlayback
import at.exponential.ui.host.HostPlugin
import at.exponential.ui.host.MediaOptions
import at.exponential.ui.host.MediaRule
import at.exponential.ui.measure.TextShaper
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/**
 * #FEED-323: an AudioPlayer whose `src` is a relative `/api/attachments/<id>`
 * of an AAC m4a (audio/mp4) plays on Android the way the chat card host
 * (apps/android CardSurfaceView) sets it up: the instance origin as
 * `baseUrl`, a bearer rule on `<origin>/api/attachments/`, the origin's
 * scheme and host allowed. A loopback server stands in for the route
 * (apps/web routes/api/attachments/$attachmentId.ts): 401 without the
 * bearer, `Accept-Ranges: bytes`, a single Range = 206. Both a faststart
 * file and one with its `moov` at the end (a seek past the first range).
 */
@RunWith(AndroidJUnit4::class)
class AttachmentAudioInstrumentedTest {
    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext
    private val token = "test-token-feed-323"
    private lateinit var server: ServerSocket
    private val seen = CopyOnWriteArrayList<String>()
    private val files = HashMap<String, ByteArray>()

    @Before
    fun start() {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        files["fast"] = assets.open("tone-aac.m4a").readBytes()
        files["moovend"] = assets.open("tone-aac-moov-end.m4a").readBytes()
        server = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val s = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) { runCatching { serve(s) } }
            }
        }
    }

    @After
    fun stop() {
        server.close()
    }

    private fun serve(s: Socket) = s.use {
        val reader = BufferedReader(InputStreamReader(s.getInputStream(), Charsets.ISO_8859_1))
        val line = reader.readLine() ?: return
        val headers = HashMap<String, String>()
        while (true) {
            val h = reader.readLine() ?: break
            if (h.isEmpty()) break
            val i = h.indexOf(':')
            if (i > 0) headers[h.substring(0, i).trim().lowercase()] = h.substring(i + 1).trim()
        }
        val path = line.split(' ').getOrNull(1) ?: ""
        seen += "$line range=${headers["range"]} auth=${headers["authorization"] != null}"
        val out = s.getOutputStream()
        fun respond(status: String, extra: List<String>, body: ByteArray) {
            val head = (listOf("HTTP/1.1 $status", "Content-Length: ${body.size}", "Connection: close") + extra).joinToString("\r\n") + "\r\n\r\n"
            out.write(head.toByteArray(Charsets.ISO_8859_1))
            if (!line.startsWith("HEAD")) out.write(body)
            out.flush()
        }
        if (headers["authorization"] != "Bearer $token") return respond("401 Unauthorized", emptyList(), ByteArray(0))
        val bytes = files[path.substringAfterLast('/')] ?: return respond("404 Not Found", emptyList(), ByteArray(0))
        val common = listOf("Content-Type: audio/mp4", "Accept-Ranges: bytes", "Cache-Control: private, max-age=31536000, immutable")
        val range = headers["range"]?.let { Regex("^bytes=(\\d*)-(\\d*)$").find(it) }
        if (range == null) return respond("200 OK", common, bytes)
        val (a, b) = range.destructured
        val start = a.toLongOrNull() ?: (bytes.size - (b.toLongOrNull() ?: 0))
        val end = if (a.isEmpty()) bytes.size - 1L else (b.toLongOrNull() ?: (bytes.size - 1L)).coerceAtMost(bytes.size - 1L)
        if (start >= bytes.size) return respond("416 Range Not Satisfiable", listOf("Content-Range: bytes */${bytes.size}"), ByteArray(0))
        respond("206 Partial Content", common + "Content-Range: bytes $start-$end/${bytes.size}", bytes.copyOfRange(start.toInt(), end.toInt() + 1))
    }

    /** The chat card host's media options for an instance at [origin] (CardSurfaceView's CardSurfaceHost). */
    private fun model(origin: String): SurfaceModel {
        val density = context.resources.displayMetrics.density
        val fallback = TextShaper(TextMeasurer(createFontFamilyResolver(context), Density(density, 1f), LayoutDirection.Ltr), density, context) { null }
        val host = object : HostPlugin {
            override val mediaOptions = MediaOptions(
                baseUrl = origin,
                rules = listOf(MediaRule("$origin/api/attachments/", mapOf("Authorization" to "Bearer $token"))),
                schemes = listOf("https", "http"),
                allowPrivate = listOf("127.0.0.1"),
            )
        }
        return SurfaceModel(id = "chat", options = SurfaceOptions(theme = ThemeHandle.builtin("exponential"), mode = Mode.Dark), host = host, shaper = { fallback })
    }

    private fun <T> poll(what: String, timeoutMs: Long = 15_000, read: () -> T, done: (T) -> Boolean): T {
        val until = System.currentTimeMillis() + timeoutMs
        var last = read()
        while (!done(last)) {
            if (System.currentTimeMillis() > until) fail("$what: last $last; requests ${seen.joinToString(" | ")}")
            Thread.sleep(50)
            last = read()
        }
        return last
    }

    private fun playsToReady(id: String) {
        val origin = "http://127.0.0.1:${server.localPort}"
        val m = model(origin)
        val request = m.mediaRequest("/api/attachments/$id")
        assertNotNull("the relative attachment src is allowed", request)
        request!!
        assertEquals("$origin/api/attachments/$id", request.url)
        assertEquals("Bearer $token", request.headers["Authorization"])
        val playback = MediaPlayback(context)
        try {
            runBlocking(Dispatchers.Main) { playback.play(request, police = m::mediaRequest) }
            assertEquals(null, playback.error)
            poll("the player READY", read = {
                runBlocking(Dispatchers.Main) {
                    val p = playback.player
                    if (p == null) "no player (error ${playback.error})" to null else p.playbackState to p.playerError?.errorCodeName
                }
            }) { it.first == Player.STATE_READY }
            val length = poll("the item's length", read = { runBlocking(Dispatchers.Main) { playback.tick(); playback.durationMs } }) { it != null }!!
            assertTrue("length $length ms", length in 2_900L..3_100L)
            assertTrue("every request carried the bearer: $seen", seen.all { it.endsWith("auth=true") })
        } finally {
            runBlocking(Dispatchers.Main) { playback.stop() }
        }
    }

    @Test
    fun aRelativeAttachmentM4aPlays() = playsToReady("fast")

    @Test
    fun anM4aWithItsMoovAtTheEndPlays() = playsToReady("moovend")

    @Test
    fun aRefusedStreamIsAVisibleError() {
        val origin = "http://127.0.0.1:${server.localPort}"
        val m = model(origin)
        val request = m.mediaRequest("/api/attachments/missing")!!
        val playback = MediaPlayback(context)
        try {
            runBlocking(Dispatchers.Main) { playback.play(request, police = m::mediaRequest) }
            assertNotNull("a 404 is an error, not silence", playback.error)
            assertEquals(false, playback.playing)
        } finally {
            runBlocking(Dispatchers.Main) { playback.stop() }
        }
    }
}

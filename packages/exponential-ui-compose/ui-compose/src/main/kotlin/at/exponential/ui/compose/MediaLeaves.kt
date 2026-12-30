package at.exponential.ui.compose

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.ui.PlayerView
import at.exponential.ui.catalog.CatalogConstants
import at.exponential.ui.primitives.ImageSource
import androidx.compose.ui.semantics.role
import at.exponential.ui.catalog.CatalogConstants.TREE_GUIDE_BRIDGE
import at.exponential.ui.catalog.CatalogConstants.TREE_GUIDE_COLUMN
import at.exponential.ui.catalog.CatalogConstants.TREE_GUIDE_RADIUS
import at.exponential.ui.ffi.FfiImageHeader
import at.exponential.ui.ffi.mediaImageHeader
import at.exponential.ui.host.MediaLimits
import at.exponential.ui.host.MediaRequest
import at.exponential.ui.json.JsonValue
import at.exponential.ui.json.Props
import at.exponential.ui.json.list
import at.exponential.ui.json.num
import at.exponential.ui.json.str
import at.exponential.ui.model.carouselPage
import at.exponential.ui.paint.DateModel
import at.exponential.ui.primitives.AvatarFallback
import at.exponential.ui.primitives.AvatarView
import at.exponential.ui.primitives.Rgba
import at.exponential.ui.primitives.DataViz
import at.exponential.ui.theme.ResolvedTextStyle
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The media loader the leaves share (no image library). It loads ONLY a
 * policed [MediaRequest] (the host's media policy already allowed it):
 * `http(s)` (its headers sent; redirects followed by hand, each hop passed
 * through the policy again, an https → http hop refused) and `data:` URIs; never a local file or content
 * URI. Every load enforces [MediaLimits] (catalog/host.json `media.limits`):
 * Content-Length up front and the body as it streams, connect + read
 * timeouts and a deadline over the whole request, width × height read from
 * the header BEFORE decoding. Decoded with `BitmapFactory` on the IO
 * dispatcher, downsampled to ≤ 2048 px, cached per URL (an LRU of 48
 * pictures); failures are remembered so a broken URL is not refetched per
 * frame.
 */
object LeafImages {
    private const val MAX_SIDE = 2048
    private const val MAX_REDIRECTS = 5
    private val cache = LruCache<String, ImageBitmap>(48)
    private val failed = HashSet<String>()

    /** Why a load failed (each paints the fallback, like a 404). */
    enum class Failure { Denied, Http, TooLarge, Timeout, TooManyPixels, Undecodable }

    /** A failed load and its [reason]. */
    class LoadFailure(val reason: Failure, message: String) : java.io.IOException(message)

    /** A cached picture (null = not loaded yet or failed). */
    fun cached(url: String): ImageBitmap? = cache.get(url)

    /** Put a decoded picture for `url` in the cache (tests: a picture that loaded without the network). */
    internal fun seed(url: String, bitmap: ImageBitmap) {
        cache.put(url, bitmap)
    }

    /** Did `url` fail to load? */
    fun hasFailed(url: String): Boolean = synchronized(failed) { failed.contains(url) }

    /** Drop every cached picture and failure (memory pressure, a host reset). */
    fun clear() {
        cache.evictAll()
        synchronized(failed) { failed.clear() }
    }

    /**
     * Load a policed request (cache first); null when it fails. [police]
     * re-checks a redirect's target (null = denied).
     */
    suspend fun load(
        request: MediaRequest,
        limits: MediaLimits = MediaLimits.contract,
        police: (String) -> MediaRequest? = { null },
        appFile: at.exponential.ui.host.AppFileLoader? = null,
    ): ImageBitmap? {
        val url = request.url
        cache.get(url)?.let { return it }
        // VAPP-271: an `app-file:` request reads the host's app files (none = nothing loads).
        val fileId = at.exponential.ui.host.appFileId(url)
        if (fileId != null && appFile == null) return null
        if (hasFailed(url)) return null
        val bitmap = withContext(Dispatchers.IO) {
            runCatching {
                val bytes = if (fileId != null && appFile != null) appFileBytes(fileId, appFile, limits) else fetch(request, limits, police)
                decode(bytes, limits)
            }.getOrNull()
        }
        if (bitmap == null) {
            synchronized(failed) { failed.add(url) }
            return null
        }
        cache.put(url, bitmap)
        return bitmap
    }

    /**
     * VAPP-271: one app file's bytes within [limits] (`timeoutMs`, `maxBytes`).
     * A missing file fails like a 404. Throws [LoadFailure].
     */
    suspend fun appFileBytes(fileId: String, appFile: at.exponential.ui.host.AppFileLoader, limits: MediaLimits = MediaLimits.contract): ByteArray {
        val bytes = kotlinx.coroutines.withTimeoutOrNull(limits.timeoutMs) { appFile(fileId) ?: throw LoadFailure(Failure.Http, "app file $fileId not found") }
            ?: throw LoadFailure(Failure.Timeout, "app file $fileId timed out")
        if (bytes.size.toLong() > limits.maxBytes) throw LoadFailure(Failure.TooLarge, "${bytes.size} > ${limits.maxBytes}")
        return bytes
    }

    /** The bytes of a policed request within [limits] (blocking). Throws [LoadFailure]. */
    fun fetch(request: MediaRequest, limits: MediaLimits = MediaLimits.contract, police: (String) -> MediaRequest? = { null }): ByteArray {
        val deadline = System.nanoTime() + limits.timeoutMs * 1_000_000
        var current = request
        repeat(MAX_REDIRECTS + 1) {
            if (schemeOf(current.url) == "data") return dataBytes(current.url, limits)
            val conn = connect(current, deadline)
            try {
                val code = responseCode(conn)
                if (code in 300..399) {
                    current = redirectHop(current, conn.getHeaderField("Location"), police)
                    return@repeat
                }
                if (code !in 200..299) throw LoadFailure(Failure.Http, "HTTP $code")
                val length = conn.contentLengthLong
                if (length > limits.maxBytes) throw LoadFailure(Failure.TooLarge, "Content-Length $length > ${limits.maxBytes}")
                return conn.inputStream.use { readCapped(it, limits.maxBytes, deadline) }
            } finally {
                conn.disconnect()
            }
        }
        throw LoadFailure(Failure.Http, "too many redirects")
    }

    /**
     * Where a policed http(s) stream ends up (blocking): a probe GET
     * (`Range: bytes=0-0`, the body never read) follows the redirect chain
     * by hand, each hop through [redirectHop], and returns the FINAL hop's
     * request (its url + the headers the policy rebuilt for it). The byte
     * cap does not apply (catalog/host.json: Video / Audio stream); the
     * timeout does. Throws [LoadFailure].
     */
    fun resolveStream(request: MediaRequest, limits: MediaLimits = MediaLimits.contract, police: (String) -> MediaRequest? = { null }): MediaRequest {
        val deadline = System.nanoTime() + limits.timeoutMs * 1_000_000
        var current = request
        repeat(MAX_REDIRECTS + 1) {
            val conn = connect(current, deadline, mapOf("Range" to "bytes=0-0"))
            try {
                val code = responseCode(conn)
                if (code in 300..399) {
                    current = redirectHop(current, conn.getHeaderField("Location"), police)
                    return@repeat
                }
                // 416: an empty item, still the final url.
                if (code !in 200..299 && code != 416) throw LoadFailure(Failure.Http, "HTTP $code")
                return current
            } finally {
                conn.disconnect()
            }
        }
        throw LoadFailure(Failure.Http, "too many redirects")
    }

    /**
     * One redirect hop from [current] to [location] (relative to it): the
     * target goes through [police] again (null = denied; its headers are
     * rebuilt, so a hop that leaves a rule's prefix loses the rule's
     * headers), and an https → http downgrade is refused. Throws [LoadFailure].
     */
    fun redirectHop(current: MediaRequest, location: String?, police: (String) -> MediaRequest?): MediaRequest {
        if (location == null) throw LoadFailure(Failure.Http, "redirect without Location")
        val next = runCatching { URL(URL(current.url), location).toString() }.getOrElse { throw LoadFailure(Failure.Http, "bad Location $location") }
        if (isDowngrade(current.url, next)) throw LoadFailure(Failure.Denied, "redirect downgrades to $next")
        val policed = police(next) ?: throw LoadFailure(Failure.Denied, "redirect to $next")
        if (isDowngrade(current.url, policed.url)) throw LoadFailure(Failure.Denied, "redirect downgrades to ${policed.url}")
        return policed
    }

    /** `https:` → `http:`. */
    fun isDowngrade(from: String, to: String): Boolean = schemeOf(from) == "https" && schemeOf(to) == "http"

    internal fun schemeOf(url: String): String = url.substringBefore(':', "").lowercase()

    /** An http(s) connection for [request] that never follows redirects itself. Throws [LoadFailure]. */
    private fun connect(request: MediaRequest, deadline: Long, extra: Map<String, String> = emptyMap()): HttpURLConnection {
        val scheme = schemeOf(request.url)
        if (scheme != "http" && scheme != "https") throw LoadFailure(Failure.Denied, "scheme $scheme")
        val remaining = ((deadline - System.nanoTime()) / 1_000_000).coerceAtLeast(1).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
        val conn = URL(request.url).openConnection() as HttpURLConnection
        conn.connectTimeout = remaining
        conn.readTimeout = remaining
        conn.instanceFollowRedirects = false
        for ((k, v) in request.headers) conn.setRequestProperty(k, v)
        for ((k, v) in extra) conn.setRequestProperty(k, v)
        return conn
    }

    private fun responseCode(conn: HttpURLConnection): Int = try {
        conn.responseCode
    } catch (e: java.net.SocketTimeoutException) {
        throw LoadFailure(Failure.Timeout, "timed out")
    }

    /** Read [input] to the end: more than [maxBytes] or past [deadline] (nanoTime) fails. */
    fun readCapped(input: InputStream, maxBytes: Long, deadline: Long = Long.MAX_VALUE): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        var total = 0L
        while (true) {
            val n = try {
                input.read(buf)
            } catch (e: java.net.SocketTimeoutException) {
                throw LoadFailure(Failure.Timeout, "timed out")
            }
            if (n < 0) break
            total += n
            if (total > maxBytes) throw LoadFailure(Failure.TooLarge, "body over ${maxBytes} bytes")
            if (System.nanoTime() > deadline) throw LoadFailure(Failure.Timeout, "timed out")
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }

    /** A `data:[mime][;base64],payload` URI's bytes (within the byte cap). */
    private fun dataBytes(url: String, limits: MediaLimits): ByteArray {
        val comma = url.indexOf(',')
        if (comma < 0) throw LoadFailure(Failure.Undecodable, "data uri without a comma")
        val meta = url.substring(5, comma)
        val payload = url.substring(comma + 1)
        val bytes = if (meta.endsWith(";base64", ignoreCase = true)) {
            if (payload.length / 4L * 3 > limits.maxBytes) throw LoadFailure(Failure.TooLarge, "data uri over ${limits.maxBytes} bytes")
            runCatching { java.util.Base64.getMimeDecoder().decode(payload) }.getOrElse { throw LoadFailure(Failure.Undecodable, "bad base64") }
        } else {
            java.net.URLDecoder.decode(payload.replace("+", "%2B"), "UTF-8").toByteArray(Charsets.ISO_8859_1)
        }
        if (bytes.size > limits.maxBytes) throw LoadFailure(Failure.TooLarge, "data uri over ${limits.maxBytes} bytes")
        return bytes
    }

    /** An image's size before any decode: width × height × frames count against `maxPixels`. */
    data class PixelSize(val width: Long, val height: Long, val frames: Long)

    /**
     * Width × height × frames before any decode, the core's ONE rule
     * (`mediaImageHeader`, as React, gpui and SwiftUI): PNG, JPEG, GIF,
     * WebP, BMP and SVG read by the core (an unreadable one = null,
     * refused; an animated GIF, APNG or WebP counts its frames); any other
     * format from BitmapFactory `inJustDecodeBounds` (one frame).
     */
    fun pixelSize(bytes: ByteArray): PixelSize? = when (val header = mediaImageHeader(bytes)) {
        is FfiImageHeader.Size -> PixelSize(header.width.toLong(), header.height.toLong(), max(header.frames.toLong(), 1L))
        FfiImageHeader.Unreadable -> null
        FfiImageHeader.Unknown -> {
            val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
            if (opts.outWidth <= 0 || opts.outHeight <= 0) null else PixelSize(opts.outWidth.toLong(), opts.outHeight.toLong(), 1L)
        }
    }

    /** Check width × height × frames against [limits] BEFORE any decode. Throws [LoadFailure]. */
    fun checkPixels(size: PixelSize, limits: MediaLimits) {
        if (size.width * size.height * size.frames > limits.maxPixels) {
            val frames = if (size.frames > 1) " × ${size.frames} frames" else ""
            throw LoadFailure(Failure.TooManyPixels, "${size.width}×${size.height}$frames over ${limits.maxPixels} pixels")
        }
    }

    /** Decode within the limits: the size first (refused over `maxPixels`), then a downsampled decode. */
    fun decode(bytes: ByteArray, limits: MediaLimits = MediaLimits.contract): ImageBitmap {
        val size = pixelSize(bytes) ?: throw LoadFailure(Failure.Undecodable, "no image header")
        checkPixels(size, limits)
        val w = size.width.toInt()
        val h = size.height.toInt()
        var sample = 1
        while (max(w, h) / sample > MAX_SIDE) sample *= 2
        val opts = BitmapFactory.Options().apply { inSampleSize = sample }
        val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: throw LoadFailure(Failure.Undecodable, "decode failed")
        return bmp.asImageBitmap()
    }
}

/**
 * The picture at `src`: the surface's policed media request (the host's
 * `resolveUrl`, then its media policy; denied = null, the fallback paints),
 * loading in the background; null while loading / without one.
 */
@Composable
internal fun rememberLeafImage(cx: LeafContext, src: String): ImageBitmap? = rememberPolicedImage(cx.model, src)

/** [rememberLeafImage] for any surface painter (markdown images too). */
@Composable
internal fun rememberPolicedImage(model: at.exponential.ui.model.SurfaceModel, src: String): ImageBitmap? {
    if (src.isEmpty()) return null
    val request = remember(src, model.host) { model.mediaRequest(src) } ?: return null
    val image by produceState(LeafImages.cached(request.url), request) {
        value = LeafImages.load(request, police = { model.mediaRequest(it) }, appFile = model.host.appFile)
    }
    return image
}

/** `Icon`: the host icon by name (tone-tinted), else the built-in glyph or the placeholder, centred. */
@Composable
internal fun IconLeaf(cx: LeafContext) {
    val name = cx.props.str("name").ifEmpty { "ui-icon-placeholder" }
    val tone = cx.props.str("tone")
    // `color` (a `$color.<name>` token or the host's bound hex) wins over `tone`; unreadable = ignored.
    val color = cx.propColor(cx.props.str("color")) ?: if (tone.isEmpty()) cx.ink else cx.tone(tone) ?: cx.ink
    val r = cx.inner
    LeafFrame {
        IconView(name, max(1f, min(r.width, r.height)), color, cx.model, Modifier.align(Alignment.Center), rtl = cx.rtl)
    }
}

/**
 * `Avatar` (fixtures/avatar.json, #EXP-1629): the picture when `src` loads,
 * wearing the `Avatar/image` ring over its fill (the whole round box,
 * #EXP-1629); else the initials of `name`, tinted from
 * the hue key (#EXP-1754: the `seed`, a user id, else the trimmed `name`,
 * which may be an email: the palette hue at 20% under the letters in the hue)
 * or, with no key, in the `Avatar/fallback` recipe's colours. The letters take
 * the fallback recipe's size and weight.
 */
@Composable
internal fun AvatarLeaf(cx: LeafContext) {
    val name = cx.props.str("name")
    val seed = AvatarFallback.hueKey(cx.props.str("seed"), name).orEmpty()
    // #EXP-2224: an Avatar PART (CodeBlock's `blameAvatar`) sizes its letters by its own `size`.
    val fallback = if (cx.node.part != null) cx.part("Avatar", "fallback", cx.props) else cx.part("Avatar", "fallback")
    val size = min(cx.size.width, cx.size.height)
    val fs = fallback.px("fontSize")
    val picture = rememberLeafImage(cx, cx.props.str("src"))
    val ring = if (picture != null) cx.part("Avatar", "image").style else null
    LeafFrame {
        AvatarView(
            name = name,
            modifier = Modifier.align(Alignment.Center),
            seed = seed,
            size = size.dp,
            fill = if (seed.isEmpty()) fallback.style.background else null,
            ink = if (seed.isEmpty()) fallback.color else null,
            fontSize = fs?.sp ?: androidx.compose.ui.unit.TextUnit.Unspecified,
            fontWeight = fallback.style.fontWeight?.let { FontWeight(it) } ?: FontWeight.Normal,
            contentDescription = null,
            ring = ring?.borderColor?.takeIf { ring.borderWidth > 0f },
            ringWidth = (ring?.borderWidth ?: 0f).dp,
            picture = picture?.let { bmp -> { Image(bmp, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) } },
            pictureFill = ring?.background,
            dark = cx.model.mode == at.exponential.ui.theme.Mode.Dark,
        )
    }
}

/**
 * The placeholder an `Image` paints without a loaded picture (×4, web's
 * `Image/fallback`): the `muted` fill with the STATIC `fallback` icon
 * (default `builtinIcons["Image.fallback"]`, Lucide `circle-dashed`) at
 * `control.iconLg` in `mutedForeground`, centred; no caption. Under a
 * sibling overlay (a Mosaic's `+N` scrim) only the fill paints; over an
 * ancestor's own background (a Mosaic tile, a tinted cover) no fill.
 */
@Composable
internal fun ImagePlaceholder(cx: LeafContext, covered: Boolean = false) {
    val fallback = cx.part("Image", "fallback")
    val ink = fallback.color ?: cx.themeColor("mutedForeground") ?: cx.ink
    // The fill only where nothing behind the Image paints one (web: a
    // Mosaic tile's `muted`, a tinted cover box show through).
    val fill = if (backdropPainted(cx)) Color.Transparent else fallback.style.background ?: cx.themeColor("muted") ?: ink.copy(alpha = ink.alpha * 0.08f)
    Box(Modifier.fillMaxSize().background(fill), contentAlignment = Alignment.Center) {
        if (!covered) {
            val size = cx.control("iconLg", 24f)
            val name = cx.props.str("fallback").ifEmpty { "ui-icon-placeholder" }
            IconOrGlyph(name, Glyph.CircleDashed, size, cx, ink)
        }
    }
}

/** Does an ancestor of the Image paint a background (it shows through the placeholder)? */
private fun backdropPainted(cx: LeafContext): Boolean {
    var i = cx.node.parent
    while (i != null) {
        if (cx.model.style(i).background != null) return true
        i = cx.model.node(i)?.parent
    }
    return false
}

/**
 * Is the Image [index] under a sibling overlay (a Mosaic tile's `more` scrim)?
 * A macro's expanded nodes carry no `part` over the FFI, only their path id
 * (`<tile>.more`), so the scrim is found by that too.
 */
private fun imageCovered(cx: LeafContext): Boolean {
    val parent = cx.node.parent?.let { cx.model.node(it) } ?: return false
    return parent.children.any { c ->
        c != cx.index && cx.model.node(c)?.let { (it.part == "more" || it.id == "${parent.id}.more") && !it.hidden } == true
    }
}

/**
 * #EXP-1926 (image-actions.json `imageSource`): a picture the host's source
 * rule does not load: a [ImageSource.Link] = THE Markdown link look (the
 * `Markdown/link` colour, underlined) in the picture's place, a press opens
 * it through the URL policy and the host; a [ImageSource.Text] = its text
 * in the muted ink (nothing when empty). Never fetched, no image menu.
 */
@Composable
internal fun ImageSourceText(cx: LeafContext, source: ImageSource) {
    val model = cx.model
    when (source) {
        ImageSource.Load -> Unit
        is ImageSource.Link -> Box(Modifier.fillMaxSize()) {
            val color = cx.part("Markdown", "link").color ?: cx.themeColor("primary") ?: cx.ink
            ShapedText(
                source.text,
                modifier = Modifier
                    .semantics { this.role = Role.Button }
                    .pointerInput(source.href) { detectTapGestures { model.openHref(source.href) } },
                style = cx.composeTextStyle(color = color).copy(textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        is ImageSource.Text -> if (source.text.isNotEmpty()) {
            ShapedText(
                source.text,
                modifier = Modifier.fillMaxSize(),
                style = cx.composeTextStyle(color = cx.themeColor("mutedForeground") ?: cx.ink),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** #EXP-1926: the host's image menu for the picture node [nodeId], anchored at its centre (open while [SurfaceModel.imageMenuFor] is it). */
@Composable
internal fun ImageMenuAnchor(model: at.exponential.ui.model.SurfaceModel, nodeId: String, src: String, alt: String) {
    val host = model.host
    if (!host.hasImageMenu || src.isEmpty()) return
    val target = remember(src, alt, model) { at.exponential.ui.host.ImageTarget(src, alt) { model.originalImageBytes(src) } }
    Box(Modifier.fillMaxSize().wrapContentSize(Alignment.Center)) {
        host.ImageMenu(target, expanded = model.imageMenuFor == nodeId, onDismiss = { if (model.imageMenuFor == nodeId) model.imageMenuFor = null })
    }
}

/** `Image`: the picture scaled by `fit` (cover default; contain / scaleDown fit; fill stretches), clipped; else the placeholder. #EXP-1926: a source the host does not load = [ImageSourceText]; a rendered one carries the host's image menu. */
@Composable
internal fun ImageLeaf(cx: LeafContext) {
    val src = cx.props.str("src")
    val alt = cx.props.str("alt")
    val source = remember(src, alt, cx.model.host) { cx.model.imageSource(src, alt) }
    if (source != ImageSource.Load) {
        ImageSourceText(cx, source)
        return
    }
    val picture = rememberLeafImage(cx, src)
    val scale = when (cx.props.str("fit")) {
        "contain", "scaleDown" -> ContentScale.Fit
        "fill" -> ContentScale.FillBounds
        "none" -> ContentScale.None
        else -> ContentScale.Crop
    }
    Box(Modifier.fillMaxSize().clipToBounds()) {
        if (picture != null) {
            Image(picture, null, Modifier.fillMaxSize(), contentScale = scale)
            ImageMenuAnchor(cx.model, cx.node.id, src, alt)
        } else {
            ImagePlaceholder(cx, covered = imageCovered(cx))
        }
    }
}

/**
 * The leaf's [MediaPlayback] (released when the leaf leaves the
 * composition) and the policed request for its `src` (null = no src or
 * DENIED: nothing loads, the controls stay inert).
 */
@Composable
private fun rememberPlayback(model: at.exponential.ui.model.SurfaceModel, src: String, audio: Boolean = false): Pair<MediaPlayback, MediaRequest?> {
    val context = LocalContext.current
    // FEED-346: an AudioPlayer joins the app's one audio session (a Video stays out).
    val playback = remember { MediaPlayback(context.applicationContext ?: context, if (audio) AudioSession.app else null) }
    DisposableEffect(playback) { onDispose { playback.stop() } }
    // The leaf's identity (enabled, a src change stops); a press asks
    // `model.mediaRequest(src)` AGAIN (#FEED-323): a host's auth header is read
    // when playback starts, never frozen at first composition.
    val request = remember(src, model.host) { if (src.isEmpty()) null else model.mediaRequest(src) }
    return playback to request
}

/**
 * `Video`: `src` plays through the policed media request (ExoPlayer in a
 * `PlayerView` with the platform's controls; `autoplay` = muted on
 * appear); before that the poster (or a dark tint), a play button (a
 * spinner, inert, while the source opens) and the duration. A denied src stays that poster with an inert play glyph
 * (React's sourceless `<video>`).
 */
@Composable
internal fun VideoLeaf(cx: LeafContext) {
    VideoView(
        cx.model,
        src = cx.props.str("src"),
        poster = cx.props.str("poster"),
        autoplay = cx.props["autoplay"]?.bool == true,
        durationMs = cx.props.num("durationMs"),
        durationStyle = cx.composeTextStyle(ts = ResolvedTextStyle(12f, 400, 16f, cx.textStyle.fontFamily), color = Color.White),
    )
}

/**
 * The Video native's look and playback, shared by [VideoLeaf] and a
 * Markdown video attachment (#VAPP-258: no poster, its play button).
 */
@Composable
internal fun VideoView(
    model: at.exponential.ui.model.SurfaceModel,
    src: String,
    poster: String,
    autoplay: Boolean,
    durationMs: Double?,
    durationStyle: androidx.compose.ui.text.TextStyle,
) {
    val (playback, request) = rememberPlayback(model, src)
    val scope = rememberCoroutineScope()
    LaunchedEffect(request, autoplay) {
        if (autoplay && request != null) {
            playback.play(request, muted = true, police = model::mediaRequest)
        } else if (playback.opened != request) {
            playback.stop()
        }
    }
    val player = playback.player
    Box(Modifier.fillMaxSize().clipToBounds().background(Color.Black.copy(alpha = 0.85f))) {
        if (player != null) {
            AndroidView(
                factory = { PlayerView(it).apply { useController = true } },
                modifier = Modifier.fillMaxSize(),
                update = { it.player = player },
                onRelease = { it.player = null },
            )
            return@Box
        }
        val picture = rememberPolicedImage(model, poster)
        if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        Box(
            Modifier
                .align(Alignment.Center)
                .size(44.dp)
                .background(Color.White.copy(alpha = 0.18f), CircleShape)
                .clickable(enabled = request != null && !playback.loading, role = Role.Button) {
                    scope.launch { playback.play(model.mediaRequest(src) ?: request, police = model::mediaRequest) }
                },
            contentAlignment = Alignment.Center,
        ) {
            if (playback.loading) SpinnerView(20f, Color.White) else GlyphView(Glyph.Play, 20f, Color.White)
        }
        durationMs?.let { ms ->
            ShapedText(
                DateModel.formatDuration(ms),
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = 8.dp, bottom = 6.dp)
                    .background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(4.dp))
                    .padding(horizontal = 6.dp, vertical = 2.dp),
                style = durationStyle,
                maxLines = 1,
            )
        }
    }
}

/**
 * `AudioPlayer`: the title line over a controls capsule. `src` plays
 * through the policed media request: play / pause (a spinner, inert,
 * while the source opens), the track fills with
 * the position (a press seeks), `elapsed / length` (the item's, else
 * `durationMs`). A denied src keeps the controls inert. #FEED-324
 * `size: compact` = the play control and the clock only, the capsule sized
 * to them at the start edge (a Row's trailing slot), the title its name.
 */
@Composable
internal fun AudioLeaf(cx: LeafContext) {
    val title = cx.props.str("title")
    InnerBox(cx) {
        AudioView(
            cx,
            src = cx.props.str("src"),
            title = title,
            durationMs = cx.props.num("durationMs")?.toLong()?.takeIf { it > 0 },
            // The `AudioPlayer/controls` recipe height (`$control.row`; compact `$control.buttonSm`).
            rowHeight = cx.part("AudioPlayer", "controls", cx.props).px("height") ?: cx.control("row", 40f),
            startMs = cx.props.num("startMs")?.toLong()?.coerceAtLeast(0) ?: 0L,
            peaks = cx.props.list("peaks").map { it.number },
            compact = cx.props.str("size") == "compact",
            titleLine = { LeafLine(cx, it, color = cx.part("AudioPlayer", "track").color ?: cx.ink) },
        )
    }
}

/**
 * #FEED-324: a compact AudioPlayer's reserved clock text (web
 * `audioClockReserve`, gpui `audio_compact_clock`): the given length twice,
 * else `00:00 / 00:00`.
 */
internal fun audioClockReserve(durationMs: Long?): String {
    if (durationMs == null || durationMs <= 0) return "00:00 / 00:00"
    val t = DateModel.formatDuration(durationMs.toDouble())
    return "$t / $t"
}

/**
 * The AudioPlayer native's look and playback (the title line over the
 * controls capsule), shared by [AudioLeaf] and a Markdown audio
 * attachment (#VAPP-258: `name` as the title, [rowHeight] = its measured row).
 */
@Composable
internal fun AudioView(
    cx: LeafContext,
    src: String,
    title: String,
    durationMs: Long?,
    rowHeight: Float = 40f,
    peaks: List<Double?> = emptyList(),
    startMs: Long = 0,
    compact: Boolean = false,
    titleLine: @Composable (String) -> Unit,
) {
    val model = cx.model
    val (playback, request) = rememberPlayback(model, src, audio = true)
    val scope = rememberCoroutineScope()
    LaunchedEffect(request) { if (playback.opened != request) playback.stop() }
    // The position while it plays (4 Hz, Swift's periodic observer).
    LaunchedEffect(playback.player, playback.playing) {
        while (playback.playing) {
            playback.tick()
            delay(250)
        }
        playback.tick()
    }
    val muted = cx.themeColor("muted") ?: cx.ink.copy(alpha = 0.1f)
    val mutedFg = cx.themeColor("mutedForeground") ?: cx.ink.copy(alpha = 0.6f)
    val known = durationMs
    val length = playback.durationMs ?: known
    // #FEED-324: `startMs` is the clock until the first play opens.
    val position = if (playback.player == null && !playback.loading) startMs else playback.positionMs
    val progress = length?.takeIf { it > 0 }?.let { (position.toFloat() / it).coerceIn(0f, 1f) } ?: 0f
    val elapsed = DateModel.formatDuration(position.toDouble())
    run {
        Column(verticalArrangement = Arrangement.spacedBy(cx.spacing("xs").dp)) {
            if (title.isNotEmpty() && !compact) titleLine(title)
            Row(
                if (compact) {
                    Modifier.height(rowHeight.dp).background(muted, CircleShape).padding(start = 2.dp, end = 10.dp)
                } else {
                    Modifier.fillMaxWidth().height(rowHeight.dp).background(muted, CircleShape).padding(horizontal = 8.dp)
                },
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier
                        .size(28.dp)
                        .background(cx.ink, CircleShape)
                        .clickable(enabled = request != null && !playback.loading, role = Role.Button) {
                            if (playback.playing) playback.pause() else scope.launch { playback.play(model.mediaRequest(src) ?: request, police = model::mediaRequest, startMs = startMs) }
                        }
                        // The web's aria-label; compact hides the title line, so the control carries it.
                        .semantics { contentDescription = model.string(if (playback.playing) "pause" else "play") + if (compact && title.isNotEmpty()) " $title" else "" },
                    contentAlignment = Alignment.Center,
                ) {
                    val glyphInk = cx.themeColor("background") ?: Color.White
                    if (playback.loading) SpinnerView(14f, glyphInk) else GlyphView(if (playback.playing) Glyph.Pause else Glyph.Play, 14f, glyphInk)
                }
                if (!compact) Box(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .pointerInput(playback, known, cx.rtl) {
                            // Group D: x / width from the start edge (mirrored in RTL, like the bars).
                            val at = { x: Float -> DataViz.seekFraction((if (cx.rtl) size.width - x else x).toDouble(), size.width.toDouble()).toFloat() }
                            detectTapGestures { o -> playback.seek(at(o.x), known) }
                        }
                        .pointerInput(playback, known, cx.rtl) {
                            // Group D: a drag on the waveform (or the track) seeks too.
                            val at = { x: Float -> DataViz.seekFraction((if (cx.rtl) size.width - x else x).toDouble(), size.width.toDouble()).toFloat() }
                            detectHorizontalDragGestures { change, _ -> playback.seek(at(change.position.x), known) }
                        },
                    contentAlignment = Alignment.CenterStart,
                ) {
                    val unplayed = mutedFg.copy(alpha = mutedFg.alpha * 0.35f)
                    if (peaks.isNotEmpty()) {
                        // Group D (fixtures/data-viz.json): the `peaks` waveform, the played bars in the ink.
                        val rtl = cx.rtl
                        Canvas(Modifier.fillMaxWidth().height(DataViz.HEIGHT.dp)) {
                            val scale = density
                            val w = this.size.width / scale
                            for (bar in DataViz.waveformBars(w.toDouble(), peaks, progress.toDouble())) {
                                val x = if (rtl) w - bar.x.toFloat() - bar.width.toFloat() else bar.x.toFloat()
                                drawRoundRect(
                                    if (bar.played) cx.ink else unplayed,
                                    topLeft = Offset(x * scale, bar.y.toFloat() * scale),
                                    size = Size(bar.width.toFloat() * scale, bar.height.toFloat() * scale),
                                    cornerRadius = CornerRadius(bar.width.toFloat() * scale / 2f),
                                )
                            }
                        }
                    } else {
                        Box(Modifier.fillMaxWidth().height(4.dp).background(unplayed, CircleShape))
                        if (progress > 0f) Box(Modifier.fillMaxWidth(progress).height(4.dp).background(mutedFg, CircleShape))
                    }
                }
                // #FEED-323: a failed source reads `mediaFailed` (a press retries), never silence.
                val failed = playback.error != null
                val clockStyle = { color: Color -> cx.composeTextStyle(ts = ResolvedTextStyle(12f, 400, 16f, cx.textStyle.fontFamily), color = color) }
                val clock = @Composable {
                    ShapedText(
                        if (failed) model.string("mediaFailed") else "$elapsed / ${length?.let { DateModel.formatDuration(it.toDouble()) } ?: "0:00"}",
                        style = clockStyle(if (failed) cx.themeColor("destructive") ?: mutedFg else mutedFg),
                        maxLines = 1,
                    )
                }
                if (compact && !failed) {
                    // #FEED-324: the reserved clock (web `data-reserve`) keeps the capsule's width while the position ticks.
                    Box(contentAlignment = Alignment.CenterStart) {
                        ShapedText(audioClockReserve(durationMs), style = clockStyle(Color.Transparent), maxLines = 1)
                        clock()
                    }
                } else clock()
            }
        }
    }
}

/**
 * The `Skeleton` block (and a Skeleton row's `dot` / `bar`): the recipe
 * background the box paints (a muted fill when the recipe has none). The
 * pulse is the node's (`skeletonPulse`, NodeView): ONE slow opacity wave.
 */
@Composable
internal fun SkeletonLeaf(cx: LeafContext) {
    if (cx.style.background != null) return
    val fill = cx.themeColor("muted") ?: return
    val shape = if (cx.props["rounded"]?.bool == true) CircleShape else RoundedCornerShape(cx.style.radius.dp)
    Box(Modifier.fillMaxSize().background(fill, shape))
}

/** EXP-1259 (`catalog/layout.json`, feedback-states.json): the pending Button's delay and the placeholder's pulse. */
internal val FeedbackTiming = CatalogConstants

/** The pulse's ease-in-out (CSS `ease-in-out`, gpui's and SwiftUI's `easeInOut`). */
private val SKELETON_EASE = CubicBezierEasing(0.42f, 0f, 0.58f, 1f)

/**
 * The Skeleton pulse on a Skeleton LEAF's whole box (a Skeleton with `rows`
 * is a container whose dots and bars pulse each): `SKELETON_OPACITY_LOW` ↔
 * `HIGH` over `SKELETON_PULSE_MS`, ease-in-out; static at
 * `SKELETON_REDUCED_OPACITY` under reduced motion.
 */
@Composable
internal fun Modifier.skeletonPulse(on: Boolean, reduced: Boolean): Modifier {
    if (!on) return this
    if (reduced) return this.graphicsLayer { alpha = FeedbackTiming.SKELETON_REDUCED_OPACITY }
    val pulse = rememberInfiniteTransition(label = "skeleton")
    val alpha by pulse.animateFloat(
        initialValue = FeedbackTiming.SKELETON_OPACITY_LOW,
        targetValue = FeedbackTiming.SKELETON_OPACITY_HIGH,
        animationSpec = infiniteRepeatable(tween(FeedbackTiming.SKELETON_PULSE_MS / 2, easing = SKELETON_EASE), RepeatMode.Reverse),
        label = "skeleton-alpha",
    )
    return this.graphicsLayer { this.alpha = alpha }
}

/** `Ring`: the `Ring/track` circle + the `Ring/fill` arc from twelve o'clock (value / max, max 1), the label centred. */
@Composable
internal fun RingLeaf(cx: LeafContext) {
    val track = cx.part("Ring", "track")
    val stroke = track.px("borderWidth") ?: 2f
    val trackColor = track.color ?: cx.ink.copy(alpha = 0.15f)
    val label = cx.part("Ring", "label")
    val size = min(cx.size.width, cx.size.height)
    // Group D (fixtures/data-viz.json): `sweep` + `rings`, round caps, no fill at 0, mirrored in RTL.
    val arcs = DataViz.ringArcs(
        size.toDouble(), stroke.toDouble(), cx.props.num("value"), cx.props.str("tone"), cx.props.num("sweep"),
        cx.props.list("rings").mapNotNull { it.obj }.map { o -> DataViz.RingSpec(o["value"]?.number, o["max"]?.number, o["tone"]?.string) },
    )
    val fills = arcs.rings.map { ring -> cx.part("Ring", "fill", cx.ownerProps + ("tone" to JsonValue.Str(ring.tone))).color ?: cx.tone(ring.tone) ?: cx.ink }
    val rtl = cx.rtl
    LeafFrame {
        Canvas(Modifier.align(Alignment.Center).size(size.dp)) {
            val w = stroke.dp.toPx()
            val dir = if (rtl) -1f else 1f
            // Compose angles: degrees clockwise from 3 o'clock.
            val from = if (rtl) 180f - (arcs.start.toFloat() - 90f) else arcs.start.toFloat() - 90f
            arcs.rings.forEachIndexed { i, ring ->
                val r = ring.r.toFloat().dp.toPx()
                val topLeft = Offset(this.size.width / 2f - r, this.size.height / 2f - r)
                val box = Size(r * 2f, r * 2f)
                drawArc(trackColor, from, dir * arcs.sweep.toFloat(), false, topLeft, box, style = Stroke(width = w, cap = StrokeCap.Round))
                if (ring.fraction > 0) drawArc(fills[i], from, dir * arcs.sweep.toFloat() * ring.fraction.toFloat(), false, topLeft, box, style = Stroke(width = w, cap = StrokeCap.Round))
            }
        }
        val text = cx.props.str("label")
        if (text.isNotEmpty()) {
            ShapedText(
                text,
                modifier = Modifier.align(Alignment.Center).wrapContentSize(unbounded = true),
                style = cx.composeTextStyle(ts = ResolvedTextStyle(label.px("fontSize") ?: 12f, 400, label.px("lineHeight") ?: 16f, label.fontFamily), color = label.color ?: cx.ink),
                softWrap = false,
                maxLines = 1,
            )
        }
    }
}

/**
 * `TreeGuides` (round 3, `layout.json` `treeGuideColumn` / `treeGuideRadius`
 * / `treeGuideBridge`, the gpui painter): 14 dp columns, the 1 dp line of
 * column i with its LEFT edge at x = i·14 + 7. The elbow = a vertical from
 * the row's top − bridge into a 3 dp ROUNDED corner at the row's centre,
 * then a stub to the column's right edge (i·14 + 14); `tee` carries the
 * vertical on to the bottom; `passThrough` columns = full-height verticals
 * from top − bridge. The bridge overshoots the row's top (paint only) so the
 * line carries across a Section divider. Mirrored in RTL. Stroke width /
 * colour = the `TreeGuides/line` recipe.
 */
@Composable
internal fun TreeGuidesLeaf(cx: LeafContext) {
    val geometry = treeGuideGeometry(cx.props, cx.rtl)
    val line = cx.part("TreeGuides", "line")
    val color = line.color ?: line.style.background ?: cx.ink.copy(alpha = 0.25f)
    val lw = line.px("width") ?: 1f
    Canvas(Modifier.fillMaxSize()) {
        val d = density
        val width = size.width / d
        val h = size.height / d
        geometry.paint(width, h, lw) { op ->
            when (op) {
                is TreeGuideOp.Vertical -> drawRect(color, Offset(op.x * d, op.from * d), Size(lw * d, (op.to - op.from) * d))
                is TreeGuideOp.Elbow -> {
                    val path = Path().apply {
                        moveTo(op.x * d, (op.mid - op.radius) * d)
                        quadraticTo(op.x * d, op.mid * d, (op.x + op.dir * op.radius) * d, op.mid * d)
                        lineTo(op.stubEnd * d, op.mid * d)
                    }
                    drawPath(path, color, style = Stroke(width = lw * d))
                }
            }
        }
    }
}

/** One drawing step of the tree guides (dp, the leaf's own coordinates). */
internal sealed interface TreeGuideOp {
    /** A `lw`-wide vertical whose LEFT edge is at `x`, from `from` to `to`. */
    data class Vertical(val x: Float, val from: Float, val to: Float) : TreeGuideOp

    /** The rounded corner + stub: down the line's centre `x` into a quarter turn at `mid`, then across to `stubEnd`. */
    data class Elbow(val x: Float, val mid: Float, val radius: Float, val dir: Float, val stubEnd: Float) : TreeGuideOp
}

/** The tree guides' props, laid out by [paint] (pure: the geometry test reads it without a canvas). */
internal class TreeGuideGeometry(val depth: Int, val elbowAt: Int, val tee: Boolean, val pass: List<Int>, val rtl: Boolean) {
    fun paint(width: Float, height: Float, lw: Float, draw: (TreeGuideOp) -> Unit) {
        val col = TREE_GUIDE_COLUMN
        val radius = TREE_GUIDE_RADIUS
        val top = -TREE_GUIDE_BRIDGE
        val mid = height / 2f
        // The physical x of a span starting at gutter offset `x`.
        fun at(x: Float, span: Float) = if (rtl) width - x - span else x
        fun vertical(x: Float, from: Float, to: Float) {
            if (to > from) draw(TreeGuideOp.Vertical(at(x, lw), from, to))
        }
        for (i in 0 until depth) {
            val x = i * col + col / 2f
            if (pass.contains(i)) vertical(x, top, height)
            if (i == elbowAt) {
                vertical(x, top, if (tee) height else mid - radius)
                draw(TreeGuideOp.Elbow(at(x, lw) + lw / 2f, mid, radius, if (rtl) -1f else 1f, at((i + 1) * col, 0f)))
            }
        }
    }
}

internal fun treeGuideGeometry(props: Props, rtl: Boolean): TreeGuideGeometry {
    val depth = max(props.num("depth") ?: 0.0, 0.0).toInt()
    return TreeGuideGeometry(
        depth = depth,
        // The core fills `elbowAt`; a row it never saw (a lone root, a template item) draws no elbow.
        elbowAt = props.num("elbowAt")?.toInt() ?: -1,
        tee = props["tee"]?.bool == true,
        pass = props.list("passThrough").mapNotNull { it.number?.toInt() },
        rtl = rtl,
    )
}

/** The Carousel dot strip (`Carousel/indicator`), centred on the core's leaf (overflowing it); a dot tap pages. */
@Composable
internal fun CarouselIndicatorLeaf(cx: LeafContext) {
    val count = max(cx.props.num("count") ?: 0.0, 0.0).toInt()
    val page = (cx.props.num("page") ?: 0.0).roundToInt()
    val dot = cx.part("Carousel", "indicator")
    // The current dot = the recipe's `selected` state (neutral: primary), the
    // rest its base (neutral: border), like the gpui painter.
    val current = cx.part("Carousel", "indicator", states = listOf("selected"))
    // #EXP-2293: a dot is `height` tall and `width` wide (the selected one
    // may be a capsule), rounded to a pill.
    val size = dot.height ?: dot.width ?: 8f
    val width = max(dot.width ?: size, size)
    val currentWidth = max(current.width ?: width, size)
    val gap = cx.spacing("xs")
    val base = dot.style.background ?: cx.ink.copy(alpha = cx.ink.alpha * 0.35f)
    val currentFill = current.style.background ?: cx.ink
    val model = cx.model
    val index = cx.index
    LeafFrame {
        Row(Modifier.align(Alignment.Center).wrapContentSize(unbounded = true), horizontalArrangement = Arrangement.spacedBy(gap.dp)) {
            for (i in 0 until count) {
                Box(
                    Modifier
                        .size(width = (if (i == page) currentWidth else width).dp, height = size.dp)
                        .background(if (i == page) currentFill else base, CircleShape)
                        .clickable(role = Role.Tab) { model.carouselPage(index, i) }
                        .semantics {
                            contentDescription = cx.string("pageOf", mapOf("page" to i + 1, "total" to count))
                            selected = i == page
                        },
                )
            }
        }
    }
}

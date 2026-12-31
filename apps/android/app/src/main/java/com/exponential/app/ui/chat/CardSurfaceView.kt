package com.exponential.app.ui.chat

import com.exponential.app.ui.theme.AppSurface
import com.exponential.app.ui.theme.AppSurfaceMode
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import at.exponential.ui.host.HostPlugin
import at.exponential.ui.host.ImageTarget
import at.exponential.ui.primitives.ImageSource
import com.exponential.app.domain.ImageActions
import com.exponential.app.ui.components.ImageActionsMenu
import com.exponential.app.ui.components.ImageBytes
import at.exponential.ui.host.SurfaceActionEvent
import at.exponential.ui.host.TextLinkSegment
import at.exponential.ui.host.MediaOptions
import at.exponential.ui.host.MediaRule
import at.exponential.ui.host.UrlPolicy
import at.exponential.ui.json.JsonValue
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.theme.ThemeHandle
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.images.resolveAccountForUrl
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.ChatExpress
import com.exponential.app.domain.PlanCard
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.domain.expandTeamLink
import com.exponential.app.ui.markdown.openCardHref
import com.exponential.app.ui.markdown.rememberAppLinkHandler
import com.exponential.app.ui.markdown.rememberChatIssueTextLinks
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/**
 * EXP-1280: the plan / question card's inline surface — an agent-authored
 * Exponential UI CORE surface, painted by the real renderer (`:ui-compose`,
 * the UniFFI core). The card host: NO transport (actions and input edits go
 * nowhere), `set` the only function (the core's built-in; host functions
 * are never registered), links = in-app and https through THE opener
 * (#EXP-1674, plan-card.json), media = `/api/attachments/…` against the app's
 * instance WITH the account's bearer + https (its own host opted in past
 * VAPP-107's private-host rule, [cardAllowPrivate]). When the person answers, the
 * card reads [CardSurfaceHandle.snapshot]: the surface's data model, the
 * answer's `surfaceData`.
 */
class CardSurfaceHandle {
    /** Observable (#NEW-146: the elicitation card re-reads [snapshot] per pass). */
    internal var model: SurfaceModel? by androidx.compose.runtime.mutableStateOf<SurfaceModel?>(null)

    /** The surface's data model now (null = no surface / it failed). */
    fun snapshot(): JsonObject? = model?.let { m ->
        runCatching { Json.parseToJsonElement(m.data.json) as? JsonObject }.getOrNull()
    }
}

@EntryPoint
@InstallIn(SingletonComponent::class)
interface CardSurfaceEntryPoint {
    fun authRepository(): AuthRepository
}

/**
 * VAPP-107: private, loopback and link-local hosts are denied by default; a
 * self-hosted LAN instance (or the localhost dev stack) opts EXACTLY its own
 * API host back in, never the whole LAN (no `*`, no suffix). A public origin
 * needs nothing, and listing it changes nothing. Null = no origin.
 */
internal fun cardAllowPrivate(origin: String?): List<String>? = origin
    ?.let { runCatching { java.net.URI(it.trim()).host }.getOrNull() }
    ?.removePrefix("[")?.removeSuffix("]")
    ?.takeIf { it.isNotEmpty() }
    ?.let { listOf(it.lowercase()) }

/** The card host plugin (see [CardSurfaceHandle]). Session 58cb32df: a
 *  [SurfaceCard] passes [onAction] (a press's event name + context) so a
 *  `reply` reaches the chat; a plan / question card passes none. */
internal class CardSurfaceHost(
    base: String?,
    /** #FEED-323: the instance account's Bearer, read LATE (at each media
     *  request, like the image loader's InstanceUrlInterceptor): a host built
     *  before the accounts load, or before a sign-in rotates the session
     *  token, must not freeze a missing or stale token into the media rule
     *  (an AudioPlayer / Video of an `/api/attachments` src then got a 401
     *  and stayed silent while the card's images, loaded through the
     *  interceptor, still worked). */
    private val token: () -> String?,
    private val onActionEvent: ((name: String, context: JsonObject?, userMessage: String?) -> Unit)? = null,
    private val onOpenUrl: (String) -> Unit = {},
    private val onTextLinks: (String) -> List<TextLinkSegment>? = { null },
    private val linkBase: () -> String? = { null },
) : HostPlugin {
    private val origin = base?.trimEnd('/')

    private val ownHost: List<String>? = cardAllowPrivate(origin)

    override val mediaOptions: MediaOptions
        get() = MediaOptions(
            baseUrl = origin,
            rules = token()?.takeIf { origin != null }?.let { t ->
                listOf(MediaRule("$origin/api/attachments/", mapOf("Authorization" to "Bearer $t")))
            } ?: emptyList(),
            // https, plus the instance's own scheme (a local http dev stack).
            schemes = listOfNotNull("https", origin?.substringBefore("://")?.takeIf { it == "http" }),
            allowPrivate = ownHost,
        )

    // #EXP-1674: https, plus the instance's own scheme (a local http dev stack);
    // `~/x` = the card's team, read late (the slug lands after the first frame).
    override val urlPolicy: UrlPolicy
        get() = UrlPolicy(
            schemes = listOfNotNull("https", origin?.substringBefore("://")?.takeIf { it == "http" }),
            baseUrl = origin,
            allowPrivate = ownHost,
            linkBase = linkBase(),
        )

    override fun openUrl(url: String) = onOpenUrl(url)

    // #EXP-1948 (image-actions.json `imageSource`): another website's picture
    // is a link, never fetched; Copy image + Share on a rendered one.
    override fun imageSource(src: String, alt: String): ImageSource = ImageActions.imageSource(src, alt, origin.orEmpty())

    override val hasImageMenu: Boolean get() = true

    @Composable
    override fun ImageMenu(target: ImageTarget, expanded: Boolean, onDismiss: () -> Unit) {
        ImageActionsMenu(expanded = expanded, onDismiss = onDismiss, bytes = remember(target) { ImageBytes { target.bytes() } })
    }

    override fun textLinks(text: String): List<TextLinkSegment>? = onTextLinks(text)

    override fun onAction(event: SurfaceActionEvent) {
        val forward = onActionEvent ?: return
        val context = runCatching { Json.parseToJsonElement(event.context.json) as? JsonObject }.getOrNull()
        forward(event.name, context, event.userMessage)
    }
}

private fun cardHost(
    context: Context,
    onAction: ((name: String, context: JsonObject?, userMessage: String?) -> Unit)? = null,
    onOpenUrl: (String) -> Unit = {},
    onTextLinks: (String) -> List<TextLinkSegment>? = { null },
    linkBase: () -> String? = { null },
): HostPlugin {
    val auth = runCatching {
        EntryPointAccessors.fromApplication(context.applicationContext, CardSurfaceEntryPoint::class.java).authRepository()
    }.getOrNull()
    val base = auth?.instanceUrl?.value
    val token = { auth?.let { a -> base?.let { resolveAccountForUrl(a.accounts.value, a.defaultAccountId.value, it)?.token } } }
    return CardSurfaceHost(base, token, onAction, onOpenUrl, onTextLinks, linkBase)
}

/**
 * The [SurfaceModel] of a card's [surface] (the core catalog, the card host);
 * null when the core refuses it. [onAction] (session 58cb32df) receives every
 * action event the surface raises.
 */
@Composable
internal fun rememberCardSurfaceModel(
    surface: CardSurface,
    /** #EXP-2329: the options the model STARTS with (theme, mode, settings);
     *  the themed render switches them in place afterwards ([ThemedSurface]). */
    options: SurfaceOptions = SurfaceOptions(mode = AppSurfaceMode),
    onAction: ((name: String, context: JsonObject?, userMessage: String?) -> Unit)? = null,
): SurfaceModel? {
    val host = rememberCardHostFactory(onAction)
    return remember(surface) {
        runCatching {
            SurfaceModel(
                id = "card-${surface.root.hashCode()}",
                options = options,
                host = host(),
            ) { error("set by ExponentialSurface") }.also { m ->
                m.setNested(surface.root.toString())
                surface.data?.forEach { (key, value) ->
                    m.setData("/" + key.replace("~", "~0").replace("/", "~1"), JsonValue.parse(value.toString()))
                }
            }
        }.getOrNull()
    }
}

/**
 * THE card host (links, media, image menu, [onAction]) as a factory: every
 * surface the card host paints (a plan / question card, a show card, an
 * Express block's surfaces) takes the same policy. Read late: neither the
 * links nor the callback rebuild a model.
 */
@Composable
internal fun rememberCardHostFactory(
    onAction: ((name: String, context: JsonObject?, userMessage: String?) -> Unit)?,
): () -> HostPlugin {
    val context = LocalContext.current
    val latest = androidx.compose.runtime.rememberUpdatedState(onAction)
    val forward: ((String, JsonObject?, String?) -> Unit)? =
        if (onAction == null) null else { name, ctx, user -> latest.value?.invoke(name, ctx, user) }
    // #EXP-1674: the session or chat screen's handler knows the card's team;
    // anywhere else, the active team. Read late: neither rebuilds the model.
    // #EXP-2079: the handler's chat teams (an issue links in ITS team).
    val ownLinks = rememberAppLinkHandler()
    val links = LocalAppLinks.current ?: ownLinks
    val latestLinks = androidx.compose.runtime.rememberUpdatedState(links)
    val latestTextLinks = androidx.compose.runtime.rememberUpdatedState(rememberChatIssueTextLinks(links?.teamIds.orEmpty()))
    return {
        cardHost(
            context,
            forward,
            onOpenUrl = { url -> latestLinks.value?.openCardHref(url) },
            onTextLinks = { text -> latestTextLinks.value(text) },
            linkBase = { expandTeamLink("~/", latestLinks.value?.team) },
        )
    }
}

/**
 * The surface (full card width, `plan-card-surface`, no frame: #EXP-2440) under
 * the [PlanCard.Copy.SURFACE] label. A surface the core refuses paints the
 * label over an empty frame; one that is not A2UI 1.0 shows THE inline
 * marker instead (plan-card.json `surfaceReadableCases`).
 * [inert] = an answered card: taps never reach the surface.
 */
@Composable
fun CardSurfaceView(
    surface: CardSurface,
    handle: CardSurfaceHandle,
    inert: Boolean,
    modifier: Modifier = Modifier,
    /** #NEW-146 (elicitation-card.json): the elicitation card's surface has
     *  no `Preview` caption. */
    caption: Boolean = true,
) {
    if (!surface.readable) {
        FeedMarkerRow(
            ChatExpress.Copy.BLOCK_FAILED,
            modifier = modifier,
            hairline = DesignTokens.Palette.Border.let { it.copy(alpha = it.alpha * 0.6f) },
        )
        return
    }
    // #EXP-2331: the card's pinned design system (THE skeleton while it loads).
    val pinned = rememberCardTheme(surface.designSystem)
    val captionText = PlanCard.surfaceCaption(surface.designSystem)
    if (pinned is CardThemes.Load.Loading) {
        Column(
            modifier = modifier.fillMaxWidth().testTag(PlanCard.TestIds.SURFACE),
            verticalArrangement = Arrangement.spacedBy(PlanCard.Look.SURFACE_LABEL_GAP.dp),
        ) {
            if (caption) SurfaceCaption(captionText)
            SkeletonRows(rows = 1, rowHeight = 96.dp, dot = false)
        }
        return
    }
    val ready = pinned as? CardThemes.Load.Ready
    val theme = remember(ready?.themeJson) { ready?.themeJson?.let { ThemeHandle.loadOrDefault(it) } }
    val options = remember(theme, ready?.density) {
        if (theme == null) SurfaceOptions(mode = AppSurfaceMode) else SurfaceOptions(theme = theme, mode = AppSurfaceMode, settings = SurfaceSettings(density = ready?.density ?: "default"))
    }
    val model = rememberCardSurfaceModel(surface, options = options)
    if (handle.model !== model) handle.model = model
    // plan-card.json `card` (web `PlanCardSurface`): the "Preview" label
    // ABOVE the surface, `surfaceLabelGap` apart; #EXP-2440 (one card
    // level): the surface sits IN its card, no frame of its own.
    Column(
        modifier = modifier.fillMaxWidth().testTag(PlanCard.TestIds.SURFACE),
        verticalArrangement = Arrangement.spacedBy(PlanCard.Look.SURFACE_LABEL_GAP.dp),
    ) {
        if (caption) SurfaceCaption(captionText)
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .then(if (inert) Modifier.blockTouches() else Modifier),
        ) {
            if (model != null) AppSurface(model)
        }
    }
}

/** The `copy.surface` caption (#EXP-2331: `surfaceCaption`) above a card surface. */
@Composable
private fun SurfaceCaption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Medium),
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
    )
}

/** Swallows every pointer event before the surface sees it. */
internal fun Modifier.blockTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
        }
    }
}

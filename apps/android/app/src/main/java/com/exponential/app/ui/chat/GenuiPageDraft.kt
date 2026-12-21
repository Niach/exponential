package com.exponential.app.ui.chat

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import at.exponential.ui.theme.Mode
import com.exponential.app.data.api.DesignSystemsApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.ChatExpress
import com.exponential.app.domain.DesignSystemPages
import com.exponential.app.domain.PlanCard
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import java.util.concurrent.ConcurrentHashMap
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.serialization.json.JsonObject

/**
 * #EXP-2331 (decision-card.json GENUI STEP, plan-card.json GENUI PAGES): a
 * genui page's DRAFT in the decision card (web `GenuiPageDraft`): the
 * plan-card surface frame under its `genuiLabel` caption, painting the
 * page's surface READ-ONLY through [ThemedSurface] with the stamped theme of
 * the version the page was pinned to (`designSystems.get {id, version}` on
 * demand, cached per id + version: a version is immutable), a skeleton
 * while it loads, the default theme on a null pin or a failed fetch. An
 * unreadable surface (not A2UI `1.0`) = THE inline marker.
 */
@Composable
fun GenuiPageDraft(surface: CardSurface, pin: PlanCard.GenuiPin?, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier.fillMaxWidth().testTag(PlanCard.TestIds.GENUI),
        verticalArrangement = Arrangement.spacedBy(PlanCard.Look.SURFACE_LABEL_GAP.dp),
    ) {
        Text(
            PlanCard.genuiLabel(pin),
            style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Medium),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        if (!surface.readable) {
            FeedMarkerRow(
                ChatExpress.Copy.BLOCK_FAILED,
                hairline = DesignTokens.Palette.Border.let { it.copy(alpha = it.alpha * 0.6f) },
            )
            return@Column
        }
        val pinned = rememberPinnedTheme(pin)
        val shape = RoundedCornerShape(PlanCard.Look.SURFACE_RADIUS.dp)
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(GlassTokens.RowFill, shape)
                .border(PlanCard.Look.PICTURE_STROKE.dp, GlassTokens.StrokeCard, shape)
                .padding(PlanCard.Look.SURFACE_PADDING.dp),
        ) {
            when (val theme = pinned) {
                null -> SkeletonRows(rows = 2, dot = false)
                // The app's mode: dark is forced ×4.
                else -> ThemedSurface(surface, theme.themeJson, Mode.Dark, theme.density)
            }
        }
    }
}

/** A pin's stamped theme ([themeJson] null = the default theme). */
internal data class PinnedTheme(val themeJson: String?, val density: String)

private val DEFAULT_THEME = PinnedTheme(null, "default")

/** Loaded versions by `id:version` (immutable: never refetched). */
private val pinnedThemes = ConcurrentHashMap<String, PinnedTheme>()

@EntryPoint
@InstallIn(SingletonComponent::class)
interface GenuiPageEntryPoint {
    fun designSystemsApi(): DesignSystemsApi
    fun authRepository(): AuthRepository
}

/** null while the pinned version loads; a null pin or a failed fetch =
 *  [DEFAULT_THEME] (a failure is not cached: the next draw retries). */
@Composable
private fun rememberPinnedTheme(pin: PlanCard.GenuiPin?): PinnedTheme? {
    val context = LocalContext.current
    val key = pin?.let { "${it.id}:${it.version}" }
    val loaded by produceState(key?.let { pinnedThemes[it] } ?: DEFAULT_THEME.takeIf { key == null }, key) {
        if (key == null || pin == null) {
            value = DEFAULT_THEME
            return@produceState
        }
        pinnedThemes[key]?.let {
            value = it
            return@produceState
        }
        value = null
        value = loadPinnedTheme(context, pin)?.also { pinnedThemes[key] = it } ?: DEFAULT_THEME
    }
    return loaded
}

private suspend fun loadPinnedTheme(context: Context, pin: PlanCard.GenuiPin): PinnedTheme? = try {
    val points = EntryPointAccessors.fromApplication(context.applicationContext, GenuiPageEntryPoint::class.java)
    val accountId = points.authRepository().activeAccountId.value
    if (accountId == null) {
        null
    } else {
        val document: JsonObject = points.designSystemsApi().get(accountId, pin.id, pin.version).document
        PinnedTheme(
            DesignSystemPages.stampTheme(document, pin.id, pin.name.orEmpty(), pin.version).toString(),
            DesignSystemPages.density(document),
        )
    }
} catch (cancel: CancellationException) {
    throw cancel
} catch (_: Throwable) {
    null
}

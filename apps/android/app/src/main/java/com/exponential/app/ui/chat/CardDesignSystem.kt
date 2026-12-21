package com.exponential.app.ui.chat

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.platform.LocalContext
import com.exponential.app.data.api.DesignSystemsApi
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.PlanCard
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import kotlinx.serialization.json.JsonPrimitive

@EntryPoint
@InstallIn(SingletonComponent::class)
interface CardDesignSystemEntryPoint {
    fun authRepository(): AuthRepository
    fun designSystemsApi(): DesignSystemsApi
}

/**
 * #EXP-2331 (plan-card.json `designSystem`): a plan or question card's
 * surfaces paint with the design system version the card was pinned to: its
 * STAMPED theme + the document's density (`designSystems.get`), read once per
 * version and kept for the app's life (a published version never changes).
 * While it loads the surface shows THE skeleton; a failed read paints the
 * default theme.
 */
internal object CardThemes {
    sealed interface Load {
        data object Loading : Load
        data class Ready(val themeJson: String, val density: String) : Load
        data object Failed : Load
    }

    val loads = mutableStateMapOf<String, Load>()
}

/** The pin's theme: null = the default theme (no pin), else its [CardThemes.Load]. */
@Composable
internal fun rememberCardTheme(pin: PlanCard.CardDesignSystem?): CardThemes.Load? {
    if (pin == null) return null
    val key = "${pin.id}:${pin.version}"
    val context = LocalContext.current
    LaunchedEffect(key) {
        if (CardThemes.loads[key] != null) return@LaunchedEffect
        CardThemes.loads[key] = CardThemes.Load.Loading
        val entry = runCatching {
            EntryPointAccessors.fromApplication(context.applicationContext, CardDesignSystemEntryPoint::class.java)
        }.getOrNull()
        val account = entry?.authRepository()?.defaultAccountId?.value
        CardThemes.loads[key] = if (entry == null || account == null) {
            CardThemes.Load.Failed
        } else {
            runCatching {
                val read = entry.designSystemsApi().get(account, pin.id, pin.version)
                val density = (read.document["density"] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: "default"
                CardThemes.Load.Ready(read.theme.toString(), density)
            }.getOrElse { CardThemes.Load.Failed }
        }
    }
    return CardThemes.loads[key] ?: CardThemes.Load.Loading
}

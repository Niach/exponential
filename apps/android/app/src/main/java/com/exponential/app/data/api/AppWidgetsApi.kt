package com.exponential.app.data.api

import com.exponential.app.domain.HomeWidgets
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable

/** One widget of one app (`apps.widgets`, #VAPP-358). */
@Serializable
data class AppWidgetRef(val appId: String, val name: String)

/** A widget the member can place. */
@Serializable
data class AppWidgetOffer(
    val appId: String,
    val name: String,
    val appName: String,
    val teamId: String,
    val teamName: String,
    val title: String,
    val icon: String? = null,
    val color: String? = null,
)

/** A placed widget as the server answers it: the card and what a tap opens. */
@Serializable
data class AppWidgetAnswer(
    val appId: String,
    val name: String,
    val appName: String,
    val teamId: String,
    val screen: String? = null,
    val params: Map<String, String> = emptyMap(),
    val card: HomeWidgets.AppCard,
)

@Serializable
private object AppWidgetsEmptyInput

@Serializable
private data class AppWidgetsOffers(val widgets: List<AppWidgetOffer>)

@Serializable
private data class AppWidgetsReadInput(val widgets: List<AppWidgetRef>)

@Serializable
private data class AppWidgetsAnswers(val widgets: List<AppWidgetAnswer?>)

@Serializable
private data class AppWidgetRunInput(
    val appId: String,
    val name: String,
    val action: Int,
    val title: String,
    val writeId: String,
    val value: String? = null,
)

@Serializable
private data class AppWidgetRunAnswer(val widget: AppWidgetAnswer)

/** Mirrors `apps.widgets` in apps/web/src/lib/trpc/apps.ts. */
@Singleton
class AppWidgetsApi @Inject constructor(private val trpc: TrpcClient) {
    suspend fun list(accountId: String): List<AppWidgetOffer> =
        trpc.query(accountId, "apps.widgets.list", AppWidgetsEmptyInput, AppWidgetsEmptyInput.serializer(), AppWidgetsOffers.serializer()).widgets

    /** Index for index; null = gone. At most [READ_MAX]. */
    suspend fun read(accountId: String, refs: List<AppWidgetRef>): List<AppWidgetAnswer?> =
        trpc.query(accountId, "apps.widgets.read", AppWidgetsReadInput(refs), AppWidgetsReadInput.serializer(), AppWidgetsAnswers.serializer()).widgets

    /** One tap; [writeId] is the tap's own uuid, so its retry writes nothing twice. */
    suspend fun run(accountId: String, ref: AppWidgetRef, action: Int, title: String, writeId: String, value: String?): AppWidgetAnswer =
        trpc.mutation(
            accountId,
            "apps.widgets.run",
            AppWidgetRunInput(ref.appId, ref.name, action, title, writeId, value),
            AppWidgetRunInput.serializer(),
            AppWidgetRunAnswer.serializer(),
        ).widget

    companion object {
        const val READ_MAX = 20
    }
}

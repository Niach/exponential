package com.exponential.app.data.api

import com.exponential.app.domain.WeeklyUsage
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable

@Serializable
private data class WeeklyUsageInput(val sessionId: String)

// #EXP-2370: the Exponential AI account's weekly figures for a session's
// composer (apps/web/src/lib/trpc/billing.ts `weeklyUsage`). Null = nothing to
// draw (no plan, the stub off).
@Singleton
class BillingApi @Inject constructor(private val trpc: TrpcClient) {

    suspend fun weeklyUsage(accountId: String, sessionId: String): WeeklyUsage.Feed? = trpc.query(
        accountId,
        path = "billing.weeklyUsage",
        input = WeeklyUsageInput(sessionId),
        inputSerializer = WeeklyUsageInput.serializer(),
        outputSerializer = WeeklyUsage.Feed.serializer().nullable,
    )
}

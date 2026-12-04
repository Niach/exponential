package com.exponential.app.ui.components

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.exponential.app.data.api.CloudApi
import com.exponential.app.data.api.CloudStatus
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.CloudBusyCount
import com.exponential.app.data.db.CloudDeviceEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.CloudDevice
import com.exponential.app.domain.WireTimestamps
import java.time.Instant
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.flow.combine

/**
 * #EXP-2369 (fixtures/cloud-device.json): what the cloud pieces read, from the
 * synced rows. A devices row IS a cloud device when a cloud_devices row names
 * it (`device_row_id`); `mine` = the signed-in person's row that is not deleted.
 */
data class CloudDeviceSnapshot(
    val accountId: String? = null,
    /** The person's own row (the one the gear menu's actions target). */
    val mineId: String? = null,
    val mine: CloudDevice.View? = null,
    /** Every synced cloud device's view by its devices row id. */
    val views: Map<String, CloudDevice.View> = emptyMap(),
) {
    companion object {
        /** The rows → the views ([busy] = busy sessions per `device_row_id`). */
        fun of(
            accountId: String?,
            userId: String?,
            rows: List<CloudDeviceEntity>,
            busy: List<CloudBusyCount>,
            now: Instant = Instant.now(),
        ): CloudDeviceSnapshot {
            val counts = busy.associate { it.deviceRowId to it.busy }
            val live = rows.filter { it.state != "deleted" }
            val own = live.firstOrNull { !userId.isNullOrEmpty() && it.userId == userId }
            fun viewOf(row: CloudDeviceEntity) = cloudDeviceView(row, row.deviceRowId?.let { counts[it] } ?: 0, now)
            return CloudDeviceSnapshot(
                accountId = accountId,
                mineId = own?.id,
                mine = own?.let(::viewOf),
                views = live.mapNotNull { row -> row.deviceRowId?.let { it to viewOf(row) } }.toMap(),
            )
        }
    }
}

/** One row's view: the row's columns, `periodEnd(period_start)` and the busy count. */
fun cloudDeviceView(row: CloudDeviceEntity, busySessions: Int, now: Instant = Instant.now()): CloudDevice.View {
    // Electric writes `yyyy-MM-dd HH:mm:ss+00`; the domain reads ISO.
    val start = WireTimestamps.parseEpochMs(row.periodStart)?.let(Instant::ofEpochMilli) ?: now
    return CloudDevice.View(
        tier = row.tier,
        state = row.state,
        queued = row.queued,
        step = row.step,
        activeSeconds = row.activeSeconds.toLong(),
        diskBytes = row.diskBytes,
        busySessions = busySessions,
        periodEnd = CloudDevice.periodEnd(start.toString()),
    )
}

/** THE live seam: Room rows (reactive, snapshot state) + `cloud.status` + `cloud.*`. */
@Singleton
class LiveCloudDeviceSource @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val api: CloudApi,
) : CloudDeviceSource {
    private var snapshot by mutableStateOf(CloudDeviceSnapshot())

    /** The last `cloud.status` and the account it answered for. */
    private var status by mutableStateOf<Pair<String, CloudStatus>?>(null)

    private val plan: CloudStatus?
        get() = status?.takeIf { it.first == auth.activeAccountId.value }?.second

    override val enabled: Boolean
        get() = plan?.entitlement != null || snapshot.mine != null

    override val entitlementTier: String?
        get() = plan?.entitlement?.tier?.takeIf { it in CloudDevice.TIERS }

    override fun mine(): CloudDevice.View? = snapshot.mine

    override fun view(deviceRowId: String): CloudDevice.View? = snapshot.views[deviceRowId]

    /** Mirrors the active account's rows while the app UI lives (the root's LaunchedEffect). */
    suspend fun run() {
        val dbFlow = accountDatabaseFlow(auth, holder)
        combine(
            auth.activeAccountId,
            auth.userId,
            dbFlow.scopedQuery(emptyList<CloudDeviceEntity>()) { it.cloudDeviceDao().observeAll() },
            dbFlow.scopedQuery(emptyList<CloudBusyCount>()) { it.cloudDeviceDao().observeBusySessions() },
        ) { accountId, userId, rows, busy -> CloudDeviceSnapshot.of(accountId, userId, rows, busy) }
            .collect { snapshot = it }
    }

    override suspend fun refresh() {
        val accountId = auth.activeAccountId.value ?: return
        try {
            status = accountId to api.status(accountId)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // Offline or refused: keep the last answer (the rows still decide).
        }
    }

    override suspend fun act(action: String, tier: String?): Result<Unit> {
        val accountId = auth.activeAccountId.value
            ?: return Result.failure(IllegalStateException(CloudDevice.Copy.TITLE))
        return try {
            when (action) {
                // The tier is the plan's (the server decides it).
                "create" -> api.create(accountId)
                in CloudApi.ROW_ACTIONS -> api.act(
                    accountId,
                    action,
                    snapshot.mineId ?: return Result.failure(TrpcException(CloudDevice.REFUSALS.getValue("notFound").copy)),
                )
                // upgrade / ownAccount never come here (the limit Alert opens the
                // pricing page / the device's sign-in itself).
                else -> return Result.failure(UnsupportedOperationException(CloudDevice.Copy.TITLE))
            }
            if (action == "create") refresh()
            Result.success(Unit)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
    }
}

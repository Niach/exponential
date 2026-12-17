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
import com.exponential.app.data.db.CloudStarterRow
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
    /** #EXP-2372: set while the person's own card offers the first prompt. */
    val starter: CloudStarter? = null,
) {
    companion object {
        /** The rows → the views ([busy] = busy sessions per `device_row_id`). */
        fun of(
            accountId: String?,
            userId: String?,
            rows: List<CloudDeviceEntity>,
            busy: List<CloudBusyCount>,
            now: Instant = Instant.now(),
            starters: List<CloudStarterRow> = emptyList(),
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
                starter = own?.let { cloudStarter(it, starters) },
            )
        }
    }
}

/**
 * #EXP-2372 (`firstPrompt`): the own row's starter repository while no
 * session (ended ones count) ran on its machine; null = no first prompt.
 * The remote = `starterRemote(team slug)` (the synced repositories row
 * carries no remote url).
 */
fun cloudStarter(row: CloudDeviceEntity, starters: List<CloudStarterRow>): CloudStarter? {
    val found = starters.firstOrNull { it.cloudId == row.id && it.repositoryId == row.starterRepositoryId } ?: return null
    val machine = found.machineId ?: return null
    if (!CloudDevice.firstPrompt(row.starterRepositoryId, found.sessions)) return null
    return CloudStarter(found.repositoryId, found.teamId, CloudDevice.starterRemote(found.teamSlug.orEmpty()), machine)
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

/**
 * #EXP-2782 (no active account): every signed-in server's snapshot as one,
 * [parts] in the servers' order (the default first): the views united (row
 * ids are uuids), the person's own cloud device = the first server that has
 * one (its [CloudDeviceSnapshot.accountId] is where its actions run).
 */
fun mergeCloudSnapshots(parts: List<CloudDeviceSnapshot>): CloudDeviceSnapshot {
    val own = parts.firstOrNull { it.mine != null }
    return CloudDeviceSnapshot(
        accountId = own?.accountId ?: parts.firstOrNull()?.accountId,
        mineId = own?.mineId,
        mine = own?.mine,
        views = parts.fold(emptyMap()) { acc, part -> acc + part.views },
        starter = own?.starter,
    )
}

/**
 * The server a cloud action runs on: the one holding the person's own cloud
 * device, else the first whose `cloud.status` grants a plan, else the first
 * signed-in one. [statuses] by account, [accounts] in the servers' order.
 */
fun cloudAccount(snapshot: CloudDeviceSnapshot, statuses: Map<String, CloudStatus>, accounts: List<String>): String? =
    snapshot.mineId?.let { snapshot.accountId }
        ?: accounts.firstOrNull { statuses[it]?.entitlement != null }
        ?: accounts.firstOrNull()

/** THE live seam: Room rows (reactive, snapshot state) + `cloud.status` + `cloud.*`. */
@Singleton
class LiveCloudDeviceSource @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val api: CloudApi,
) : CloudDeviceSource {
    private var snapshot by mutableStateOf(CloudDeviceSnapshot())

    /** The signed-in servers, the default first. */
    private var accounts by mutableStateOf<List<String>>(emptyList())

    /** The last `cloud.status` of each server. */
    private var statuses by mutableStateOf<Map<String, CloudStatus>>(emptyMap())

    /** The server the cloud pieces act on ([cloudAccount]). */
    private val account: String?
        get() = cloudAccount(snapshot, statuses, accounts)

    private val plan: CloudStatus?
        get() = account?.let { statuses[it] }

    override val enabled: Boolean
        get() = plan?.entitlement != null || snapshot.mine != null

    override val entitlementTier: String?
        get() = plan?.entitlement?.tier?.takeIf { it in CloudDevice.TIERS }

    override fun mine(): CloudDevice.View? = snapshot.mine

    override fun view(deviceRowId: String): CloudDevice.View? = snapshot.views[deviceRowId]

    override fun starter(): CloudStarter? = snapshot.starter

    /** Mirrors every signed-in server's rows while the app UI lives (the root's LaunchedEffect). */
    suspend fun run() {
        val ids = com.exponential.app.ui.session.signedInDefaultFirst(auth)
        com.exponential.app.ui.session.perAccount(ids) { id ->
            val dbFlow = accountDatabaseFlow(kotlinx.coroutines.flow.flowOf(id), holder)
            combine(
                com.exponential.app.ui.session.accountUserId(auth, id),
                dbFlow.scopedQuery(emptyList<CloudDeviceEntity>()) { it.cloudDeviceDao().observeAll() },
                dbFlow.scopedQuery(emptyList<CloudBusyCount>()) { it.cloudDeviceDao().observeBusySessions() },
                dbFlow.scopedQuery(emptyList<CloudStarterRow>()) { it.cloudDeviceDao().observeStarters() },
            ) { userId, rows, busy, starters -> CloudDeviceSnapshot.of(id, userId, rows, busy, starters = starters) }
        }.collect { parts ->
            accounts = parts.map { it.first }
            statuses = statuses.filterKeys { it in accounts }
            snapshot = mergeCloudSnapshots(parts.map { it.second })
        }
    }

    override suspend fun refresh() {
        val ids = accounts.ifEmpty { listOfNotNull(auth.defaultAccountId.value) }
        for (accountId in ids) {
            try {
                statuses = statuses + (accountId to api.status(accountId))
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Offline or refused: keep the last answer (the rows still decide).
            }
        }
    }

    override suspend fun act(action: String, tier: String?, teamId: String?): Result<Unit> {
        // A create runs on the server of the team it names (the team's own pick).
        val teamServer = if (action == "create" && teamId != null) {
            com.exponential.app.data.db.teamAccount(auth, holder, teamId)
        } else {
            null
        }
        val accountId = teamServer ?: account ?: auth.defaultAccountId.value
            ?: return Result.failure(IllegalStateException(CloudDevice.Copy.TITLE))
        return try {
            when (action) {
                // The tier is the plan's (the server decides it).
                "create" -> api.create(accountId, teamId)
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

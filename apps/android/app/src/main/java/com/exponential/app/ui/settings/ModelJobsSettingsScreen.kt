package com.exponential.app.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.DevicesApi
import com.exponential.app.data.api.ModelJobsApi
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.screenAccountId
import com.exponential.app.data.auth.screenUserId
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.DeviceModels
import com.exponential.app.domain.MemberSpace
import com.exponential.app.domain.ModelJobs
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.ClaimedFailedActionToast
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.ui.components.SettingsBand
import com.exponential.app.ui.components.SettingsChrome
import com.exponential.app.ui.components.SettingsPageLead
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.ui.components.settingsBodyArrangement
import com.exponential.app.ui.components.settingsRowShown
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.addJsonObject

/**
 * #AOS-4 (settings-nav.json page `model-jobs`, model-jobs.json): Settings ›
 * Models, the person's ONE model per job, picked from the logins and local
 * models of their own computers. The document is the shared one; a pick is
 * saved at once.
 */
@HiltViewModel
class ModelJobsViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val api: ModelJobsApi,
    private val devicesApi: DevicesApi,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    private val accountId: StateFlow<String?> = screenAccountId(auth, screenHandle)
    private val userId: StateFlow<String?> = screenUserId(auth, accountId)

    /** null = not loaded yet. */
    private val saves = MutableStateFlow<ModelJobs.Saves?>(null)

    private val _loadFailed = MutableStateFlow(false)
    val loadFailed: StateFlow<Boolean> = _loadFailed

    /** deviceId → the private `ui` items of the person's computers. */
    private val locals = MutableStateFlow<Map<String, List<DeviceModels.Item>>>(emptyMap())

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun claimFailure(failure: FailedAction): Boolean = _failure.compareAndSet(failure, null)

    /** null = loading. */
    val rows: StateFlow<List<ModelJobs.Row>?> = combine(
        saves,
        locals,
        userId,
        accountDatabaseFlow(accountId, holder).scopedQuery(emptyList()) { it.deviceDao().observeAll() },
    ) { saves, locals, me, devices ->
        if (saves == null) return@combine null
        val own = devices.filter { me != null && it.userId == me && !MemberSpace.isSpace(it) }
        val (accounts, models) = ModelJobs.fleet(own.map { ModelJobs.Device(it.agentAccounts.json(), locals[it.deviceId]?.report()) })
        ModelJobs.view(saves.shown, accounts, models)
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    init {
        load()
    }

    /** Read the setting; [retried] = the person tapped Retry (only then does a
     *  failure toast). */
    fun load(retried: Boolean = false) {
        val account = accountId.value ?: return
        _loadFailed.value = false
        viewModelScope.launch {
            // Without them the page only lacks the local models.
            val private = async { runCatching { devicesApi.privateModels(account) }.getOrDefault(emptyMap()) }
            try {
                val stored = api.get(account)
                locals.value = private.await()
                saves.value = ModelJobs.Saves(stored)
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                _loadFailed.value = true
                if (retried) _failure.value = FailedAction("load", "your models", trpcErrorMessage(err, "")) { load(retried = true) }
            }
        }
    }

    /** The option [key] of [job]'s picker. */
    fun pick(job: String, key: String) {
        val option = rows.value?.firstOrNull { it.job == job }?.options?.firstOrNull { it.key == key } ?: return
        save(job, option.pick)
    }

    private fun save(job: String, pick: JsonObject) {
        val account = accountId.value ?: return
        val n = saves.updateAndGet { it?.pick(job, pick) }?.last ?: return
        viewModelScope.launch {
            try {
                api.update(account, job, pick)
                saves.update { it?.answered(n, ok = true) }
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                saves.update { it?.answered(n, ok = false) }
                _failure.value = FailedAction("update", "the model", trpcErrorMessage(err, ""), retry = { save(job, pick) })
            }
        }
    }
}

private fun String?.json(): JsonElement? = this?.let { runCatching { Json.parseToJsonElement(it) }.getOrNull() }

private fun List<DeviceModels.Item>.report(): JsonObject = buildJsonObject {
    putJsonArray("items") {
        forEach { item -> addJsonObject { put("id", item.id); put("kind", item.kind); put("state", item.state) } }
    }
}

@Composable
fun ModelJobsSettingsScreen(onBack: () -> Unit, viewModel: ModelJobsViewModel = hiltViewModel()) {
    AppBackground {
        PinnedScaffold(
            topBar = { PageHeader(title = ModelJobs.Copy.TITLE, onBack = onBack, modifier = Modifier.statusBarsPadding()) },
        ) { padding ->
            Column(
                modifier = Modifier
                    .padding(padding)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .pageEnd(),
            ) {
                ModelJobsSettingsBody(viewModel)
            }
        }
    }
}

/** The page's content without its top bar or scroll: the page itself, and
 *  what the settings search draws in filter mode (only the matching rows). */
@Composable
fun ModelJobsSettingsBody(viewModel: ModelJobsViewModel = hiltViewModel()) {
    val rows by viewModel.rows.collectAsStateWithLifecycle()
    val loadFailed by viewModel.loadFailed.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    ClaimedFailedActionToast(failure, viewModel::claimFailure)
    ModelJobsSettingsContent(rows, viewModel::pick, loadFailed) { viewModel.load(retried = true) }
}

@Composable
fun ModelJobsSettingsContent(
    rows: List<ModelJobs.Row>?,
    onPick: (job: String, key: String) -> Unit,
    loadFailed: Boolean = false,
    onRetry: () -> Unit = {},
) {
    Column(verticalArrangement = settingsBodyArrangement(16.dp)) {
        SettingsPageLead()
        if (rows == null) {
            SettingsChrome {
                if (loadFailed) ModelsLoadFailed(onRetry) else SkeletonRows()
            }
            return@Column
        }
        SettingsBand(Modifier.fillMaxWidth()) {
            val shown = rows.filter { settingsRowShown(it.title, it.subtitle) }
            if (shown.isEmpty()) return@SettingsBand
            CiSurface(
                surfaceId = "settings-model-jobs",
                tree = ModelJobs.tree(shown),
                data = ModelJobs.data(shown),
                modifier = Modifier.fillMaxWidth().testTag("settings-model-jobs-page"),
            ) { name, context, payload ->
                if (name != ModelJobs.PICK) return@CiSurface
                // The popup's open / close fires `change {open}` with no value.
                val key = (payload?.get("value") as? JsonPrimitive)?.contentOrNull ?: return@CiSurface
                val job = (context?.get("job") as? JsonPrimitive)?.contentOrNull ?: return@CiSurface
                onPick(job, key)
            }
        }
    }
}

/** The section's failed first load (feedback-states.json `errors.rule`). */
@Composable
private fun ModelsLoadFailed(onRetry: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            FeedbackStates.errorTitle("load", "your models"),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        GlassPill(FeedbackStates.RETRY, icon = ExpIcons.uiRefresh, onClick = onRetry)
    }
}

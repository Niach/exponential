package com.exponential.app.ui.settings

import androidx.compose.foundation.layout.statusBarsPadding
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.NotificationsApi
import com.exponential.app.data.api.SourcePrefsDto
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.NotificationDelivery
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.PickerValueRow
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.SettingsBand
import com.exponential.app.ui.components.settingsFiltering
import com.exponential.app.ui.components.SettingsChrome
import com.exponential.app.ui.components.settingsBodyArrangement
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.data.api.EmailPrefsPatch
import com.exponential.app.domain.NotificationEmail
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.ui.platform.testTag
import com.exponential.app.ui.components.SettingsPageLead
import com.exponential.app.ui.components.SwitchRow
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.ui.theme.AppBackground
import com.exponential.app.ui.theme.TextEmphasis
import at.exponential.ui.primitives.DisclosureHeader
import com.exponential.app.ui.theme.glassGroup
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/**
 * #EXP-1815 (notification-delivery.json SETTINGS): Settings › Notifications,
 * the member's source switches. Rows = [NotificationDelivery.settingsRows]
 * over the synced teams + agents; the switches live server-side
 * (`notifications.emailPrefs` / `updateEmailPrefs`, the WHOLE object).
 */
@HiltViewModel
class NotificationSettingsViewModel @Inject constructor(
    private val auth: AuthRepository,
    private val api: NotificationsApi,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)

    private val db = accountDatabaseFlow(screenAccountId, holder)

    val groups: StateFlow<List<NotificationDelivery.SettingsGroup>> = combine(
        db.scopedQuery(emptyList()) { it.teamDao().observeAll() },
        db.scopedQuery(emptyList()) { it.agentDefinitionDao().observeAll() },
    ) { teams, agents ->
        NotificationDelivery.settingsRows(
            teams.map { NotificationDelivery.SettingsTeam(it.id, it.name) },
            // S-3: a missing role reads as `agent`.
            agents.map { NotificationDelivery.SettingsAgent(it.id, it.teamId, it.name, it.role ?: "agent") },
        )
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), NotificationDelivery.settingsRows(emptyList(), emptyList()))

    /** null = not loaded yet (the switches wait, disabled). */
    private val _prefs = MutableStateFlow<NotificationDelivery.SourcePrefs?>(null)
    val prefs: StateFlow<NotificationDelivery.SourcePrefs?> = _prefs.asStateFlow()

    /** #EXP-2549: the email card's prefs (web `EmailNotificationsCard`); null = not loaded yet. */
    private val _email = MutableStateFlow<NotificationEmail.Prefs?>(null)
    val email: StateFlow<NotificationEmail.Prefs?> = _email.asStateFlow()

    private val _failures = MutableSharedFlow<String>(extraBufferCapacity = 1)
    val failures: SharedFlow<String> = _failures.asSharedFlow()

    init {
        load()
    }

    private fun load() {
        val account = screenAccountId.value ?: return
        viewModelScope.launch {
            try {
                val dto = api.emailPrefs(account)
                _prefs.value = (dto.sourcePrefs ?: SourcePrefsDto()).toDomain()
                _email.value = NotificationEmail.prefs(
                    emailEnabled = dto.emailEnabled,
                    typePrefs = dto.typePrefs,
                    digest = dto.digest,
                    digestHour = dto.digestHour,
                    allowAgentMessages = dto.allowAgentMessages,
                    transportConfigured = dto.transportConfigured,
                )
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                _failures.tryEmit("Couldn't load notification settings")
            }
        }
    }

    fun toggle(key: String, on: Boolean) {
        val account = screenAccountId.value ?: return
        val before = _prefs.value ?: return
        val after = NotificationDelivery.toggleSourcePref(before, key, on)
        _prefs.value = after
        viewModelScope.launch {
            try {
                api.updateSourcePrefs(account, after.toDto())
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                // A failed action = THE toast, and the switch goes back.
                if (_prefs.value == after) _prefs.value = before
                _failures.tryEmit("Couldn't save notification settings")
            }
        }
    }

    fun setEmailEnabled(on: Boolean) = writeEmail({ it.copy(emailEnabled = on) }) { EmailPrefsPatch(emailEnabled = on) }

    fun setType(type: String, on: Boolean) = writeEmail({ NotificationEmail.withType(it, type, on) }) { EmailPrefsPatch(typePrefs = it.typePrefs) }

    fun setDigest(digest: String) = writeEmail({ it.copy(digest = digest) }) { EmailPrefsPatch(digest = digest) }

    fun setDigestHour(hour: Int) = writeEmail({ it.copy(digestHour = hour) }) { EmailPrefsPatch(digestHour = hour) }

    fun setAllowAgentMessages(on: Boolean) = writeEmail({ it.copy(allowAgentMessages = on) }) { EmailPrefsPatch(allowAgentMessages = on) }

    /** Optimistic: the card changes at once; a failed write = THE toast and the change goes back. */
    private fun writeEmail(edit: (NotificationEmail.Prefs) -> NotificationEmail.Prefs, patch: (NotificationEmail.Prefs) -> EmailPrefsPatch) {
        val account = screenAccountId.value ?: return
        val before = _email.value ?: return
        val after = edit(before)
        _email.value = after
        viewModelScope.launch {
            try {
                api.updateEmailPrefs(account, patch(after))
            } catch (err: CancellationException) {
                throw err
            } catch (err: Throwable) {
                if (_email.value == after) _email.value = before
                _failures.tryEmit("Couldn't save notification settings")
            }
        }
    }
}

private fun SourcePrefsDto.toDomain() = NotificationDelivery.SourcePrefs(assistant, temporary, agents)
private fun NotificationDelivery.SourcePrefs.toDto() = SourcePrefsDto(assistant, temporary, agents)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NotificationSettingsScreen(
    onBack: () -> Unit,
    viewModel: NotificationSettingsViewModel = hiltViewModel(),
) {
    AppBackground {
        PinnedScaffold(
            topBar = {
                PageHeader(
                    title = "Notifications",
                    onBack = onBack,
                    modifier = Modifier.statusBarsPadding(),
                )
            },
        ) { padding ->
            Column(
                modifier = Modifier
                    .padding(padding)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .pageEnd(),
            ) {
                NotificationSettingsBody(viewModel)
            }
        }
    }
}

/**
 * #EXP-2549: the Notifications page's content without its top bar or
 * scroll — the page itself, and what the settings search draws in filter
 * mode (only the matching rows, a band without one hides).
 */
@Composable
fun NotificationSettingsBody(viewModel: NotificationSettingsViewModel = hiltViewModel()) {
    val groups by viewModel.groups.collectAsStateWithLifecycle()
    val prefs by viewModel.prefs.collectAsStateWithLifecycle()
    val email by viewModel.email.collectAsStateWithLifecycle()
    val toaster = LocalToaster.current
    LaunchedEffect(viewModel) { viewModel.failures.collect { toaster.error(it) } }
    NotificationSettingsContent(
        groups = groups,
        prefs = prefs,
        onToggle = viewModel::toggle,
        email = email,
        emailActions = EmailActions(
            onEmailEnabled = viewModel::setEmailEnabled,
            onType = viewModel::setType,
            onDigest = viewModel::setDigest,
            onDigestHour = viewModel::setDigestHour,
            onAllowAgentMessages = viewModel::setAllowAgentMessages,
        ),
    )
}

/** The email card's writes. */
data class EmailActions(
    val onEmailEnabled: (Boolean) -> Unit = {},
    val onType: (type: String, on: Boolean) -> Unit = { _, _ -> },
    val onDigest: (String) -> Unit = {},
    val onDigestHour: (Int) -> Unit = {},
    val onAllowAgentMessages: (Boolean) -> Unit = {},
)

/** The page itself: the source bands over [prefs] (null = loading), then the email card over [email]. */
@Composable
fun NotificationSettingsContent(
    groups: List<NotificationDelivery.SettingsGroup>,
    prefs: NotificationDelivery.SourcePrefs?,
    onToggle: (key: String, on: Boolean) -> Unit,
    email: NotificationEmail.Prefs? = null,
    emailActions: EmailActions = EmailActions(),
) {
    Column(verticalArrangement = settingsBodyArrangement(24.dp)) {
        SettingsPageLead()
        Column(verticalArrangement = settingsBodyArrangement(12.dp)) {
            NotificationSettingsBands(groups, prefs, onToggle)
        }
        if (email != null) EmailNotificationsBands(email, emailActions)
    }
}

/** #EXP-1815: the source switches' bands (Sessions, Team agents). */
@Composable
fun NotificationSettingsBands(
    groups: List<NotificationDelivery.SettingsGroup>,
    prefs: NotificationDelivery.SourcePrefs?,
    onToggle: (key: String, on: Boolean) -> Unit,
) {
    groups.forEach { group ->
        if (group.rows.isEmpty()) return@forEach
        SettingsBand(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SectionHeader(group.band, loading = prefs == null)
            Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                group.rows.forEach { row ->
                    SwitchRow(
                        title = row.label,
                        description = row.detail,
                        checked = NotificationDelivery.switchOn(prefs, row.key),
                        enabled = prefs != null,
                        onCheckedChange = { on -> onToggle(row.key, on) },
                    )
                }
            }
        }
    }
}

/**
 * #EXP-2549 (web `EmailNotificationsCard`): ONE group (Email notifications,
 * the per-type switches, Messages from teammates' agents), then the digest
 * group (Delivery; Send time while daily). #EXP-2973
 * (notification-delivery.json EMAIL UNAVAILABLE): without a mail transport
 * Messages from teammates' agents stays, and one group says so once over the
 * folded setup details and saved preferences.
 */
@Composable
fun EmailNotificationsBands(email: NotificationEmail.Prefs, actions: EmailActions) {
    Column(verticalArrangement = settingsBodyArrangement(12.dp)) {
        if (!email.transportConfigured) {
            SettingsBand(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) { AgentMessagesRow(email, actions) }
            EmailUnavailableBand(email, actions)
            return@Column
        }
        SettingsBand(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
            EmailRows(email, actions)
            AgentMessagesRow(email, actions)
        }
        SettingsBand(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) { DigestRows(email, actions) }
    }
}

@Composable
private fun EmailUnavailableBand(email: NotificationEmail.Prefs, actions: EmailActions) {
    var setupOpen by rememberSaveable { mutableStateOf(false) }
    var savedOpen by rememberSaveable { mutableStateOf(false) }
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    val copy = NotificationDelivery.Copy
    SettingsBand(Modifier.fillMaxWidth().glassGroup().testTag("notifications-email-unavailable")) {
        SettingsChrome {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(copy.EMAIL_UNAVAILABLE, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
                Text(copy.EMAIL_UNAVAILABLE_HINT, style = MaterialTheme.typography.bodySmall, color = muted)
            }
            GroupDivider()
            EmailDisclosure(copy.EMAIL_SETUP, setupOpen, "notifications-email-setup") { setupOpen = !setupOpen }
            if (setupOpen) {
                Text(
                    copy.EMAIL_SETUP_BODY,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 12.dp),
                )
            }
            GroupDivider()
            EmailDisclosure(copy.EMAIL_SAVED, savedOpen, "notifications-email-saved") { savedOpen = !savedOpen }
        }
        // A settings search looks into the folded rows too.
        if (savedOpen || settingsFiltering()) {
            EmailRows(email, actions)
            DigestRows(email, actions)
        }
    }
}

@Composable
private fun EmailDisclosure(title: String, expanded: Boolean, tag: String, onToggle: () -> Unit) {
    DisclosureHeader(
        title = title,
        expanded = expanded,
        onToggle = onToggle,
        height = 48.dp,
        modifier = Modifier.testTag(tag).padding(horizontal = 16.dp),
    )
}

@Composable
private fun EmailRows(email: NotificationEmail.Prefs, actions: EmailActions) {
    SwitchRow(
        title = NotificationEmail.EMAIL_LABEL,
        description = NotificationEmail.EMAIL_HINT,
        checked = email.emailEnabled,
        enabled = !NotificationEmail.emailDisabled(email),
        onCheckedChange = actions.onEmailEnabled,
        modifier = Modifier.testTag("notifications-email-enabled"),
    )
    NotificationEmail.TYPE_ROWS.forEach { row ->
        SwitchRow(
            title = row.label,
            description = row.hint,
            checked = NotificationEmail.typeOn(email, row.type),
            enabled = !NotificationEmail.emailDisabled(email),
            onCheckedChange = { on -> actions.onType(row.type, on) },
            modifier = Modifier.testTag("notifications-type-${row.type}"),
        )
    }
}

/** EXP-801: a BLOCK, not a delivery mute: live whatever the transport. */
@Composable
private fun AgentMessagesRow(email: NotificationEmail.Prefs, actions: EmailActions) {
    SwitchRow(
        title = NotificationEmail.AGENTS_LABEL,
        description = NotificationEmail.AGENTS_HINT,
        checked = email.allowAgentMessages,
        onCheckedChange = actions.onAllowAgentMessages,
        modifier = Modifier.testTag("notifications-allow-agent-messages"),
    )
}

@Composable
private fun DigestRows(email: NotificationEmail.Prefs, actions: EmailActions) {
    val disabled = NotificationEmail.digestDisabled(email)
    Picker(
        items = NotificationEmail.DIGESTS.map { (value, label) -> PickerItem(value = value, label = label) },
        mode = PickerMode.Single,
        value = setOf(email.digest),
        onChange = { picked -> picked.firstOrNull()?.takeIf { it != email.digest }?.let(actions.onDigest) },
        title = NotificationEmail.DELIVERY_LABEL,
        enabled = !disabled,
    ) { open ->
        PickerValueRow(
            label = NotificationEmail.DELIVERY_LABEL,
            value = NotificationEmail.digestLabel(email.digest),
            subtitle = NotificationEmail.DELIVERY_HINT,
            onClick = open,
            enabled = !disabled,
            modifier = Modifier.testTag("notifications-delivery"),
        )
    }
    if (NotificationEmail.showSendTime(email)) {
        Picker(
            items = NotificationEmail.HOURS.map { hour -> PickerItem(value = hour.toString(), label = NotificationEmail.hourLabel(hour)) },
            mode = PickerMode.Single,
            value = setOf(email.digestHour.toString()),
            onChange = { picked -> picked.firstOrNull()?.toIntOrNull()?.takeIf { it != email.digestHour }?.let(actions.onDigestHour) },
            title = NotificationEmail.SEND_TIME_LABEL,
            enabled = !disabled,
        ) { open ->
            PickerValueRow(
                label = NotificationEmail.SEND_TIME_LABEL,
                value = NotificationEmail.hourLabel(email.digestHour),
                subtitle = NotificationEmail.SEND_TIME_HINT,
                onClick = open,
                enabled = !disabled,
                modifier = Modifier.testTag("notifications-send-time"),
            )
        }
    }
}

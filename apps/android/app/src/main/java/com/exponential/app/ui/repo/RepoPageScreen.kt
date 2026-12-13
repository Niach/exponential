package com.exponential.app.ui.repo

import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.horizontalScroll
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import com.exponential.app.domain.CodeView
import com.exponential.app.ui.components.LocalToaster
import kotlinx.coroutines.launch
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import at.exponential.ui.primitives.EmptyStateSize
import com.exponential.app.data.api.RepoSettings
import com.exponential.app.data.api.RepoSync
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.PickerValueRow
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.issue.compactRelativeTime
import androidx.compose.ui.text.input.PasswordVisualTransformation
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import com.exponential.app.data.api.TeamRepo
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.domain.MergeTrain
import com.exponential.app.domain.Prompts
import com.exponential.app.domain.RepoPage
import com.exponential.app.ui.components.DestructiveButton
import com.exponential.app.ui.components.PromptAlert
import com.exponential.app.ui.components.rememberTickingNow
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GenUiTabsBar
import com.exponential.app.ui.components.GenUiTabsVariant
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.PickerRow
import com.exponential.app.ui.components.PrList
import com.exponential.app.ui.components.PrListRow
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.TextFieldRow
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.ExpMono
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup
import com.exponential.app.ui.ci.utcOffsetMinutes
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** The repo page's root test tag (`repo-page`). */
const val REPO_PAGE_TEST_ID = "repo-page"

/** repo-page.json `copy.checks[state].tone` in the theme's semantic colours. */
internal fun checksDotColor(state: String): Color = when (RepoPage.Copy.CHECKS[state]?.tone) {
    "green" -> DesignTokens.Semantic.Green
    "amber" -> DesignTokens.Semantic.Yellow
    "red" -> DesignTokens.Semantic.Red
    else -> DesignTokens.Semantic.Neutral
}

/** The provider `Badge` (repo-page.json `copy.provider`). */
@Composable
internal fun ProviderPill(provider: String?) {
    GlassPill(RepoPage.providerLabel(provider), size = PillSize.Sm, modifier = Modifier.testTag("repo-provider"))
}

/** A checks rollup's `Chip{dot}`: its label, its dot in the semantic tone. */
@Composable
internal fun ChecksPill(state: String, dotOnly: Boolean = false) {
    val label = RepoPage.Copy.CHECKS[state]?.label ?: state
    GlassPill(
        if (dotOnly) "" else label,
        size = PillSize.Sm,
        dot = checksDotColor(state),
        modifier = Modifier.testTag("repo-checks").semantics { contentDescription = label },
    )
}

/** A checks rollup on a phone row: the `Chip{dot}`'s dot alone, its label
 *  read out (repo-page.json PULL REQUESTS). */
@Composable
internal fun ChecksDot(state: String) {
    val label = RepoPage.Copy.CHECKS[state]?.label ?: state
    Box(
        Modifier
            .size(8.dp)
            .background(checksDotColor(state), CircleShape)
            .testTag("repo-checks")
            .semantics { contentDescription = label },
    )
}

/**
 * #EXP-1616 THE REPO PAGE (repo-page.json, view `repo`): the AppBar (back,
 * the repo's name, its provider pill) over the pill tabs Pull requests ·
 * Runs · Branches · Settings.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RepoPageScreen(
    onBack: () -> Unit,
    onOpenRun: (String) -> Unit = {},
    onOpen: (com.exponential.app.ui.ci.CiPageTarget) -> Unit = { if (it is com.exponential.app.ui.ci.CiPageTarget.Run) onOpenRun(it.runId) },
    viewModel: RepoPageViewModel = hiltViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val prs by viewModel.prs.collectAsStateWithLifecycle()
    val isOwner by viewModel.isOwner.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    val isManager by viewModel.isManager.collectAsStateWithLifecycle()
    val ciRuns by viewModel.ciRuns.collectAsStateWithLifecycle()
    val ciPageInput by viewModel.ciPageInput.collectAsStateWithLifecycle()
    val runsFilter by viewModel.runsFilter.collectAsStateWithLifecycle()
    val codeState by viewModel.code.state.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    var tab by rememberSaveable { mutableStateOf(viewModel.initialTab) }
    // #EXP-2227: a param-less route lands on Code, or Pull requests once the
    // refs say the repository has no commit (repoTab), until the person picks.
    var picked by rememberSaveable { mutableStateOf(false) }
    val hasCommits = if (codeState.refsLoaded) CodeView.codeHasCommits(codeState.refs) else null
    LaunchedEffect(hasCommits) {
        if (!picked) tab = RepoPage.repoTab(viewModel.tabParam, hasCommits)
    }
    LaunchedEffect(tab, codeState.refsLoaded) {
        if (tab == RepoPage.TAB_COMMITS) viewModel.code.ensureCommits()
    }
    val repo = state.repo
    val toaster = LocalToaster.current
    val clipboard = LocalClipboardManager.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val teamSlug by viewModel.teamSlug.collectAsStateWithLifecycle()
    val codeRepo = remember(repo, teamSlug) { repo?.let { CodeView.Repo(it.fullName, viewModel.cloneUrl(it, teamSlug)) } }
    val media = remember(repo) { codeMediaOptions(viewModel.serverOrigin(), viewModel.serverToken()) }
    // The Code tab's screen (code-view.json): `tabs` false = a pushed page
    // titled `screen.title` whose back is the page under it.
    val codeScreen = if (tab == RepoPage.TAB_CODE && codeRepo != null) {
        val nowIso = remember(codeState) { Instant.now().toString() }
        remember(codeState, codeRepo, nowIso) { CodeView.codeViewScreen(viewModel.code.input(codeRepo, nowIso)) }
    } else {
        null
    }
    val pushed = codeScreen != null && !codeScreen.tabs
    val back: () -> Unit = if (pushed) { { viewModel.code.pop() } } else onBack
    BackHandler(enabled = tab == RepoPage.TAB_CODE && codeState.stack.size > 1) { viewModel.code.pop() }
    fun perform(effect: CodeEffect?) {
        when (effect) {
            null -> Unit
            is CodeEffect.Copy -> {
                clipboard.setText(AnnotatedString(effect.text))
                toaster.success(effect.toast)
            }
            is CodeEffect.Tab -> {
                picked = true
                tab = effect.id
            }
            is CodeEffect.Raw, is CodeEffect.Download -> scope.launch { viewModel.transferCode(context, effect) }
        }
    }

    PinnedScaffold(
        topBar = {
            PageHeader(
                title = if (pushed) codeScreen!!.title else repo?.fullName.orEmpty(),
                onBack = back,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .testTag(REPO_PAGE_TEST_ID),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            // #EXP-2227: six tabs; on phones the strip scrolls sideways. A
            // pushed Code page (a folder, a file, Go to file) has none.
            if (!pushed) {
                RepoTabsBar(selected = tab) {
                    picked = true
                    tab = it
                }
            }
            when {
                !state.loaded -> SkeletonRows(rowHeight = 52.dp)
                repo == null -> EmptyState(
                    title = "Repository not found",
                    icon = ExpIcons.settingsRepositories,
                    size = EmptyStateSize.List,
                )
                tab == RepoPage.TAB_CODE && codeScreen != null -> {
                    val route = viewModel.code.route()
                    RepoCodeSurface(
                        surfaceId = "repo-code-${route.kind}-${route.ref}-${route.path}",
                        tree = codeScreen.tree,
                        mediaOptions = media,
                        testTag = "repo-code",
                    ) { name, ctx, payload ->
                        perform(viewModel.code.onCodeEvent(name, ctx, payload, codeRepo!!.cloneUrl))
                    }
                }
                tab == RepoPage.TAB_COMMITS && codeRepo != null -> {
                    val offset = remember { utcOffsetMinutes(System.currentTimeMillis()) }
                    val tree = remember(codeState, codeRepo, offset) { CodeView.codeCommitsTree(viewModel.code.commitsInput(codeRepo, offset)) }
                    RepoCodeSurface(
                        surfaceId = "repo-commits",
                        tree = tree,
                        mediaOptions = media,
                        testTag = "repo-commits",
                    ) { name, ctx, payload -> perform(viewModel.code.onCommitsEvent(name, ctx, payload)) }
                }
                tab == RepoPage.TAB_PULLS -> PullsTab(prs, (viewModel.focus as? RepoPage.Focus.Pull)?.number)
                tab == RepoPage.TAB_RUNS -> {
                    val input = ciPageInput
                    // A pending run's duration ticks.
                    val now = rememberTickingNow(input?.runs?.any { it.repositoryId == repo.id && it.state == "pending" } == true)
                    if (input == null) {
                        SkeletonRows(rowHeight = 52.dp)
                    } else {
                        val clocked = remember(input, now) {
                            input.copy(now = Instant.ofEpochMilli(now).toString())
                        }
                        RepoRunsTab(clocked, repo.id, runsFilter) { name, context, payload ->
                            viewModel.onRunsEvent(name, context, payload)?.let(onOpen)
                        }
                    }
                }
                tab == RepoPage.TAB_BRANCHES -> BranchesTab(repo, state.branches, prs)
                else -> SettingsTab(
                    repo = repo,
                    settings = state.settings,
                    branches = state.branches,
                    isOwner = isOwner,
                    busy = state.busy,
                    onSetDefaultBranch = viewModel::setDefaultBranch,
                    onSetSync = viewModel::setSync,
                    onRestore = viewModel::restore,
                    canRemove = isManager,
                    onRemove = { viewModel.remove(onRemoved = onBack) },
                    ci = {
                        RepoCiSection(
                            provider = repo.provider,
                            runs = ciRuns,
                            ci = state.ci,
                            canManage = isManager,
                            onSetRequired = viewModel::setRequiredChecks,
                            onSetSwitch = viewModel::setCiSwitch,
                            onSaveSecret = viewModel::setSecret,
                            onDeleteSecret = viewModel::deleteSecret,
                        )
                    },
                )
            }
        }
    }
}

/** PULL REQUESTS: `repoPrTree` rows, nested with tree guides, as plain
 *  Section rows (#EXP-2169: no card); each row's meta = the checks dot (its
 *  label the description), then the merge-train Badge. */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun PullsTab(prs: List<PullRequestEntity>, focused: Int? = null) {
    val byId = remember(prs) { prs.associateBy { it.id } }
    // #EXP-2742 (repo-page.json `focusCases`): a link's PR active and
    // scrolled into view, a merged or closed one shown last.
    val shown = remember(prs, focused) { RepoPage.repoPrFocus(prs.map { it.toRepoPr() }, focused) }
    val rows = shown.rows
    val focusRequester = remember { androidx.compose.foundation.relocation.BringIntoViewRequester() }
    LaunchedEffect(shown.focus) {
        if (shown.focus != null) focusRequester.bringIntoView()
    }
    if (rows.isEmpty()) {
        EmptyState(title = RepoPage.Copy.Pulls.EMPTY, size = EmptyStateSize.List)
        return
    }
    val trainIds = remember(prs) { prs.map { it.mergeTrainId } }
    PrList(
        modifier = Modifier.testTag("repo-pulls"),
        rows = rows.mapIndexed { index, row ->
            val pr = byId.getValue(row.id)
            PrListRow(
                key = row.id,
                active = index == shown.focus,
                modifier = if (index == shown.focus) {
                    Modifier.bringIntoViewRequester(focusRequester)
                } else {
                    Modifier
                },
                title = row.title,
                identifier = row.identifier,
                depth = row.depth,
                subtitle = row.subtitle,
                trailing = {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        // Phones: the dot alone; its label is the description.
                        row.checks?.let { ChecksDot(it) }
                        val pill = MergeTrain.statusPill(
                            MergeTrain.StatusPillInput(
                                state = MergeTrain.prMergeState(pr.state, pr.mergeState),
                                wait = pr.mergeWait,
                                position = pr.mergePosition,
                                batchSize = MergeTrain.batchSize(pr.mergeTrainId, trainIds),
                                holdReason = pr.mergeHold,
                                stack = false,
                                checks = 0,
                            ),
                        )
                        GlassPill(pill.label, size = PillSize.Sm, modifier = Modifier.testTag(MergeTrain.TestIds.STATUS_PILL))
                    }
                },
            )
        },
    )
}

/** BRANCHES: `repoBranches` rows: the name (mono), the short sha, the live
 *  PR's `#n`, the Default pill. */
@Composable
private fun BranchesTab(repo: TeamRepo, branches: List<Pair<String, String>>?, prs: List<PullRequestEntity>) {
    if (branches == null) {
        SkeletonRows(rowHeight = 52.dp)
        return
    }
    val rows = remember(branches, prs, repo.defaultBranch) {
        RepoPage.repoBranches(branches, repo.defaultBranch, prs.map { it.toRepoPr() })
    }
    if (rows.isEmpty()) {
        EmptyState(title = RepoPage.Copy.Branches.EMPTY, size = EmptyStateSize.List)
        return
    }
    val tertiary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    // #EXP-2169: plain Section rows, no card.
    Column(Modifier.fillMaxWidth().testTag("repo-branches")) {
        rows.forEachIndexed { index, row ->
            if (index > 0) GroupDivider()
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        row.name,
                        style = MaterialTheme.typography.bodyMedium,
                        fontFamily = ExpMono,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (row.sha.isNotEmpty()) {
                        Text(row.sha, style = MaterialTheme.typography.labelSmall, fontFamily = ExpMono, color = tertiary)
                    }
                }
                row.prNumber?.let {
                    Text("#$it", style = MaterialTheme.typography.labelMedium, color = tertiary)
                }
                if (row.isDefault) GlassPill(RepoPage.Copy.Branches.DEFAULT, size = PillSize.Sm)
            }
        }
    }
}

/** SETTINGS: provider, default branch (owners), clone URL, backups newest
 *  first with Restore… (owners), the GitHub sync (owners). */
@Composable
private fun SettingsTab(
    repo: TeamRepo,
    settings: RepoSettings?,
    branches: List<Pair<String, String>>?,
    isOwner: Boolean,
    busy: Boolean,
    onSetDefaultBranch: (String) -> Unit,
    onSetSync: (mode: String, url: String?, token: String?) -> Unit,
    onRestore: (String) -> Unit,
    /** #EXP-2171: owners and the sharer remove it here, behind its confirm. */
    canRemove: Boolean = false,
    onRemove: () -> Unit = {},
    /** #EXP-1617: the CI section, after the repo's own rows. */
    ci: @Composable () -> Unit = {},
) {
    val ecode = repo.provider == RepoPage.PROVIDER_ECODE
    if (ecode && settings == null) {
        Column(Modifier.fillMaxWidth().glassGroup()) { SkeletonRows(rowHeight = 52.dp) }
        return
    }
    val clipboard = LocalClipboardManager.current
    val secondary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    var restoreId by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf(false) }
    val defaultBranch = settings?.defaultBranch ?: repo.defaultBranch
    val options = branches?.map { it.first }?.takeIf { it.isNotEmpty() } ?: listOf(defaultBranch)

    Column(Modifier.testTag("repo-settings"), verticalArrangement = Arrangement.spacedBy(20.dp)) {
        Column(Modifier.fillMaxWidth().glassGroup()) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(RepoPage.Copy.Settings.PROVIDER, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                ProviderPill(repo.provider)
            }
            GroupDivider()
            PickerRow(
                label = RepoPage.Copy.Settings.DEFAULT_BRANCH,
                value = defaultBranch,
                options = options,
                selected = defaultBranch,
                optionLabel = { it },
                onSelect = { if (it != defaultBranch) onSetDefaultBranch(it) },
                enabled = isOwner && ecode && !busy,
            )
            val remote = settings?.remoteUrl ?: repo.remoteUrl?.takeIf { ecode }
            if (remote != null) {
                GroupDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable { clipboard.setText(AnnotatedString(remote)) }
                        .padding(horizontal = 16.dp, vertical = 12.dp)
                        .testTag("repo-clone-url"),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(RepoPage.Copy.Settings.CLONE_URL, style = MaterialTheme.typography.bodyLarge)
                    Text(
                        remote,
                        style = MaterialTheme.typography.bodySmall,
                        fontFamily = ExpMono,
                        color = secondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                        textAlign = androidx.compose.ui.text.style.TextAlign.End,
                    )
                }
            }
        }

        if (ecode && settings != null) {
            Column {
                SectionHeader(RepoPage.Copy.Settings.BACKUPS)
                if (settings.backups.isEmpty()) {
                    EmptyState(title = RepoPage.Copy.Settings.NO_BACKUPS, size = EmptyStateSize.List)
                } else {
                    Column(Modifier.fillMaxWidth().glassGroup().testTag("repo-backups")) {
                        settings.backups.sortedByDescending { it.createdAt }.forEachIndexed { index, backup ->
                            if (index > 0) GroupDivider()
                            Row(
                                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Text(
                                    backupDate(backup.createdAt),
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.weight(1f),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(formatBytes(backup.bytes), style = MaterialTheme.typography.labelMedium, color = secondary)
                                if (isOwner) {
                                    GlassPill(
                                        RepoPage.Copy.Settings.RESTORE,
                                        size = PillSize.Sm,
                                        mode = PillMode.Action,
                                        enabled = !busy,
                                        onClick = { restoreId = backup.id },
                                    )
                                }
                            }
                        }
                    }
                }
            }
            RepoSyncSection(
                sync = settings.sync,
                isOwner = isOwner,
                busy = busy,
                empty = branches?.isEmpty() ?: true,
                onSetSync = onSetSync,
            )
        }
        ci()
        if (canRemove) {
            DestructiveButton(
                RepoPage.Copy.Settings.REMOVE,
                onClick = { removing = true },
                enabled = !busy,
                modifier = Modifier.testTag("repo-remove"),
            )
        }
    }

    if (removing) {
        val prompt = Prompts.RemoveRepository.prompt(repo.fullName)
        PromptAlert(
            prompt = prompt,
            onDismiss = { removing = false },
            handlers = prompt.actions.filter { it.role != Prompts.Role.Cancel }.associate {
                it.id to {
                    removing = false
                    onRemove()
                }
            },
        )
    }

    restoreId?.let { backupId ->
        GlassAlert(
            title = RepoPage.Copy.Settings.RESTORE_TITLE,
            trailing = listOf(
                GlassAlertAction("Cancel", onClick = { restoreId = null }),
                GlassAlertAction(
                    RepoPage.Copy.Settings.RESTORE_CONFIRM,
                    onClick = {
                        restoreId = null
                        onRestore(backupId)
                    },
                    destructive = true,
                    testTag = "repo-restore-confirm",
                ),
            ),
            onDismiss = { restoreId = null },
        )
    }
}

/**
 * #EXP-2176 (repo-page.json SYNC, web `RepoSyncSection`): a Section titled
 * `copy.settings.sync`: the mode Select over [RepoPage.syncModes] (a mode
 * other than Off needs a URL), the URL (saved on done / focus loss; empty =
 * Off), the deploy token a non-GitHub host needs (written, never read back),
 * Last synced while syncing, and the last failure as an error Alert. Owners
 * write; members read.
 */
@Composable
internal fun RepoSyncSection(
    sync: RepoSync,
    isOwner: Boolean,
    busy: Boolean,
    /** The repository has no branch yet (Import once is offered). */
    empty: Boolean,
    onSetSync: (mode: String, url: String?, token: String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val focus = LocalFocusManager.current
    val secondary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    var url by remember(sync.url) { mutableStateOf(sync.url.orEmpty()) }
    var token by remember { mutableStateOf("") }
    val canEdit = isOwner && !busy
    val modes = RepoPage.syncModes(sync.mode, empty)
    val saveUrl = {
        val trimmed = url.trim()
        if (trimmed != sync.url.orEmpty()) {
            onSetSync(if (trimmed.isEmpty()) RepoPage.SYNC_NONE else sync.mode, trimmed.ifEmpty { null }, null)
        }
    }
    val saveToken = {
        val value = token.trim()
        if (value.isNotEmpty()) {
            token = ""
            onSetSync(sync.mode, url.trim().ifEmpty { null }, value)
        }
    }
    Column(modifier.testTag("repo-sync")) {
        SectionHeader(RepoPage.Copy.Settings.SYNC)
        Column(Modifier.fillMaxWidth().glassGroup()) {
            Picker(
                items = modes.map { mode ->
                    PickerItem(mode, RepoPage.Copy.Sync.label(mode), disabled = mode != RepoPage.SYNC_NONE && url.isBlank())
                },
                mode = PickerMode.Single,
                value = setOf(sync.mode),
                onChange = { picked ->
                    picked.firstOrNull()?.takeIf { it != sync.mode }?.let { mode -> onSetSync(mode, url.trim().ifEmpty { null }, null) }
                },
                title = RepoPage.Copy.Settings.SYNC_MODE,
                enabled = canEdit,
            ) { open ->
                PickerValueRow(
                    label = RepoPage.Copy.Settings.SYNC_MODE,
                    value = RepoPage.Copy.Sync.label(sync.mode),
                    onClick = open,
                    enabled = canEdit,
                    modifier = Modifier.testTag("repo-sync-mode"),
                )
            }
            GroupDivider()
            TextFieldRow(
                label = RepoPage.Copy.Settings.SYNC_URL,
                value = url,
                onValueChange = { url = it.take(400) },
                placeholder = "https://github.com/owner/name",
                enabled = canEdit,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                onFocusLost = saveUrl,
                modifier = Modifier.testTag("repo-sync-url"),
            )
            if (RepoPage.syncNeedsToken(url)) {
                GroupDivider()
                TextFieldRow(
                    label = RepoPage.Copy.Settings.SYNC_TOKEN,
                    value = token,
                    onValueChange = { token = it.take(4096) },
                    placeholder = if (sync.hasToken) RepoPage.Copy.Sync.TOKEN_SAVED else null,
                    enabled = canEdit,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
                    onFocusLost = saveToken,
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.testTag("repo-sync-token"),
                )
            }
            if (sync.mode != RepoPage.SYNC_NONE) {
                GroupDivider()
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).testTag("repo-sync-last"),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(RepoPage.Copy.Settings.LAST_SYNCED, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                    Text(
                        sync.lastSyncedAt?.let { compactRelativeTime(it) }?.takeIf { it.isNotEmpty() } ?: RepoPage.Copy.Sync.NEVER,
                        style = MaterialTheme.typography.labelMedium,
                        color = secondary,
                    )
                }
            }
        }
        sync.lastError?.takeIf { it.isNotBlank() }?.let { error ->
            val tree = remember(error) {
                buildJsonObject {
                    put("id", "repo-sync-failed")
                    put("component", "Alert")
                    putJsonObject("props") {
                        put("type", "error")
                        put("title", RepoPage.Copy.Sync.FAILED)
                        put("message", error)
                    }
                }
            }
            CiSurface(
                surfaceId = "repo-sync-failed",
                tree = tree,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("repo-sync-failed"),
            )
        }
    }
}

private fun backupDate(iso: String): String = runCatching {
    DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
        .format(Instant.parse(iso).atZone(ZoneId.systemDefault()))
}.getOrDefault(iso)

private fun formatBytes(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    bytes < 1024 * 1024 -> String.format(java.util.Locale.US, "%.1f KB", bytes / 1024.0)
    else -> String.format(java.util.Locale.US, "%.1f MB", bytes / (1024.0 * 1024.0))
}

/** #EXP-2227 / #EXP-2696: the repo page's six tabs = THE genUI Tabs
 *  (`quiet`: six don't fit a phone and a pill row can't scroll; quiet
 *  scrolls sideways), testId `repo-tabs`; the CI specimens draw the same row. */
@Composable
internal fun RepoTabsBar(selected: String, modifier: Modifier = Modifier, onSelect: (String) -> Unit) {
    GenUiTabsBar(
        options = RepoPage.TABS.map { it.id },
        selected = selected,
        label = { id -> RepoPage.TABS.firstOrNull { it.id == id }?.label ?: id },
        onSelect = onSelect,
        modifier = modifier.fillMaxWidth().testTag("repo-tabs"),
        variant = GenUiTabsVariant.QUIET,
        surfaceId = "repo-tabs",
    )
}

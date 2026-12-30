package com.exponential.app.ui.apps

import android.util.Log
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.key
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.SessionScreen
import kotlinx.coroutines.flow.MutableStateFlow
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Icon
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.issue.relativeTime
import com.exponential.app.ui.theme.glassGroup
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import at.exponential.ui.host.HostSurface
import at.exponential.ui.host.NavigateTarget
import at.exponential.ui.host.Screens
import com.exponential.app.ui.components.PhoneTabCapsule
import com.exponential.app.ui.components.PhoneTabItem
import com.exponential.app.ui.components.TabPager
import at.exponential.ui.json.JsonValue
import at.exponential.ui.primitives.EmptyStateSize
import com.exponential.app.data.db.AppVersionEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.domain.AppExport
import com.exponential.app.domain.AppTemplates
import com.exponential.app.domain.Apps
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.ComposerMenu
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerMenuEntry
import com.exponential.app.domain.ComposerMenuRowId
import com.exponential.app.domain.ComposerMenuSurface
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.userMessageTime
import com.exponential.app.ui.components.ChatMenuItem
import com.exponential.app.ui.components.ChatMenuSheet
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.ComposerToolButton
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.FloatingBarEdge
import com.exponential.app.ui.components.FloatingComposer
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassPillDefaults
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.LocalDetailHaze
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.UserAvatar
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.components.userDisplayName
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.session.AgentSessionViewModel
import com.exponential.app.ui.agent.ComposerPlusMenuSheet
import com.exponential.app.ui.session.SessionComposer
import com.exponential.app.ui.session.SessionComposerDevice
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.flatRow
import com.exponential.app.ui.chat.ChatAgent
import com.exponential.app.ui.chat.ChatAnswer
import com.exponential.app.ui.chat.ChatConversation
import com.exponential.app.ui.chat.ChatPlanDecision
import com.exponential.app.ui.chat.ChatRowMeta
import com.exponential.app.ui.chat.ChatUiCopy
import com.exponential.app.ui.chat.ChatViewModel
import com.exponential.app.ui.chat.clockTime
import com.exponential.app.ui.chat.ChatHeader
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.domain.Chats
import com.exponential.app.ui.components.toPickerAccount
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.picker.AccountPicker
import com.exponential.app.ui.components.picker.DevicePicker
import com.exponential.app.ui.components.picker.ModelPicker
import com.exponential.app.ui.components.picker.ModelPickerOption
import com.exponential.app.ui.session.SessionComposerAccount
import com.exponential.app.ui.session.SessionComposerModel
import dev.chrisbanes.haze.rememberHazeState

// VAPP-110 / VAPP-177 / #EXP-1732 (fixtures/session-screen.json + apps.json
// THE EDITOR, web `components/apps/app-editor.tsx`): THE EDITOR on a phone =
// THE session screen of kind `app`: the header band (the app's glyph disc,
// the name over `status · device`, the version pill, THE `…` sheet =
// #FEED-239's `sessionScreenMenu`: Publish while `Apps.canPublish` and I may
// write the app, Compact + New conversation (sent into the editor session),
// App settings (a pushed item), Export once there is a version, Delete app
// for the creator or an owner; no gear) over THE segmented tabs Chat ·
// Preview · Data · Events · Versions, and ONE pane. Chat = the member's EDITOR
// SESSION (THE transcript + THE composer; none yet = the empty chat whose
// first send opens it); Preview = `Apps.shownVersion`'s package's first
// template through the app host (eApps V1, #VAPP-210: the head while my
// editor session is live or nothing is published, else the published one);
// Data = the app's records (VAPP-178, `AppDataTab`); Events = the app
// agent's triggers, Webhooks and Recent runs (#EXP-1850, `AppEventsTab`); Versions = the version
// list (a row's Preview lands on the Preview tab with the viewing banner:
// Publish v{n}, Restore v{n} as draft = a new head, Exit preview). Leaving the editor ENDS the live editor session; the next send
// continues it. VAPP-176: a DRAFT (no version yet) opens on Chat with the
// starters and the composer focused; leaving an empty draft discards it. The
// route keys the app by ID, so a draft's slug following its new name changes
// nothing here. The retired `?tab=settings` opens the settings item.

@Composable
fun AppEditorScreen(
    onBack: () -> Unit,
    onOpenSession: (sessionId: String) -> Unit,
    /** #VAPP-230: the upstream banner's Connect (Settings › MCP of the app's team). */
    onOpenTeamSettings: (teamId: String, section: String) -> Unit = { _, _ -> },
    /** VAPP-234: a template picked from the draft's starters opens its editor. */
    onOpenApp: (appId: String) -> Unit = {},
    viewModel: AppEditorViewModel = hiltViewModel(),
) {
    val app by viewModel.app.collectAsStateWithLifecycle()
    val root by viewModel.root.collectAsStateWithLifecycle()
    val versions by viewModel.versions.collectAsStateWithLifecycle()
    // VAPP-200: at app access `read` the preview's writing controls are disabled.
    val access by viewModel.myAccess.collectAsStateWithLifecycle()
    val users by viewModel.users.collectAsStateWithLifecycle()
    val viewing by viewModel.viewing.collectAsStateWithLifecycle()
    val restoring by viewModel.restoring.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    val me by viewModel.me.collectAsStateWithLifecycle()
    val isOwner by viewModel.isOwner.collectAsStateWithLifecycle()
    val deleting by viewModel.deleting.collectAsStateWithLifecycle()
    val toastLine by viewModel.toast.collectAsStateWithLifecycle()
    val records by viewModel.records.collectAsStateWithLifecycle()
    val publishing by viewModel.publishing.collectAsStateWithLifecycle()
    val myAccess by viewModel.myAccess.collectAsStateWithLifecycle()
    val screenRequest by viewModel.screen.collectAsStateWithLifecycle()
    // #EXP-1729 / #EXP-1732: the header's device part and its tone.
    val header by viewModel.header.collectAsStateWithLifecycle()
    val headerDevice by viewModel.headerDeviceLabel.collectAsStateWithLifecycle()
    // eApps R3: Publish needs write access to the app (null = write until known).
    val canWrite = (myAccess ?: "write") == "write"
    var exportOpen by rememberSaveable { mutableStateOf(false) }
    var deleteOpen by rememberSaveable { mutableStateOf(false) }
    // #VAPP-256 (`rollbackCases`): a rollback past a migrated version asks
    // first; every other publish goes through at once.
    var rollbackTarget by rememberSaveable { mutableStateOf<Int?>(null) }
    val requestPublish: (Int) -> Unit = { number ->
        val rows = versions.map { (it.number ?: 0) to it.migrationState }
        if (Apps.rollbackWarns(app?.publishedVersion ?: 0, number, rows)) rollbackTarget = number
        else viewModel.publish(number)
    }
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    val toaster = LocalToaster.current
    LaunchedEffect(toastLine) {
        toastLine?.let {
            toaster.info(it)
            viewModel.clearToast()
        }
    }
    // #EXP-1849: leaving ends nothing (only an empty draft is discarded); a
    // rotation recreates the screen without leaving it.
    val activity = androidx.activity.compose.LocalActivity.current
    DisposableEffect(viewModel) {
        onDispose { if (activity?.isChangingConfigurations != true) viewModel.leave() }
    }

    // #EXP-1732 (session-screen.json): the requested tab (the route's `tab`,
    // its retired `versions` / `settings` sheets included) and the opened item.
    var requestedTab by rememberSaveable {
        mutableStateOf<String?>(viewModel.initialTab.sheet ?: viewModel.initialTab.tab)
    }
    var openKind by rememberSaveable { mutableStateOf<String?>(null) }
    var openId by rememberSaveable { mutableStateOf<String?>(null) }
    val closeItem: () -> Unit = {
        openKind = null
        openId = null
        // The retired `?tab=settings` opened it: closing must not reopen it.
        if (requestedTab == SessionScreen.Open.Settings.wire) requestedTab = null
    }
    val entry = app
    val canManage = entry != null && (isOwner || (me != null && entry.createdBy == me))
    val editing = root?.isEnded == false
    val rootId = root?.id
    CompositionLocalProvider(LocalDetailHaze provides rememberHazeState()) {
        AppEditorChat(rootId) { chat ->
            val tree = rememberAppEditorTree(chat)
            // Sessions = EVERY session under the root, off the raw tree.
            val items = remember(tree.sessions, rootId) {
                if (rootId == null) {
                    com.exponential.app.ui.chat.SessionScreenItems.Empty
                } else {
                    com.exponential.app.ui.chat.sessionScreenTreeItems(rootId, tree.sessions.map(SessionTree::session), emptyList())
                }
            }
            // results-tab.json: THE fold, off the main thread (ChatViewModel.results).
            val resultsCount = if (rootId == null) 0 else tree.results.size
            val screen = SessionScreen.screen(
                kind = SessionScreen.Kind.App,
                wide = false,
                requested = requestedTab,
                open = openKind,
                counts = SessionScreen.Counts(sessions = items.sessions.size, results = resultsCount),
                blank = entry != null && rootId == null && Apps.isDraft(entry.headVersion),
            )
            // #FEED-257 (session-screen.json): THE tree's word; needs input
            // only while something waits.
            val waiting = remember(tree.view?.rows, tree.sessions, rootId) {
                com.exponential.app.ui.chat.chatWaiting(rootId.orEmpty(), tree.sessions, tree.view?.rows)
            }
            val stateWord = com.exponential.app.ui.chat.chatStateWord(rootId.orEmpty(), tree.sessions, tree.view?.rows)
            if (screen.layout == SessionScreen.Layout.Item && entry != null) {
                // THE pushed page: `‹` + the item's name; system Back pops it.
                BackHandler(onBack = closeItem)
                Scaffold(
                    containerColor = Color.Transparent,
                    modifier = Modifier.testTag(Apps.TestIds.EDITOR),
                    topBar = {
                        com.exponential.app.ui.chat.ChatHeader(
                            // #EXP-2295: settings = a settings-style page, the app's name over `App settings`.
                            title = when (screen.open) {
                                SessionScreen.Open.Settings -> entry.name
                                SessionScreen.Open.Session -> openId?.let { items.session(it)?.name }.orEmpty()
                                else -> ""
                            },
                            subtitle = if (screen.open == SessionScreen.Open.Settings) {
                                SessionScreen.menuLabel(SessionScreen.Kind.App, SessionScreen.MenuEntry.Settings)
                            } else {
                                null
                            },
                            lead = {},
                            onBack = closeItem,
                        )
                    },
                ) { padding ->
                    when (screen.open) {
                        SessionScreen.Open.Settings -> Box(Modifier.padding(padding).fillMaxSize()) {
                            AppSettingsBody(
                                app = entry,
                                viewModel = viewModel,
                                records = records.size,
                                canManage = canManage,
                                canGrant = isOwner,
                            )
                        }
                        SessionScreen.Open.Session -> openId?.let { id ->
                            key(id) {
                                com.exponential.app.ui.components.PageViewModelStore {
                                    com.exponential.app.ui.session.SessionPage(
                                        sessionId = id,
                                        padding = padding,
                                        onOpenIssue = {},
                                        onOpenOrigin = { origin, _ -> onOpenSession(origin) },
                                    )
                                }
                            }
                        }
                        else -> Unit
                    }
                }
                return@AppEditorChat
            }
            Scaffold(
                containerColor = Color.Transparent,
                modifier = Modifier.testTag(Apps.TestIds.EDITOR),
                topBar = {
                    com.exponential.app.ui.chat.ChatHeader(
                        title = entry?.name.orEmpty(),
                        // #EXP-1732 (session-screen.json STATUS WORD): THE
                        // tree's word (never dropped) · apps.json
                        // `editorHeader`'s device part, in its tone.
                        subtitle = if (entry != null) {
                            SessionScreen.subtitle(stateWord, headerDevice, null)
                        } else null,
                        // #FEED-257: amber while the word is needs input (or no
                        // device is online), never off a stale flag alone.
                        subtitleColor = when {
                            stateWord == SessionScreen.Copy.Status.NEEDS_INPUT || headerDevice == Apps.EditorHeader.NO_DEVICE_ONLINE -> NeedsInputAmber
                            header.tone == Apps.EditorHeaderTone.Active -> MaterialTheme.colorScheme.onSurface
                            else -> com.exponential.app.ui.chat.chatStateTone(stateWord)
                        },
                        // #FEED-257: the needs-input line opens the waiting item:
                        // a session opened, else the Conversation.
                        onSubtitleClick = if (entry != null) {
                            waiting?.let { item ->
                                {
                                    if (item.open == SessionScreen.WaitingOpen.Session) {
                                        openKind = SessionScreen.Open.Session.wire
                                        openId = item.id
                                    } else {
                                        requestedTab = SessionScreen.Tab.Chat.wire
                                        openKind = null
                                        openId = null
                                    }
                                }
                            }
                        } else null,
                        lead = {
                            if (entry != null) {
                                Box(
                                    modifier = Modifier
                                        .size(com.exponential.app.domain.Chats.Shell.ChatHeader.DISC.dp)
                                        .clip(CircleShape)
                                        .background(com.exponential.app.ui.theme.DesignTokens.Palette.Muted, CircleShape),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    AppGlyph(entry.icon, entry.color, size = com.exponential.app.domain.Chats.Shell.ChatHeader.DISC_GLYPH.dp)
                                }
                            }
                        },
                        onBack = onBack,
                        // The version pill (+ VAPP-235's pending offline
                        // writes) right after the name (#EXP-1732, web/iOS/desktop).
                        titleTrailing = if (entry != null) {
                            {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    modifier = Modifier.testTag("app-editor-title"),
                                ) {
                                    AppVersionPill(entry)
                                    AppOutboxPendingGlyph(viewModel.appId)
                                }
                            }
                        } else {
                            null
                        },
                        // #FEED-239: THE `…` (`sessionScreenMenu`, kind app,
                        // a phone); no gear.
                        more = if (entry != null) {
                            {
                                // #EXP-2999: the words and the press read the same head.
                                val publishLabel = if (canWrite) Apps.publishDraftLabel(entry.versions) else null
                                AppEditorMenu(
                                    title = entry.name,
                                    publishLabel = publishLabel,
                                    entries = SessionScreen.menu(
                                        SessionScreen.Kind.App,
                                        phone = true,
                                        // Compact / New conversation steer the
                                        // editor session: once it exists.
                                        member = chat != null,
                                        settings = true,
                                        publish = publishLabel != null,
                                        export = entry.headVersion > 0,
                                        delete = canManage,
                                    ),
                                    onPick = { picked ->
                                        when (picked) {
                                            SessionScreen.MenuEntry.Publish -> viewModel.publish(entry.headVersion)
                                            SessionScreen.MenuEntry.Compact,
                                            SessionScreen.MenuEntry.NewConversation -> picked.send?.let { line -> chat?.send(line) }
                                            SessionScreen.MenuEntry.Settings -> {
                                                openKind = SessionScreen.Open.Settings.wire
                                                openId = null
                                            }
                                            SessionScreen.MenuEntry.Export -> exportOpen = true
                                            SessionScreen.MenuEntry.Delete -> deleteOpen = true
                                            SessionScreen.MenuEntry.Separator,
                                            SessionScreen.MenuEntry.LinkIssue,
                                            SessionScreen.MenuEntry.Details -> Unit
                                        }
                                    },
                                )
                            }
                        } else {
                            null
                        },
                        tabs = {
                            com.exponential.app.ui.chat.SessionScreenTabs(
                                tabs = screen.tabs,
                                active = screen.active,
                                onSelect = { tab ->
                                    requestedTab = tab.wire
                                    openKind = null
                                    openId = null
                                },
                            )
                        },
                    )
                },
            ) { padding ->
                if (entry == null) {
                    Box(Modifier.padding(padding).fillMaxSize()) {
                        SkeletonRows(modifier = Modifier.align(Alignment.TopCenter).padding(16.dp))
                    }
                    return@Scaffold
                }
                val listPadding = PaddingValues(top = padding.calculateTopPadding() + 8.dp, bottom = padding.calculateBottomPadding() + 16.dp)
                when (screen.active) {
                    SessionScreen.Tab.Chat -> AppChatPane(
                        app = entry,
                        rootId = rootId,
                        chat = chat,
                        padding = padding,
                        viewModel = viewModel,
                        onOpenSession = onOpenSession,
                        onOpenApp = onOpenApp,
                    )
                    SessionScreen.Tab.Preview -> {
                        val shown = Apps.shownVersion(entry.versions, editing, viewing?.number)
                        AppPreviewPane(
                            appIcon = entry.icon?.let { ExpIcons.byName(it) } ?: ExpIcons.navApps,
                            // #VAPP-324: format 7 envelopes only (`express_draft ?: express`).
                            envelopeJson = when (shown) {
                                0 -> null
                                entry.headVersion -> entry.headExpressJson
                                entry.publishedVersion -> entry.expressJson
                                else -> viewing?.packageJson
                            },
                            viewing = viewing?.number,
                            shown = shown,
                            // A grant is about the version it was made on (`grantVersion`):
                            // any other previews asking for everything.
                            grants = shown == Apps.grantVersion(entry.versions),
                            canPublish = canWrite && viewing?.number != entry.publishedVersion,
                            canRestore = canWrite && viewing?.number != entry.headVersion,
                            publishing = publishing,
                            onPublish = requestPublish,
                            restoring = restoring,
                            onRestore = viewModel::restoreVersion,
                            onExit = viewModel::clearViewing,
                            onOpenTeamSettings = onOpenTeamSettings,
                            appId = viewModel.appId,
                            teamId = entry.teamId,
                            me = me,
                            readOnly = access == "read",
                            // eApps R8 (apps.json `migrationCases`): a draft preview reads migrated copies.
                            migrateFrom = if (entry.publishedVersion > 0 && shown != entry.publishedVersion) entry.expressJson?.let { runCatching { JsonValue.parse(it)["packageVersion"]?.string }.getOrNull() } else null,
                            screen = screenRequest,
                            onScreen = viewModel::requestScreen,
                            modifier = Modifier.padding(padding),
                        )
                    }
                    SessionScreen.Tab.Data -> AppDataTab(
                        app = entry,
                        records = records,
                        viewModel = viewModel,
                        modifier = Modifier.padding(padding),
                    )
                    // #EXP-1850: the app agent's triggers, Webhooks, Recent runs.
                    SessionScreen.Tab.Events -> AppEventsTab(
                        app = entry,
                        viewModel = viewModel,
                        canManage = canManage,
                        onOpenChat = {
                            requestedTab = SessionScreen.Tab.Chat.wire
                            openKind = null
                            openId = null
                        },
                        modifier = Modifier.padding(padding),
                    )
                    SessionScreen.Tab.Versions -> AppVersionsList(
                        versions = versions,
                        pointers = entry.versions,
                        users = users,
                        canWrite = canWrite,
                        publishing = publishing,
                        onPreview = { number ->
                            viewModel.pick(number)
                            requestedTab = SessionScreen.Tab.Preview.wire
                        },
                        onPublish = requestPublish,
                        modifier = Modifier
                            .padding(padding)
                            .fillMaxSize()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                    )
                    else -> Unit
                }
            }
        }
    }
    if (exportOpen && entry != null) {
        AppExportSheet(app = entry, records = records, onDismiss = { exportOpen = false })
    }
    rollbackTarget?.let { number ->
        GlassAlert(
            title = Apps.rollbackTitle(number),
            body = Apps.rollbackBody(number),
            onDismiss = { rollbackTarget = null },
            trailing = listOf(
                GlassAlertAction("Cancel", onClick = { rollbackTarget = null }),
                GlassAlertAction(
                    Apps.publishLabel(number),
                    primary = true,
                    testTag = "app-rollback-confirm",
                    onClick = {
                        rollbackTarget = null
                        viewModel.publish(number)
                    },
                ),
            ),
            defaultAction = 0,
        )
    }

    if (deleteOpen && entry != null) {
        GlassAlert(
            title = Apps.deleteTitle(entry.name),
            body = Apps.Copy.DELETE_BODY,
            onDismiss = { if (!deleting) deleteOpen = false },
            trailing = listOf(
                GlassAlertAction("Cancel", onClick = { deleteOpen = false }),
                GlassAlertAction(
                    Apps.Copy.DELETE,
                    destructive = true,
                    loading = deleting,
                    testTag = "app-delete-confirm",
                    onClick = {
                        viewModel.delete {
                            deleteOpen = false
                            closeItem()
                            onBack()
                        }
                    },
                ),
            ),
            defaultAction = 0,
        )
    }
}

/**
 * #EXP-1732: the editor session's ONE [ChatViewModel] (its args = the root's
 * id, [SessionArgsStore]), shared by the Chat, Sessions and Results tabs and
 * the counts; every other view model stays on the editor's own entry. Null
 * while there is no editor session yet.
 */
@Composable
private fun AppEditorChat(rootId: String?, content: @Composable (ChatViewModel?) -> Unit) {
    if (rootId == null) {
        content(null)
        return
    }
    val parent = checkNotNull(LocalViewModelStoreOwner.current) { "AppEditorChat needs a ViewModelStoreOwner" }
    SessionArgsStore(rootId) {
        val chat = hiltViewModel<ChatViewModel>(key = "app-chat:$rootId")
        CompositionLocalProvider(LocalViewModelStoreOwner provides parent) { content(chat) }
    }
}

/** The editor tree's synced rows (empty while there is no editor session). */
private class AppEditorTree(
    val view: SessionTree.ChatView?,
    val sessions: List<SessionEntity>,
    val messages: List<SessionTree.Message>,
    /** results-tab.json: the tree's session-authored card rows. */
    val resultCards: List<SessionTree.Message>,
    /** results-tab.json: THE fold of [resultCards] (ChatViewModel.results). */
    val results: List<com.exponential.app.domain.ResultsTab.Result>,
    val pullRequests: List<PullRequestEntity>,
    val teamPullRequests: List<PullRequestEntity>,
    val pullRequestIssues: List<PullRequestIssueEntity>,
    val issues: List<IssueEntity>,
)

@Composable
private fun rememberAppEditorTree(chat: ChatViewModel?): AppEditorTree {
    val view by (chat?.view ?: remember { MutableStateFlow<SessionTree.ChatView?>(null) }).collectAsStateWithLifecycle()
    val sessions by (chat?.tree ?: remember { MutableStateFlow(emptyList<SessionEntity>()) }).collectAsStateWithLifecycle()
    val messages by (chat?.messages ?: remember { MutableStateFlow(emptyList<SessionTree.Message>()) }).collectAsStateWithLifecycle()
    val resultCards by (chat?.resultCards ?: remember { MutableStateFlow(emptyList<SessionTree.Message>()) }).collectAsStateWithLifecycle()
    val results by (chat?.results ?: remember { MutableStateFlow(emptyList<com.exponential.app.domain.ResultsTab.Result>()) }).collectAsStateWithLifecycle()
    val pullRequests by (chat?.pullRequests ?: remember { MutableStateFlow(emptyList<PullRequestEntity>()) }).collectAsStateWithLifecycle()
    val teamPullRequests by (chat?.teamPullRequests ?: remember { MutableStateFlow(emptyList<PullRequestEntity>()) }).collectAsStateWithLifecycle()
    val pullRequestIssues by (chat?.pullRequestIssues ?: remember { MutableStateFlow(emptyList<PullRequestIssueEntity>()) }).collectAsStateWithLifecycle()
    val issues by (chat?.syncedIssues ?: remember { MutableStateFlow(emptyList<IssueEntity>()) }).collectAsStateWithLifecycle(emptyList())
    return AppEditorTree(view, sessions, messages, resultCards, results, pullRequests, teamPullRequests, pullRequestIssues, issues)
}

/** VAPP-177 / #FEED-239: the header's `…` = THE session screen menu
 *  ([entries], `sessionScreenMenu` of kind app) as THE Menu's bottom sheet
 *  titled by the app; [onPick] runs the picked entry. */
@Composable
private fun AppEditorMenu(
    title: String,
    /** #EXP-2999: Publish, naming the draft (null = no such row). */
    publishLabel: String?,
    entries: List<SessionScreen.MenuEntry>,
    onPick: (SessionScreen.MenuEntry) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    if (entries.isEmpty()) return
    Box {
        com.exponential.app.ui.components.PageHeaderCircle(
            ExpIcons.uiMore,
            "App actions",
            onClick = { open = true },
            modifier = Modifier.testTag(Apps.TestIds.MENU),
        )
    }
    if (open) {
        ChatMenuSheet(
            title = title,
            onDismiss = { open = false },
            testTag = "app-menu-sheet",
            items = com.exponential.app.ui.chat.sessionScreenMenuItems(SessionScreen.Kind.App, entries) { entry ->
                open = false
                onPick(entry)
            }.map { item ->
                // The capture walks' tags for the app's own entries.
                when (item.testTag) {
                    "${SessionScreen.TestIds.MENU}-publish" -> item.copy(label = publishLabel ?: item.label, testTag = Apps.TestIds.PUBLISH)
                    "${SessionScreen.TestIds.MENU}-export" -> item.copy(testTag = "app-editor-export")
                    "${SessionScreen.TestIds.MENU}-delete" -> item.copy(testTag = "app-editor-delete")
                    else -> item
                }
            },
        )
    }
}

/** THE preview frame: the viewing banner (which version, the way
 *  back, then Publish and Restore naming it), then
 *  the package's first template through the app host, or the empty state. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AppPreviewPane(
    appIcon: ImageVector,
    envelopeJson: String?,
    viewing: Int?,
    /** The version on screen (0 = none). */
    shown: Int,
    grants: Boolean,
    canPublish: Boolean,
    canRestore: Boolean,
    publishing: Int?,
    onPublish: (Int) -> Unit,
    restoring: Boolean,
    onRestore: (Int) -> Unit,
    onExit: () -> Unit,
    onOpenTeamSettings: (teamId: String, section: String) -> Unit,
    appId: String,
    teamId: String?,
    me: String?,
    readOnly: Boolean,
    migrateFrom: String? = null,
    screen: AppEditorViewModel.ScreenRequest,
    onScreen: (screen: String, params: Map<String, String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (viewing != null) {
            val shape = RoundedCornerShape(GlassTokens.RowRadius)
            // #EXP-2999: which version, the way back, then what can be done with it.
            Column(
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier
                    .fillMaxWidth()
                    .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
                    .padding(horizontal = 12.dp, vertical = 8.dp)
                    .testTag(Apps.TestIds.VIEWING),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(
                        ExpIcons.uiHistory,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        modifier = Modifier.size(16.dp),
                    )
                    Text(
                        Apps.viewing(viewing),
                        fontWeight = FontWeight.Medium,
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    GhostLabel(Apps.Copy.EXIT_PREVIEW, Apps.TestIds.EXIT_PREVIEW, onExit)
                }
                if (canPublish || canRestore) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (canPublish) {
                            // #EXP-2429: not primary; the screen's one primary is the header's Publish (×4).
                            GlassPill(Apps.publishLabel(viewing), size = PillSize.Sm, onClick = { onPublish(viewing) }, enabled = publishing == null, modifier = Modifier.testTag("app-viewing-publish"))
                        }
                        if (canRestore) {
                            GlassPill(Apps.restoreLabel(viewing), size = PillSize.Sm, onClick = { onRestore(viewing) }, enabled = !restoring, modifier = Modifier.testTag("app-restore"))
                        }
                    }
                }
            }
        }
        val shape = RoundedCornerShape(Apps.Preview.RADIUS.dp)
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .clip(shape)
                .background(MaterialTheme.colorScheme.background, shape)
                .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
                .testTag(Apps.TestIds.PREVIEW),
        ) {
            val pkg = envelopeJson
            if (pkg != null) {
                // A new package = a new host (the key): every synced upsert
                // repaints; the screen request outlives it (VAPP-218).
                androidx.compose.runtime.key(pkg, viewing, migrateFrom) {
                    AppPackageSurface(pkg, appIcon, onOpenTeamSettings, appId, teamId, me, grants = grants, readOnly = readOnly, migrateFrom = migrateFrom, screen = screen, onScreen = onScreen, needsUpdate = Apps.needsUpdateLabel(shown))
                }
            } else {
                EmptyState(
                    title = Apps.Copy.PREVIEW_EMPTY,
                    icon = ExpIcons.navApps,
                    size = EmptyStateSize.Page,
                    modifier = Modifier.align(Alignment.Center),
                )
            }
        }
    }
}

/** #VAPP-324: one format 7 ENVELOPE on the app host: projected
 *  ([AppExpress.project]) to its marked view, painted by [AppPackageView];
 *  a refused envelope (not format 7) = the page-size `copy.needsUpdate`. */
@Composable
internal fun AppPackageSurface(
    envelopeJson: String,
    appIcon: ImageVector,
    onOpenTeamSettings: (teamId: String, section: String) -> Unit,
    appId: String,
    teamId: String?,
    me: String?,
    grants: Boolean,
    readOnly: Boolean,
    migrateFrom: String? = null,
    screen: AppEditorViewModel.ScreenRequest,
    onScreen: (screen: String, params: Map<String, String>) -> Unit,
    onNavigate: AppScreenNavigate? = null,
    /** #EXP-2999: the editor names the version it could not paint. */
    needsUpdate: String = Apps.Copy.NEEDS_UPDATE,
) {
    val projection = remember(envelopeJson) { AppExpress.project(envelopeJson) }
    val projected = projection.getOrNull()
    if (projected == null) {
        LaunchedEffect(envelopeJson) {
            Log.w("AppHost", "app $appId: the format 7 envelope was refused: ${projection.exceptionOrNull()?.message}")
        }
        AppNeedsUpdate(appIcon, needsUpdate)
        return
    }
    AppPackageView(projected.viewJson, appIcon, onOpenTeamSettings, appId, teamId, me, grants, readOnly, migrateFrom, screen, onScreen, onNavigate, express = projected, needsUpdate = needsUpdate)
}

/** The page-size `copy.needsUpdate` (#VAPP-251). */
@Composable
private fun AppNeedsUpdate(appIcon: ImageVector, title: String) {
    Box(Modifier.fillMaxSize()) {
        EmptyState(
            title = title,
            icon = appIcon,
            size = EmptyStateSize.Page,
            modifier = Modifier.align(Alignment.Center),
        )
    }
}

/** `app_navigate` in the run view: the screen on show and the asked one,
 *  each its template and params as resolved. */
internal typealias AppScreenNavigate = (shown: Pair<String, Map<String, String>>, target: Pair<String, Map<String, String>>) -> Unit

/** One package on the app host (`applyTemplate`): its default template
 *  (`Apps.previewTemplate`), or with `screens` (VAPP-218) the resolved
 *  screen's template with `{params}`, the phone tab bar under it (phones
 *  always take `Apps.screenShell`'s bar). #VAPP-251: a package the host
 *  refuses (applied, no surface) = the page-size `copy.needsUpdate` alone;
 *  the validator's issues go to the log. */
@Composable
internal fun AppPackageView(
    packageJson: String,
    appIcon: ImageVector,
    onOpenTeamSettings: (teamId: String, section: String) -> Unit,
    appId: String,
    teamId: String?,
    me: String?,
    grants: Boolean,
    readOnly: Boolean,
    migrateFrom: String? = null,
    screen: AppEditorViewModel.ScreenRequest,
    onScreen: (screen: String, params: Map<String, String>) -> Unit,
    onNavigate: AppScreenNavigate? = null,
    express: AppExpress.Projected? = null,
    needsUpdate: String = Apps.Copy.NEEDS_UPDATE,
) {
    val parsed = remember(packageJson) { runCatching { JsonValue.parse(packageJson) }.getOrNull() }
    val packageId = parsed?.get("id")?.string
    // #EXP-1674: the bar paints the navigation's; a `nav: false` screen opens by link.
    val screens = remember(parsed) { parsed?.let(Screens::nav).orEmpty() }
    val resolved = remember(parsed, screen) { parsed?.let { Screens.resolve(it, screen.screen, screen.params) } }
    val shell = Apps.screenShell(screens.size, phone = true)
    val templateId = resolved?.screen ?: parsed?.get("templates")?.obj?.keys?.let { Apps.previewTemplate(it) }
    val consent = remember { AppConsentGate() }
    // #VAPP-230: the upstream reads' answers (the "Connect <server>" banners).
    val upstreams = remember { AppUpstreamAnswers() }
    val latestScreen by rememberUpdatedState(onScreen)
    // #FEED-421: the run view opens an `app_navigate` over the shown screen.
    val latestNavigate by rememberUpdatedState { target: NavigateTarget ->
        val next = parsed?.let { Screens.resolve(it, target.screen, target.params) }
        if (onNavigate == null || resolved == null || next == null) onScreen(target.screen, target.params)
        else onNavigate(resolved.screen to resolved.params, next.screen to next.params)
    }
    val navigateToScreen: (NavigateTarget) -> Boolean = remember {
        { target ->
            latestNavigate(target)
            true
        }
    }
    val host = rememberAppHost(
        packages = listOf(packageJson),
        consent = consent,
        appId = appId,
        teamId = teamId,
        me = me,
        theme = parsed?.get("theme"),
        grants = grants,
        readOnly = readOnly,
        upstreams = upstreams,
        migrateFrom = migrateFrom,
        navigate = if (screens.isEmpty()) null else navigateToScreen,
        express = express,
    )
    // #FEED-201: the bar's screens page like every phone tab strip (THE
    // pager, `TabPager`): each page opens its own surface on the host; a
    // detail screen (`nav: false`) stands alone.
    val paging = shell == Apps.ScreenShell.Bar && resolved != null && screens.any { it.screen == resolved.screen }
    val pageSurfaces = remember(host) { mutableStateMapOf<String, String>() }
    // A new screen = a fresh surface on a minted id (round 9 §1.4): the id is state.
    var surfaceId by remember(host) { mutableStateOf<String?>(null) }
    var asked by remember(host) { mutableStateOf(false) }
    LaunchedEffect(host, packageId, templateId, resolved, paging) {
        if (paging) return@LaunchedEffect
        if (packageId != null && templateId != null) {
            surfaceId = host.reopenSurface(surfaceId, Apps.Preview.SURFACE_ID, packageId, templateId, resolved?.data)
        }
        asked = true
    }
    val shownSurface = if (paging) pageSurfaces[resolved?.screen] else surfaceId
    val hasSurface = shownSurface?.let(host.surfaces::containsKey) == true
    val shownAsked = if (paging) resolved?.screen in pageSurfaces else asked
    if (Apps.surfaceState(hasPackage = true, applied = shownAsked, hasSurface = hasSurface) == Apps.SurfaceState.NeedsUpdate) {
        LaunchedEffect(packageJson) {
            val issues = runCatching { host.installPackage(packageJson) }.getOrNull()
            Log.w("AppHost", "app $appId: the package paints nothing: $issues")
        }
        AppNeedsUpdate(appIcon, needsUpdate)
        return
    }
    val banner: @Composable () -> Unit = {
        AppHostBanner(
            host,
            upstreams = upstreams,
            onConnect = teamId?.let { team -> { onOpenTeamSettings(team, com.exponential.app.domain.SettingsNav.MCP) } },
        )
    }
    Column(Modifier.fillMaxSize()) {
        if (paging && parsed != null && packageId != null) {
            TabPager(
                pages = screens.map { it.screen },
                selected = resolved!!.screen,
                onSelect = { latestScreen(it, emptyMap()) },
                key = { it },
                modifier = Modifier.weight(1f).fillMaxWidth(),
            ) { tab ->
                // The shown screen keeps its request's params; a neighbour opens with its own.
                val page = remember(parsed, tab, resolved) { if (tab == resolved.screen) resolved else Screens.resolve(parsed, tab, null) }
                LaunchedEffect(host, packageId, page) {
                    if (page != null) pageSurfaces[tab] = host.reopenSurface(pageSurfaces[tab], Apps.Preview.SURFACE_ID, packageId, page.screen, page.data)
                }
                AppScreenScroller(banner) { pageSurfaces[tab]?.let { HostSurface(host, it, Modifier.fillMaxWidth()) } }
            }
        } else {
            AppScreenScroller(banner, Modifier.weight(1f)) { surfaceId?.let { HostSurface(host, it, Modifier.fillMaxWidth()) } }
        }
        if (shell == Apps.ScreenShell.Bar) {
            PhoneTabCapsule(
                items = screens.map { s ->
                    PhoneTabItem(
                        key = s.screen,
                        label = s.title,
                        icon = s.icon?.let { ExpIcons.byConcept(it) ?: ExpIcons.byName(it) } ?: ExpIcons.uiIconPlaceholder,
                        testTag = "${Apps.TestIds.PREVIEW_SCREENS}-${s.screen}",
                    )
                },
                selected = resolved?.screen,
                onSelect = { latestScreen(it, emptyMap()) },
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(8.dp)
                    .testTag(Apps.TestIds.PREVIEW_SCREENS),
            )
        }
    }
    AppConsentCard(consent)
}

/** One screen's surface under the host banner, in its own scroller. */
@Composable
private fun AppScreenScroller(banner: @Composable () -> Unit, modifier: Modifier = Modifier, surface: @Composable () -> Unit) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(Apps.Preview.PADDING.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        banner()
        surface()
    }
}

/** VERSIONS (VAPP-177): ONE grouped list, newest first: the `v{n}` pill +
 *  the note over a muted `who · when`; eApps V1 (`Apps.versionRow`): the
 *  published row carries `Published`, the head row ahead of it `Current` +
 *  Publish, every other row a ghost Preview + Publish (write access only). */
@Composable
private fun AppVersionsList(
    versions: List<AppVersionEntity>,
    pointers: Apps.Versions,
    users: Map<String, UserEntity>,
    canWrite: Boolean,
    publishing: Int?,
    onPreview: (Int) -> Unit,
    onPublish: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier.testTag(Apps.TestIds.VERSIONS)) {
        if (versions.isEmpty()) {
            EmptyState(title = Apps.Copy.VERSIONS_EMPTY, icon = ExpIcons.uiHistory, size = EmptyStateSize.List)
            return@Column
        }
        val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
        Column(Modifier.fillMaxWidth().glassGroup()) {
            versions.forEachIndexed { index, version ->
                if (index > 0) GroupDivider()
                val number = version.number ?: 0
                val author = version.createdBy?.let { users[it] }
                val note = version.note?.trim()?.takeIf { it.isNotEmpty() }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag("${Apps.TestIds.VERSION_ROW}-$number")
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        // The pill and the note on ONE line over the caption (web, iOS).
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            GlassPill(Apps.versionLabel(number), size = PillSize.Sm)
                            Text(
                                note ?: Apps.Copy.NO_NOTE,
                                color = if (note == null) muted else MaterialTheme.colorScheme.onSurface,
                                fontWeight = FontWeight.Medium,
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Text(
                            listOfNotNull(
                                author?.let { userDisplayName(it, it.id) } ?: Apps.Copy.BY_AGENT,
                                version.createdAt?.let { relativeTime(it) }?.takeIf { it.isNotEmpty() },
                                // eApps R8 (apps.json `migrationCases`): the record sweep's line.
                                Apps.versionMigration(version.migrationState, version.migrationTotal ?: 0, version.migrationDone ?: 0, version.migrationError),
                            ).joinToString(" · "),
                            color = muted,
                            style = MaterialTheme.typography.labelSmall,
                            // The sweep's words sit after the author and time.
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    val kind = Apps.versionRow(pointers, number)
                    if (kind == Apps.VersionRowKind.PUBLISHED) {
                        GlassPill(Apps.Copy.PUBLISHED, size = PillSize.Sm)
                    } else {
                        if (kind == Apps.VersionRowKind.HEAD) {
                            GlassPill(Apps.Copy.HEAD, size = PillSize.Sm)
                        } else {
                            GhostLabel(Apps.Copy.PREVIEW, Apps.TestIds.VERSION_PREVIEW) { onPreview(number) }
                        }
                        if (canWrite) {
                            GlassPill(
                                Apps.publishLabel(number),
                                size = PillSize.Sm,
                                onClick = { onPublish(number) },
                                enabled = publishing == null,
                                modifier = Modifier.testTag(Apps.TestIds.VERSION_PUBLISH),
                            )
                        }
                    }
                }
            }
        }
    }
}

/** The phones' ghost button: the 12 sp medium label, full foreground. */
@Composable
private fun GhostLabel(label: String, testTag: String, onClick: () -> Unit) {
    Text(
        label,
        style = GlassPillDefaults.textStyle(PillSize.Sm),
        color = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier
            .clip(RoundedCornerShape(GlassTokens.RowRadius))
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 6.dp)
            .testTag(testTag),
    )
}

/** The chat pane: the editor session's own session view (once it exists),
 *  else the empty chat whose composer's first send opens it. */
@Composable
private fun AppChatPane(
    app: AppListEntry,
    rootId: String?,
    /** The editor session's chat ([AppEditorChat]); null = none yet. */
    chat: ChatViewModel?,
    padding: PaddingValues,
    viewModel: AppEditorViewModel,
    onOpenSession: (String) -> Unit,
    onOpenApp: (String) -> Unit = {},
) {
    if (rootId != null && chat != null) {
        AppEditorConversation(
            rootId = rootId,
            padding = padding,
            viewModel = viewModel,
            onOpenSession = onOpenSession,
        )
        return
    }
    val sending by viewModel.sending.collectAsStateWithLifecycle()
    val deviceId by viewModel.deviceId.collectAsStateWithLifecycle()
    // #FEED-204 / #EXP-1729: the "+" (apps.json EDITOR DEVICE, `editorHeader`).
    // This first composer takes text only, so Device, Account and Model are
    // its rows; the picks ride the first send.
    val editorDevice by viewModel.editorDevice.collectAsStateWithLifecycle()
    val runner by viewModel.editorRunner.collectAsStateWithLifecycle()
    var plusOpen by remember { mutableStateOf(false) }
    // VAPP-176: a DRAFT (no version yet) with an empty chat = THE START, its
    // composer focused on `draftPlaceholder`.
    val draft = Apps.isDraft(app.headVersion)
    // VAPP-234: the draft's "Start from a template" = the import sheet.
    var importing by rememberSaveable { mutableStateOf(false) }
    if (importing) {
        val apps: AppsViewModel = hiltViewModel()
        val busy by apps.busy.collectAsStateWithLifecycle()
        val failure by apps.failure.collectAsStateWithLifecycle()
        FailedActionToast(failure, onShown = apps::clearFailure)
        AppImportSheet(
            busy = busy,
            onDismiss = { importing = false },
            onValidate = apps::validateImport,
            onImport = { text, upstreamMappings -> apps.importApp(text, upstreamMappings) { id -> importing = false; onOpenApp(id) } },
            onTemplate = { template, includeRecords ->
                apps.importTemplate(template, includeRecords) { id -> importing = false; onOpenApp(id) }
            },
        )
    }
    // #FEED-219: the text is the ViewModel's synced `app:<id>` draft; the
    // field adopts it only on an outside rewrite (the store's CURRENT value,
    // never a trailing echo: EXP-1520).
    var text by remember { mutableStateOf(viewModel.composerText.value) }
    LaunchedEffect(viewModel) {
        viewModel.composerText.collect {
            val stored = viewModel.composerText.value
            if (stored != text) text = stored
        }
    }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val bottomInset = padding.calculateBottomPadding()
    val placeholder = when {
        deviceId == null -> Apps.Copy.NO_DEVICE
        draft -> Apps.Copy.DRAFT_PLACEHOLDER
        else -> Apps.Copy.COMPOSER_PLACEHOLDER
    }
    val composer: @Composable (modifier: Modifier, fieldModifier: Modifier, autoFocus: Boolean) -> Unit = { modifier, fieldModifier, autoFocus ->
        AppFirstComposer(
            text = text,
            onText = {
                text = it
                viewModel.setComposerText(it)
            },
            placeholder = placeholder,
            enabled = deviceId != null,
            sending = sending,
            autoFocus = autoFocus,
            onPlus = { plusOpen = true },
            onSend = { viewModel.send(text) {} },
            modifier = modifier,
            fieldModifier = fieldModifier,
        )
    }
    Box(
        modifier = Modifier
            .fillMaxSize()
            .consumeWindowInsets(PaddingValues(bottom = bottomInset))
            .imePadding()
            .testTag(Apps.TestIds.CHAT),
    ) {
        if (draft) {
            // #EXP-2999 (apps.json THE START): the question, the composer and
            // the starters in ONE column, centred while it fits and scrolling
            // above the keyboard.
            BoxWithConstraints(Modifier.padding(padding).fillMaxSize()) {
                Box(
                    contentAlignment = Alignment.Center,
                    modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).heightIn(min = maxHeight),
                ) {
                    AppStart(
                        enabled = deviceId != null && !sending,
                        onStart = { starter -> viewModel.send(starter) {} },
                        onFromTemplate = { importing = true },
                    ) {
                        composer(Modifier, Modifier, true)
                    }
                }
            }
        } else {
            EmptyState(
                title = Apps.Copy.CHAT_EMPTY,
                icon = ExpIcons.navApps,
                size = EmptyStateSize.List,
                modifier = Modifier.padding(padding).padding(horizontal = 24.dp).align(Alignment.Center),
            )
        }
        if (!draft) FloatingBarEdge(
            bottomInset = bottomInset,
            visible = !expanded,
            modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(bottom = bottomInset),
        ) {
            FloatingComposer(
                expanded = expanded,
                onExpandedChange = { expanded = it },
                placeholder = placeholder,
                hasDraft = text.isNotBlank(),
                capsuleTestTag = "app-composer-capsule",
                modifier = Modifier.testTag(Apps.TestIds.COMPOSER),
            ) {
                // One tap on the capsule opens AND focuses (a kept draft that
                // reopens the card by itself takes no keyboard).
                // Owner 2026-12-15 (composer-context-row.json): a running
                // chat draws no row under its box; device and login are
                // the + menu's Device › / Account ›.
                composer(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), fieldModifier, text.isBlank())
            }
        }
    }
    if (plusOpen) {
        val menu = editorDevice.composerDevice(viewModel::pickDevice)
        val account = runner.composerAccount(viewModel::pickAccount)
        val editorRows = setOf(ComposerMenuRowId.Device, ComposerMenuRowId.Account, ComposerMenuRowId.Model)
        ComposerPlusMenuSheet(
            layout = ComposerMenu.composerMenuLayout(
                ComposerMenuSurface.Session,
                ComposerMenuConditions(device = menu.devices.isNotEmpty(), account = account.options.isNotEmpty(), model = true),
            )
                .filter { it is ComposerMenuEntry.Row && it.id in editorRows },
            codex = runner.agent == "codex",
            effortValue = null,
            mcpValue = null,
            computerUse = false,
            canAttach = false,
            onRow = {},
            onComputerUseChange = {},
            onDismiss = { plusOpen = false },
            issuePage = {},
            values = mapOf(
                ComposerMenuRowId.Device to menu.label,
                ComposerMenuRowId.Account to runner.account?.email,
                ComposerMenuRowId.Model to runner.model.takeIf { it.isNotEmpty() }?.let(::modelLabel),
            ),
            pages = mapOf(
                ComposerMenuRowId.Device to { close ->
                    DevicePicker(
                        devices = menu.devices,
                        value = menu.value,
                        onChange = menu.onPick,
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
                // #EXP-1729 / #EXP-2782: THE launch composer's account picker
                // (each login with its usage).
                ComposerMenuRowId.Account to { close ->
                    AccountPicker(
                        options = account.options,
                        value = account.value,
                        onChange = account.onPick,
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
                ComposerMenuRowId.Model to { close ->
                    ModelPicker(
                        options = runner.modelOptions.map { ModelPickerOption(it, modelLabel(it)) },
                        value = runner.model,
                        onChange = viewModel::pickModel,
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
            ),
        )
    }
}

/** #EXP-1729: the Account › row's binding over the editor's runner picks. */
private fun AppEditorViewModel.EditorRunner.composerAccount(onPick: (String) -> Unit) = SessionComposerAccount(
    options = accountOptions.map { it.toPickerAccount() },
    value = account?.key,
    onPick = onPick,
)

/** #FEED-204: the Device › row's binding. */
private fun AppEditorViewModel.EditorDevice.composerDevice(onPick: (String) -> Unit) = SessionComposerDevice(
    devices = rows,
    value = choice.deviceId,
    onPick = onPick,
)

/** The composer of an editor without a session (THE START's and the floating
 *  one): text, the "+", Send. [autoFocus] opens it with the caret in it. */
@Composable
private fun AppFirstComposer(
    text: String,
    onText: (String) -> Unit,
    placeholder: String,
    enabled: Boolean,
    sending: Boolean,
    autoFocus: Boolean,
    onPlus: () -> Unit,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    fieldModifier: Modifier = Modifier,
) {
    val focus = remember { FocusRequester() }
    var focused by remember { mutableStateOf(false) }
    if (autoFocus && enabled) {
        LaunchedEffect(Unit) {
            // requestFocus on an unplaced node no-ops: retry until it lands.
            var attempts = 0
            while (attempts < 10 && !focused) {
                runCatching { focus.requestFocus() }
                withFrameNanos { }
                attempts++
            }
        }
    }
    GlassComposer(
        modifier = modifier,
        // #NEW-137 / #EXP-1762: the app editor's composer IS the
        // session composer (apps.json): the flat one-line card.
        flat = true,
        tools = {
            ComposerToolButton(
                ExpIcons.uiAdd,
                contentDescription = ComposerMenu.PLUS_LABEL,
                onClick = onPlus,
                enabled = enabled,
                modifier = Modifier.testTag(ComposerMenu.PLUS_TEST_ID),
            )
        },
        submit = {
            ComposerSubmitButton(
                ExpIcons.uiSubmit,
                contentDescription = ChatUiCopy.SEND,
                onClick = onSend,
                enabled = text.isNotBlank() && enabled,
                sending = sending,
                modifier = Modifier.testTag("app-composer-submit"),
            )
        },
    ) {
        GlassTextField(
            value = text,
            onValueChange = onText,
            modifier = Modifier
                .fillMaxWidth()
                .testTag("app-composer-field")
                .focusRequester(focus)
                .onFocusChanged { focused = it.isFocused }
                .then(fieldModifier),
            placeholder = placeholder,
            enabled = enabled,
            maxLines = 8,
            bordered = false,
        )
    }
}

/** #EXP-2999 (apps.json THE START): a blank app before its first message:
 *  `starterTitle`, [composer], one pill per starter (a tap SENDS that text,
 *  disabled like the composer without a device), then the template pill. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AppStart(enabled: Boolean, onStart: (String) -> Unit, onFromTemplate: () -> Unit, composer: @Composable () -> Unit) {
    Column(
        verticalArrangement = Arrangement.spacedBy(16.dp),
        modifier = Modifier
            .widthIn(max = Apps.Start.MAX_WIDTH.dp)
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 24.dp)
            .testTag(Apps.TestIds.START),
    ) {
        Text(
            Apps.Copy.STARTER_TITLE,
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.semantics { heading() },
        )
        Box(Modifier.fillMaxWidth().testTag(Apps.TestIds.COMPOSER)) { composer() }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Apps.Copy.STARTERS.forEach { starter ->
                GlassPill(
                    starter,
                    onClick = { onStart(starter) },
                    enabled = enabled,
                    modifier = Modifier.testTag(Apps.TestIds.STARTER),
                )
            }
        }
        // VAPP-234: never disabled (an import needs no device).
        GlassPill(
            AppTemplates.Copy.FROM_TEMPLATE,
            onClick = onFromTemplate,
            modifier = Modifier.testTag(AppTemplates.TestIds.FROM_TEMPLATE),
        )
    }
}

/**
 * #EXP-1732: the editor session's Chat tab = the ROOT's own session view
 * ([com.exponential.app.ui.session.SessionPage]: its raw work + traces, its
 * cards, THE Dock and THE composer, its Device › row = the editor's pick-and-
 * move, #FEED-204 / #EXP-1738). The root's view model is shared by key with
 * the page.
 */
@Composable
private fun AppEditorConversation(
    rootId: String,
    padding: PaddingValues,
    viewModel: AppEditorViewModel,
    onOpenSession: (String) -> Unit,
) {
    val rootSession = hiltViewModel<AgentSessionViewModel, AgentSessionViewModel.Factory>(
        key = "session:$rootId",
    ) { factory -> factory.create(rootId) }
    // #FEED-204: an ended root's next send may go to another device.
    val editorDevice by viewModel.editorDevice.collectAsStateWithLifecycle()
    LaunchedEffect(rootSession, editorDevice.appMove) { rootSession.appMove = editorDevice.appMove }
    // #EXP-1729: an ENDED root's Account › / Model › = picks for its next
    // send (they ride the revive); a live root's rows are its own switches.
    val runner by viewModel.editorRunner.collectAsStateWithLifecycle()
    val rootRow by viewModel.root.collectAsStateWithLifecycle()
    val ended = rootRow?.isEnded == true
    LaunchedEffect(rootSession, ended, runner) {
        rootSession.appPicks = if (ended) {
            AgentSessionViewModel.AppPicks(
                account = runner.account?.let { com.exponential.app.domain.AccountOptions.pinnedAccount(it.id) },
                model = runner.model.takeIf { it.isNotEmpty() },
            )
        } else {
            null
        }
    }
    Box(Modifier.fillMaxSize().testTag(Apps.TestIds.CHAT)) {
        com.exponential.app.ui.session.SessionPage(
            sessionId = rootId,
            padding = padding,
            onOpenIssue = {},
            onOpenOrigin = { id, _ -> onOpenSession(id) },
            // #EXP-1738: a pick on a live root also moves it (the session
            // pin's request; a refusal = its toast).
            deviceMenu = editorDevice.composerDevice { picked ->
                viewModel.pickDevice(picked)
                if (viewModel.editing) rootSession.moveToDevice(picked)
            },
            accountMenu = if (ended) runner.composerAccount(viewModel::pickAccount) else null,
            modelMenu = if (ended) SessionComposerModel(runner.model, viewModel::pickModel) else null,
        )
    }
}

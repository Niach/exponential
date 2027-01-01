package com.exponential.app.ui.onboarding

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.api.SetupPerson
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.TeamRepo
import at.exponential.ui.primitives.ChoiceTile
import at.exponential.ui.primitives.ChoiceTiles
import at.exponential.ui.primitives.ChoiceTilesStyle
import at.exponential.ui.primitives.LocalPrimitiveTokens
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.domain.DevicesList
import com.exponential.app.domain.CloudDevice
import com.exponential.app.ui.gettingstarted.GettingStarted
import com.exponential.app.domain.TeamImage
import com.exponential.app.domain.TeamSetup
import com.exponential.app.domain.TeamSetup.Copy
import com.exponential.app.ui.apps.ArgsStore
import com.exponential.app.ui.components.BoardRepoField
import com.exponential.app.ui.components.ColorPicker
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.components.DeviceSetup
import com.exponential.app.ui.components.ExpCheckbox
import com.exponential.app.ui.components.ExponentialMark
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassSubmitButton
import com.exponential.app.ui.components.GlassSwitch
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.IconPicker
import com.exponential.app.ui.components.MemberAvatar
import com.exponential.app.ui.components.PageHeaderCircle
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.SubmitSize
import com.exponential.app.ui.components.TeamAvatar
import com.exponential.app.ui.components.TeamImageRow
import com.exponential.app.ui.components.TextFieldRow
import com.exponential.app.ui.components.deviceIcon
import com.exponential.app.ui.components.isCloudDevice
import com.exponential.app.ui.components.CloudStarter
import com.exponential.app.ui.components.LocalCloudDeviceSource
import com.exponential.app.ui.gettingstarted.GettingStartedViewModel
import com.exponential.app.ui.gettingstarted.stepIcon
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.parseColor
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.ExpMono
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassCard
import com.exponential.app.ui.theme.glassRow

/**
 * #EXP-2277 (team-setup.json): THE team setup flow ×4 (iOS `TeamSetupFlow`),
 * evolving the EXP-725 wizard. ONE full-screen frame for the first sign-up
 * ([OnboardingScreen]), a NEW TEAM (Teams `+`, the zero-team empty state)
 * and JOINING (an invite link): `Step n of N · Label` (the collapsed
 * Stepper), the step's card, the Back / Skip for now / primary row, the
 * signed-in footer. newTeam adds the Close: before the team exists it
 * returns ([onClose]), after it opens the new team ([onFinish]).
 */
@Composable
fun TeamSetupFlow(
    accountId: String,
    start: TeamSetupStart,
    onFinish: (teamId: String?) -> Unit,
    modifier: Modifier = Modifier,
    /** newTeam's Close before the team exists (null = no Close). */
    onClose: (() -> Unit)? = null,
    userEmail: String? = null,
    model: TeamSetupViewModel = hiltViewModel(key = "team-setup:$accountId:${start.entry.wire}:${start.inviteToken}"),
) {
    LaunchedEffect(accountId, start) { model.start(accountId, start) }
    FailedActionToast(model.failure, onShown = model::clearFailure)
    // The system back = the flow's Back while there is one (else the host's).
    androidx.activity.compose.BackHandler(enabled = model.canGoBack && !model.busy) { model.back() }
    val reduceMotion = LocalReduceMotion.current

    Box(
        modifier
            .fillMaxSize()
            .safeDrawingPadding()
            .imePadding()
            .testTag(TeamSetup.TestIds.FRAME),
        contentAlignment = Alignment.TopCenter,
    ) {
        // #EXP-2766: the step scrolls, its buttons stay pinned at the bottom
        // (one full-width primary within thumb reach on a phone).
        Column(Modifier.widthIn(max = TeamSetup.MAX_WIDTH.dp).fillMaxWidth().fillMaxHeight()) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(TeamSetup.PHONE_PADDING.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            val finish = { model.finish { onFinish(model.teamId) } }
            // #EXP-2372 (cloud-device.json `firstPrompt`): the cloud card's
            // first prompt stamps onboarding complete (as Open does), leaves
            // the wizard, then opens THE composer on the starter repository.
            val navigator = com.exponential.app.navigation.LocalEntityNavigator.current
            val firstPrompt = { starter: CloudStarter ->
                model.finish {
                    onFinish(model.teamId)
                    navigator.open(
                        com.exponential.app.navigation.EntityTarget.NewChat(starter.teamId, starter.repositoryId, starter.machineId),
                    )
                }
            }
            TopRow(model, onClose = onClose?.let { close -> { if (model.teamId == null) close() else finish() } })
            AnimatedContent(
                targetState = model.step,
                transitionSpec = {
                    val forward = model.steps.indexOf(targetState) >= model.steps.indexOf(initialState)
                    val direction = if (forward) {
                        AnimatedContentTransitionScope.SlideDirection.Start
                    } else {
                        AnimatedContentTransitionScope.SlideDirection.End
                    }
                    val spec = Motion.standard<IntOffset>(reduceMotion)
                    slideIntoContainer(direction, spec).plus(fadeIn(Motion.standard(reduceMotion)))
                        .togetherWith(slideOutOfContainer(direction, spec).plus(fadeOut(Motion.standard(reduceMotion))))
                },
                label = "team-setup-step",
            ) { step ->
                when (step) {
                    TeamSetup.Step.Welcome -> WelcomeStep(model)
                    TeamSetup.Step.Team -> TeamStep(model)
                    TeamSetup.Step.Board -> BoardStep(model)
                    TeamSetup.Step.People -> PeopleStep(model)
                    TeamSetup.Step.Devices -> DevicesStep(model, onFirstPrompt = firstPrompt)
                    TeamSetup.Step.Done -> DoneStep(model, onOpen = finish)
                    TeamSetup.Step.Join -> JoinStep(model)
                }
            }
            SignedInFooter(email = userEmail, onSignOut = model::signOut)
        }
        if (model.step != TeamSetup.Step.Welcome && model.step != TeamSetup.Step.Done) {
            Box(Modifier.padding(start = TeamSetup.PHONE_PADDING.dp, end = TeamSetup.PHONE_PADDING.dp, bottom = TeamSetup.PHONE_PADDING.dp)) {
                NavRow(model)
            }
        }
        }
    }
}

// ── Chrome ──

@Composable
private fun TopRow(model: TeamSetupViewModel, onClose: (() -> Unit)?) = TeamSetupTopRow(model.progress, onClose)

/** The progress line (leading) and newTeam's Close (trailing). */
@Composable
internal fun TeamSetupTopRow(progress: String?, onClose: (() -> Unit)?) {
    if (progress == null && onClose == null) return
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 32.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (progress != null) {
            Text(
                progress,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold),
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.testTag(TeamSetup.TestIds.STEPPER),
            )
        }
        Spacer(Modifier.weight(1f))
        if (onClose != null) {
            PageHeaderCircle(ExpIcons.uiClose, Copy.CLOSE, onClick = onClose, modifier = Modifier.testTag(TeamSetup.TestIds.CLOSE))
        }
    }
}

@Composable
private fun NavRow(model: TeamSetupViewModel) = TeamSetupNavRow(
    canGoBack = model.canGoBack,
    skippable = model.showSkip,
    showPrimary = model.showPrimary,
    primaryLabel = model.primaryLabel,
    primaryEnabled = model.primaryEnabled,
    busy = model.busy,
    onBack = model::back,
    onSkip = model::skip,
    onPrimary = model::primary,
)

/** Back (ghost, leading), Skip for now (ghost), the primary. */
@Composable
internal fun TeamSetupNavRow(
    canGoBack: Boolean,
    skippable: Boolean,
    showPrimary: Boolean,
    primaryLabel: String,
    primaryEnabled: Boolean,
    busy: Boolean,
    onBack: () -> Unit,
    onSkip: () -> Unit,
    onPrimary: () -> Unit,
) {
    val ink = MaterialTheme.colorScheme.onSurface
    // #EXP-2766 (phones): ONE full-width primary, Back and Skip for now as
    // ghost buttons in the row above it; every target at least 48 dp.
    // #EXP-2973: without a primary, Skip is that full-width button, outlined.
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (canGoBack || (skippable && showPrimary)) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                if (canGoBack) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .testTag(TeamSetup.TestIds.BACK)
                            .heightIn(min = 48.dp)
                            .clip(GlassTokens.ButtonShape)
                            .clickable(enabled = !busy, onClick = onBack)
                            .padding(horizontal = 12.dp),
                    ) {
                        Icon(ExpIcons.uiBack, contentDescription = null, tint = ink, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(Copy.BACK, style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.Medium), color = ink)
                    }
                }
                Spacer(Modifier.weight(1f))
                if (skippable && showPrimary) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .testTag(TeamSetup.TestIds.SKIP)
                            .heightIn(min = 48.dp)
                            .clip(GlassTokens.ButtonShape)
                            .clickable(enabled = !busy, onClick = onSkip)
                            .padding(horizontal = 12.dp),
                    ) {
                        Text(Copy.SKIP, style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.Medium), color = ink)
                    }
                }
            }
        }
        if (showPrimary) {
            GlassSubmitButton(
                label = primaryLabel,
                onClick = onPrimary,
                enabled = primaryEnabled,
                loading = busy,
                modifier = Modifier.fillMaxWidth().testTag(TeamSetup.TestIds.ADVANCE),
            )
        } else if (skippable) {
            GlassSubmitButton(
                label = Copy.SKIP,
                onClick = onSkip,
                enabled = !busy,
                outline = true,
                modifier = Modifier.fillMaxWidth().testTag(TeamSetup.TestIds.SKIP),
            )
        }
    }
}

/** A step's card: the title (left, semibold) over its content. */
@Composable
internal fun SetupCard(title: String, testTag: String = "", content: @Composable () -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .glassCard()
            .padding(16.dp)
            .then(if (testTag.isEmpty()) Modifier else Modifier.testTag(testTag)),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            title,
            style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold, fontSize = 18.sp),
            color = MaterialTheme.colorScheme.onSurface,
        )
        content()
    }
}

@Composable
private fun FieldLabel(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
        color = MaterialTheme.colorScheme.onSurface,
    )
}

@Composable
private fun Muted(text: String, modifier: Modifier = Modifier, lines: Int = 1) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        maxLines = lines,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier,
    )
}

@Composable
private fun Hairline() = HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeRow)

/** One list row: glyph (or [leading]), title, muted subtitle, trailing. */
@Composable
private fun SetupRow(
    title: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    subtitle: String? = null,
    /** #EXP-2873: [subtitle] is a signed-out device's line. */
    signedOut: Boolean = false,
    leading: (@Composable () -> Unit)? = null,
    onClick: (() -> Unit)? = null,
    /** Drawn right after the title on its line (a device's sandbox badge);
     *  it reports its own width through `onWidth`. */
    afterTitle: (@Composable (onWidth: (Dp) -> Unit) -> Unit)? = null,
    trailing: @Composable () -> Unit = {},
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        when {
            leading != null -> leading()
            icon != null -> Icon(
                icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                modifier = Modifier.size(16.dp),
            )
        }
        Column(Modifier.weight(1f)) {
            if (afterTitle == null) {
                Text(
                    title,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            } else {
                // Web `devices-step.tsx`: the badge never truncates. On a
                // compact width (< COMPACT_WIDTH) it ALWAYS sits on its own line
                // under the name, every row alike; wider, it follows the name,
                // which truncates first. A surface has no intrinsic width, so
                // the badge's box takes the line's rest and reports its
                // laid-out width (BADGE_GUESS until then).
                val compact = LocalConfiguration.current.screenWidthDp.dp < COMPACT_WIDTH
                val name = @Composable { modifier: Modifier ->
                    Text(
                        title,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                        // Compact: the full name, wrapping, never truncated.
                        maxLines = if (compact) Int.MAX_VALUE else 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = modifier,
                    )
                }
                if (compact) {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        name(Modifier)
                        Box(Modifier.fillMaxWidth()) { afterTitle {} }
                    }
                } else {
                    var badgeWidth by remember { mutableStateOf(BADGE_GUESS) }
                    BoxWithConstraints {
                        val nameMax = (maxWidth - badgeWidth - 8.dp).coerceAtLeast(0.dp)
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            name(Modifier.widthIn(max = nameMax))
                            Box(Modifier.weight(1f)) { afterTitle { badgeWidth = it } }
                        }
                    }
                }
            }
            subtitle?.let { if (signedOut) com.exponential.app.ui.components.DeviceSignedOutLine(it) else Muted(it) }
        }
        trailing()
    }
}

@Composable
private fun Chevron() = Icon(
    ExpIcons.uiChevronRight,
    contentDescription = null,
    tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
    modifier = Modifier.size(14.dp),
)

// ── Welcome ──

@Composable
private fun WelcomeStep(model: TeamSetupViewModel) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = 32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        ExponentialMark(size = 48.dp)
        Text(
            Copy.Welcome.TITLE,
            style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center,
        )
        Column(Modifier.fillMaxWidth()) {
            SetupRow(
                Copy.Welcome.CREATE,
                icon = ExpIcons.uiAdd,
                subtitle = Copy.Welcome.CREATE_HINT,
                onClick = model::chooseCreate,
                modifier = Modifier.testTag("team-setup-create"),
            ) { Chevron() }
            Hairline()
            SetupRow(
                Copy.Welcome.JOIN,
                icon = ExpIcons.uiLink,
                subtitle = Copy.Welcome.JOIN_HINT,
                onClick = model::chooseJoin,
                modifier = Modifier.testTag("team-setup-join"),
            ) { Chevron() }
        }
    }
}

// ── Team ──

@Composable
private fun TeamStep(model: TeamSetupViewModel) {
    val pick: (Uri?) -> Unit = { uri -> if (uri != null) model.teamImage = uri }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia(), pick)
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument(), pick)
    SetupCard(
        title = if (model.entry == TeamSetup.Entry.NewTeam) Copy.Team.NEW_TITLE else Copy.Team.TITLE,
        testTag = "onboarding-team-step",
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            FieldLabel(Copy.Team.NAME)
            GlassTextField(
                value = model.teamName,
                onValueChange = { model.teamName = it },
                singleLine = true,
                placeholder = Copy.Team.NAME_PLACEHOLDER,
                enabled = !model.busy,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Done),
                modifier = Modifier.fillMaxWidth().testTag("team-setup-name"),
            )
            FieldError(model.teamError)
            Muted(model.slugPreview)
        }
        TeamImageRow(
            iconUrl = null,
            preview = model.teamImage,
            markSize = TeamSetup.MARK_SIZE.dp,
            inset = 0.dp,
            enabled = !model.busy,
            onPickPhoto = { photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
            onPickFile = { filePicker.launch(TeamImage.Upload.ACCEPT.toTypedArray()) },
            onRemove = { model.teamImage = null },
        )
        val source = model.sourceTeamName
        if (model.offersCopyFrom && source != null) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    FieldLabel(Copy.team(Copy.Team.COPY_FROM, source))
                    Muted(Copy.Team.COPY_FROM_HINT, lines = 3)
                }
                GlassSwitch(
                    checked = model.copyFrom,
                    onCheckedChange = { model.copyFrom = it },
                    modifier = Modifier.testTag("team-setup-copy-from"),
                )
            }
        }
    }
}

// ── Board ──

@Composable
private fun BoardStep(model: TeamSetupViewModel) {
    val accountId = model.accountId
    val teamId = model.teamId
    val board = model.board
    BoardStepCard(
        board = board,
        boardError = model.boardError,
        onNameChange = model::onBoardNameChange,
        onPrefixChange = model::onBoardPrefixChange,
        linked = model.linkedRepositories,
        choice = model.repoChoice,
        onChoose = { model.repoChoice = it },
    ) {
        if (accountId != null && teamId != null) {
            BoardRepoField(
                accountId = accountId,
                teamId = teamId,
                repos = model.repos,
                loading = model.reposLoading,
                selection = board.repository,
                onSelect = { board.selectRepository(it) },
                branch = board.branch,
                onBranchChange = { board.branch = it },
            )
        }
    }
}

/** The board step's card, state hoisted ([github] = the GitHub picker, shown while that choice is picked). */
@Composable
internal fun BoardStepCard(
    board: CreateBoardFormState,
    boardError: String?,
    onNameChange: (String) -> Unit,
    onPrefixChange: (String) -> Unit,
    linked: List<TeamRepo>,
    choice: TeamSetupViewModel.RepoChoice,
    onChoose: (TeamSetupViewModel.RepoChoice) -> Unit,
    github: @Composable () -> Unit,
) {
    SetupCard(title = Copy.Board.TITLE, testTag = "onboarding-board-step") {
        // EXP-862 (#EXP-2349: ONE group ×4, web `BoardIdentityRow` +
        // `BoardPrefixField`): the identity row (glyph, colour, the
        // unlabelled name), a hairline, then the Prefix row. #EXP-2502 (one
        // card level): the rows are the step card's, no group frame.
        Column(Modifier.fillMaxWidth()) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().padding(start = 12.dp, top = 6.dp, bottom = 6.dp),
            ) {
                IconPicker(selected = board.iconName, onSelect = { board.iconName = it }, accentColor = parseColor(board.color))
                ColorPicker(selected = board.color, onSelect = { board.color = it })
                GlassTextField(
                    value = board.name,
                    onValueChange = onNameChange,
                    placeholder = "Name",
                    singleLine = true,
                    bordered = false,
                    containerColor = Color.Transparent,
                    modifier = Modifier.weight(1f).testTag("team-setup-board-name"),
                )
            }
            Hairline()
            TextFieldRow(
                label = "Prefix",
                value = board.prefix,
                onValueChange = onPrefixChange,
                placeholder = "API",
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters),
                textStyle = TextStyle(fontFamily = ExpMono),
            )
        }
        FieldError(boardError)
        FieldLabel(Copy.Board.REPO)
        RepoChoiceTiles(linked = linked, choice = choice, hostedName = TeamSetup.slugPreview(board.name), onChoose = onChoose)
        if (choice == TeamSetupViewModel.RepoChoice.Github) github()
    }
}

/**
 * #EXP-2766 (team-setup.json BOARD, phones): the repository choice as ONE
 * column of the catalog's `ChoiceTiles` (the New › Repository page's
 * control): a whole-row target per option, the picked one ringed. The new
 * hosted repository shows the name it will get.
 */
@Composable
internal fun RepoChoiceTiles(
    linked: List<TeamRepo>,
    choice: TeamSetupViewModel.RepoChoice,
    hostedName: String,
    onChoose: (TeamSetupViewModel.RepoChoice) -> Unit,
) {
    val options: List<Pair<TeamSetupViewModel.RepoChoice, ChoiceTile>> =
        linked.map { repo ->
            TeamSetupViewModel.RepoChoice.Use(repo.id) to
                ChoiceTile(Copy.fill(Copy.Board.REPO_USE, "repository" to repo.fullName), hasPicture = false, testTag = "team-setup-repo-use-${repo.id}")
        } + listOf(
            TeamSetupViewModel.RepoChoice.Hosted to ChoiceTile(Copy.Board.REPO_HOSTED, hostedName, hasPicture = false, testTag = "team-setup-repo-hosted"),
            TeamSetupViewModel.RepoChoice.Github to ChoiceTile(Copy.Board.REPO_GITHUB, hasPicture = false, testTag = "team-setup-repo-github"),
            TeamSetupViewModel.RepoChoice.NoCode to ChoiceTile(Copy.Board.REPO_NONE, hasPicture = false, testTag = "team-setup-repo-none"),
        )
    ChoiceTiles(
        tiles = options.map { it.second },
        selected = setOf(options.indexOfFirst { it.first == choice }).filter { it >= 0 }.toSet(),
        onToggle = { index -> onChoose(options[index].first) },
        style = ChoiceTilesStyle.default(LocalPrimitiveTokens.current).copy(
            columns = 1,
            padding = 14.dp,
            labelSize = 16.sp,
            labelLineHeight = 22.sp,
            descriptionSize = 13.sp,
            descriptionLineHeight = 18.sp,
            descriptionGap = 2.dp,
        ),
        modifier = Modifier.testTag("team-setup-repo"),
    )
}

// ── People ──

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PeopleStep(model: TeamSetupViewModel) {
    val clipboard = LocalClipboardManager.current
    SetupCard(title = Copy.People.TITLE, testTag = "onboarding-invite-step") {
        FieldLabel(Copy.People.EMAILS)
        // The catalog ChipInput: removable chips, then the field (comma,
        // space or return adds).
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 40.dp)
                .glassRow()
                .padding(horizontal = 10.dp, vertical = 8.dp),
        ) {
            model.emails.forEach { email ->
                val failed = model.emailErrors[email] != null
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    modifier = Modifier
                        .background(GlassTokens.RowFillActive, CircleShape)
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                ) {
                    Text(
                        email,
                        style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                        color = if (failed) DesignTokens.Semantic.Red else MaterialTheme.colorScheme.onSurface,
                    )
                    Icon(
                        ExpIcons.uiClose,
                        contentDescription = "Remove $email",
                        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        modifier = Modifier.size(12.dp).clickable { model.removeEmail(email) },
                    )
                }
            }
            val style = MaterialTheme.typography.bodyMedium.copy(color = MaterialTheme.colorScheme.onSurface)
            BasicTextField(
                value = model.emailText,
                onValueChange = model::onEmailText,
                singleLine = true,
                textStyle = style,
                cursorBrush = SolidColor(MaterialTheme.colorScheme.onSurface),
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Email,
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { model.commitEmailText() }),
                modifier = Modifier.widthIn(min = 140.dp).padding(vertical = 2.dp).testTag("team-setup-emails"),
                decorationBox = { inner ->
                    Box {
                        if (model.emailText.isEmpty() && model.emails.isEmpty()) {
                            Text(
                                Copy.People.EMAILS_PLACEHOLDER,
                                style = style,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                        inner()
                    }
                },
            )
        }
        model.emails.forEach { email ->
            model.emailErrors[email]?.let { FieldError("$email: $it") }
        }
        if (model.suggestions.isNotEmpty()) {
            Column {
                SectionHeader(Copy.People.SUGGESTIONS)
                model.suggestions.forEachIndexed { index, person ->
                    if (index > 0) Hairline()
                    Suggestion(person, ticked = person.userId in model.tickedPeople) { model.togglePerson(person.userId) }
                }
            }
        }
        Hairline()
        SetupRow(Copy.People.LINK, icon = ExpIcons.uiLink, subtitle = model.inviteUrl) {
            GlassPill(
                if (model.linkCopied) Copy.People.COPIED else Copy.People.COPY,
                size = PillSize.Sm,
                onClick = { model.inviteLink { clipboard.setText(AnnotatedString(it)) } },
                modifier = Modifier.testTag("team-setup-copy-link"),
            )
        }
    }
}

@Composable
private fun Suggestion(person: SetupPerson, ticked: Boolean, onToggle: () -> Unit) {
    SetupRow(
        person.name,
        subtitle = person.teams.joinToString(", "),
        leading = { MemberAvatar(imageUrl = person.image, nameOrEmail = person.name, userId = person.userId, size = 24.dp) },
        onClick = onToggle,
        modifier = Modifier.testTag("team-setup-person-${person.userId}"),
    ) { ExpCheckbox(checked = ticked) }
}

// ── Devices ──

@Composable
private fun DevicesStep(model: TeamSetupViewModel, onFirstPrompt: (CloudStarter) -> Unit) {
    val rows = model.deviceRows
    // #EXP-2372 (cloud-device.json `planCases`): THE plan step's seam for
    // #EXP-2286's Creem trial. Nothing offers a trial yet, so it draws nothing.
    val cloud = LocalCloudDeviceSource.current
    if (CloudDevice.planStep(entitled = cloud.entitlementTier != null, trialOffered = false)) {
        // #EXP-2286: the plan step goes here.
    }
    // first and join without own servers: the device-setup block.
    if (model.devicesLoaded && rows.isEmpty() && model.entry != TeamSetup.Entry.NewTeam) {
        SetupCard(title = Copy.Devices.TITLE, testTag = "onboarding-devices-step") {
            // The team the wizard set up = the cloud create's starter team.
            DeviceSetup(instanceOrigin = model.instanceOrigin, teamId = model.teamId, onFirstPrompt = onFirstPrompt)
        }
        return
    }
    SetupCard(title = Copy.team(Copy.Devices.SHARE_TITLE, model.result.team), testTag = "onboarding-devices-step") {
        if (!model.devicesLoaded) {
            SkeletonRows(dot = false)
        } else if (rows.isEmpty()) {
            Muted(Copy.Devices.NONE, lines = 3)
        }
        Column {
            rows.forEach { row -> model.device(row.deviceId)?.let { DeviceRow(row, it, model) } }
        }
        if (model.anyDeviceTicked) SandboxAlert()
    }
}

@Composable
private fun DeviceRow(row: TeamSetup.DeviceRow, device: SteerDevice, model: TeamSetupViewModel) {
    val badge = row.badge
    SetupRow(
        device.deviceLabel,
        icon = deviceIcon(device, isCloudDevice(device)),
        subtitle = DevicesList.signedOutLine(device.signedOut, device.isMine)
            ?: deviceSubtitle(device, com.exponential.app.ui.components.devicePresence(device).badge?.label),
        signedOut = device.signedOut,
        afterTitle = badge?.let { kind -> { onWidth -> SetupBadge(row.deviceId, kind, onWidth) } },
    ) {
        GlassSwitch(
            checked = row.checked,
            onCheckedChange = { model.setDevice(row.deviceId, it) },
            modifier = Modifier.testTag("team-setup-device-${row.deviceId}"),
        )
    }
}

/** Below this window width a device row's badge sits on its own line. */
private val COMPACT_WIDTH = 600.dp

/** A device row's badge width before its surface has laid it out. */
private val BADGE_GUESS = 112.dp

/** #EXP-2349 (team-setup.json DEVICES): the row's sandbox badge = THE
 *  catalog Badge (`outline`, no colour of its own), the shield when
 *  sandboxed, the `ui-warning` concept else; one line, never shrinking
 *  ([onWidth] = its laid-out width). Web
 *  `setupBadgeNode`, desktop `team_setup.rs`. */
@Composable
private fun SetupBadge(deviceId: String, kind: String, onWidth: (Dp) -> Unit) {
    val badge = DeviceSandbox.Badge(kind, warning = kind != DeviceSandbox.BADGE_SANDBOXED)
    val tree = com.exponential.app.ui.components.catalogBadgeTree("team-setup-badge-$deviceId", badge.text, com.exponential.app.ui.components.sandboxBadgeIcon(badge.warning))
    val handle = remember(deviceId) { CiSurfaceHandle() }
    CiSurface(
        surfaceId = "team-setup-badge-$deviceId",
        tree = tree,
        handle = handle,
        modifier = Modifier.testTag("device-sandbox-badge-$kind"),
    )
    // `passCount` first: the node index exists only after a layout pass, and
    // reading it subscribes this composable to the passes.
    val width = handle.model?.let { m -> m.passCount.let { m.indexOf("team-setup-badge-$deviceId-badge") }?.let { m.frame(it).width } } ?: 0f
    LaunchedEffect(width) { if (width > 0f) onWidth(width.dp) }
}

/** [cloudState] (#EXP-2369 `devicePresence`): a cloud device that is not
 *  running reads its state badge's label in place of Online/Offline. */
private fun deviceSubtitle(device: SteerDevice, cloudState: String? = null): String {
    val platform = when (device.platform) {
        "macos" -> "macOS"
        "linux" -> "Linux"
        "windows" -> "Windows"
        else -> device.platform?.replaceFirstChar { it.uppercase() }.orEmpty()
    }
    val kind = if (device.isServer) "$platform server".trim() else platform
    return listOf(kind, cloudState ?: if (device.online) "Online" else "Offline").filter { it.isNotEmpty() }.joinToString(" · ")
}

/** The sandbox notice: the info glyph, the title over the muted body.
 *  #EXP-2502 (one card level): an inline row of the step card, never a
 *  framed box (web `devices-step.tsx`, desktop `team_setup.rs`). */
@Composable
private fun SandboxAlert() {
    Row(
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Icon(ExpIcons.uiInfo, contentDescription = null, tint = DesignTokens.Semantic.Blue, modifier = Modifier.size(16.dp))
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            FieldLabel(Copy.Devices.SANDBOX_TITLE)
            Text(
                Copy.Devices.SANDBOX_BODY,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
        }
    }
}

// ── Done ──

@Composable
private fun DoneStep(model: TeamSetupViewModel, onOpen: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
                TeamAvatar(model.teamIconUrl, size = TeamSetup.MARK_SIZE.dp)
            }
            Text(
                Copy.team(Copy.Done.TITLE, model.result.team),
                style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.Bold),
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
            )
        }
        val rows = model.doneRows
        if (rows.isNotEmpty()) {
            Column {
                SectionHeader(Copy.Done.SET_UP)
                rows.forEachIndexed { index, row ->
                    if (index > 0) Hairline()
                    SetupRow(row.title, icon = ExpIcons.uiSuccess, subtitle = row.subtitle)
                }
            }
        }
        model.teamId?.let { teamId ->
            ArgsStore(ARG_TEAM, teamId) { NextRows(onOpen) }
        }
        GlassSubmitButton(
            label = Copy.team(Copy.Done.OPEN, model.result.team),
            onClick = onOpen,
            modifier = Modifier.fillMaxWidth().testTag(TeamSetup.TestIds.ADVANCE),
        )
    }
}

/** The next three NOT done Getting started rows. */
@Composable
private fun NextRows(onOpen: () -> Unit, viewModel: GettingStartedViewModel = hiltViewModel()) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val next = state.model?.entries.orEmpty().filter { !it.done }.take(3)
    if (next.isEmpty()) return
    Column {
        SectionHeader(Copy.Done.NEXT)
        next.forEachIndexed { index, entry ->
            if (index > 0) Hairline()
            SetupRow(GettingStarted.step(entry.key).title, icon = stepIcon(entry.key), onClick = onOpen) { Chevron() }
        }
    }
}

// ── Join ──

@Composable
private fun JoinStep(model: TeamSetupViewModel) {
    if (model.inviteToken == null) {
        SetupCard(title = Copy.Welcome.JOIN) {
            FieldLabel(Copy.Join.LINK)
            GlassTextField(
                value = model.joinLink,
                onValueChange = { model.joinLink = it },
                singleLine = true,
                placeholder = Copy.Join.LINK_PLACEHOLDER,
                enabled = !model.busy,
                // A token is neither a sentence nor a word: autocorrect breaks it.
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                modifier = Modifier.fillMaxWidth().testTag("team-setup-join-link"),
            )
            FieldError(model.joinError)
        }
        return
    }
    // The invite preview: the mark, `Join {team}`, who invited, the members.
    Column(
        modifier = Modifier.fillMaxWidth().glassCard().padding(20.dp).testTag("invite-accept-card"),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        val invite = model.invite
        val error = model.inviteError
        when {
            invite != null -> {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
                    TeamAvatar(invite.teamIconUrl, size = TeamSetup.MARK_SIZE.dp)
                }
                Text(
                    Copy.team(Copy.Join.TITLE, invite.teamName),
                    style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold),
                    color = MaterialTheme.colorScheme.onSurface,
                    textAlign = TextAlign.Center,
                )
                invite.inviterName?.let {
                    Text(
                        Copy.fill(Copy.Join.INVITED_BY, "inviter" to it),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                }
                if (invite.members.isNotEmpty()) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        invite.members.take(5).forEachIndexed { index, member ->
                            MemberAvatar(
                                imageUrl = member.image,
                                nameOrEmail = member.name,
                                userId = member.name,
                                size = 24.dp,
                                modifier = Modifier
                                    .offset(x = (-6 * index).dp)
                                    .border(1.5.dp, Color.Black.copy(alpha = 0.6f), CircleShape),
                            )
                        }
                        val more = (invite.memberCount ?: invite.members.size) - minOf(invite.members.size, 5)
                        if (more > 0) {
                            Text(
                                "+$more",
                                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                                modifier = Modifier.offset(x = (-6 * minOf(invite.members.size, 5) + 10).dp),
                            )
                        }
                    }
                }
                when {
                    model.inviteExpired -> JoinNotice(Copy.Join.EXPIRED)
                    model.inviteUsed -> JoinNotice(Copy.Join.USED)
                }
                FieldError(model.joinError)
            }
            error != null -> {
                Icon(ExpIcons.uiWarning, contentDescription = null, tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary))
                Text(
                    error,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    textAlign = TextAlign.Center,
                )
            }
            else -> SkeletonRows(dot = false)
        }
    }
}

@Composable
private fun JoinNotice(text: String) {
    val tone = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier.padding(top = 4.dp).testTag("team-setup-join-notice"),
    ) {
        Icon(ExpIcons.uiWarning, contentDescription = null, tint = tone, modifier = Modifier.size(16.dp))
        Text(text, style = MaterialTheme.typography.bodyMedium, color = tone)
    }
}

// ── Footer ──

/** Muted "Signed in as {email} · Sign out" under every step (web `SignedInFooter`). */
@Composable
internal fun SignedInFooter(email: String?, onSignOut: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
        modifier = Modifier.fillMaxWidth().padding(top = 8.dp).testTag("onboarding-signed-in-as"),
    ) {
        if (!email.isNullOrBlank()) {
            Text(
                Copy.fill(Copy.SIGNED_IN, "email" to email),
                style = MaterialTheme.typography.labelMedium,
                color = muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Text(" · ", style = MaterialTheme.typography.labelMedium, color = muted)
        }
        Text(
            Copy.SIGN_OUT,
            style = MaterialTheme.typography.labelMedium,
            color = muted,
            modifier = Modifier.clickable(onClick = onSignOut).padding(vertical = 8.dp),
        )
    }
}

/**
 * #EXP-2277: the pushed New team / Join a team route's body: the flow on the
 * signed-in account (the Teams page's `+` menu and its zero-team state).
 */
@Composable
fun TeamSetupRoute(
    entry: TeamSetup.Entry,
    sourceTeamId: String?,
    onClose: () -> Unit,
    onFinish: (teamId: String?) -> Unit,
) {
    val account = rememberSignedInAccount()
    val accountId by account.accountId.collectAsStateWithLifecycle()
    val email by account.userEmail.collectAsStateWithLifecycle()
    val start = androidx.compose.runtime.remember(entry, sourceTeamId) { TeamSetupStart(entry = entry, sourceTeamId = sourceTeamId) }
    accountId?.let { id ->
        TeamSetupFlow(
            accountId = id,
            start = start,
            onFinish = onFinish,
            onClose = onClose,
            userEmail = email,
        )
    }
}

package com.exponential.app.ui.gettingstarted

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import at.exponential.ui.primitives.DisclosureHeader
import com.exponential.app.navigation.EntityTarget
import com.exponential.app.navigation.LocalEntityNavigator
import com.exponential.app.ui.components.AddDeviceSheet
import com.exponential.app.ui.components.CodeBlock
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassSubmitButton
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassSheetDefaults
import com.exponential.app.ui.components.SubmitSize
import com.exponential.app.ui.components.InviteLinkCard
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionBand
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.onboarding.CreateBoardSheet
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

/** A later row's chevron emphasis (the fixture's "muted at 45%"). */
private const val LaterChevronAlpha = 0.45f

/**
 * EXP-1270 (EXP-1259 D6): THE Getting started block ×4 — a vertical path in
 * the list language: the group band (title, "N of M", the meter, Docs as a
 * ghost icon button) over flat hairline-divided rows. #EXP-2973: the work row
 * (the first session or issue), the open path steps, the ONE next of them
 * expanded (the active fill, its `why` and ONE outline button labelled
 * `cta`), the other open steps under Optional setup, plain with a quiet
 * chevron, then the done ones folded, muted with a green check (still
 * tappable: do it again). Rows are
 * at least `row.heightPhone` tall; the block is at most [maxWidth] wide (null
 * = the phone sheet's full width) and never scrolls sideways. Pure UI:
 * [onTarget] runs a row's target ([GettingStartedSection] binds them).
 */
@Composable
fun GettingStartedList(
    model: GettingStartedModel,
    onTarget: (GettingStartedTarget) -> Unit,
    onDocs: () -> Unit,
    modifier: Modifier = Modifier,
    /** The first session's or issue's title (null = not known: the label alone). */
    workTitle: String? = null,
    onOpenWork: () -> Unit = {},
    /** The block's side inset, so the band lines up with the page gutter. */
    contentPadding: PaddingValues = PaddingValues(0.dp),
    maxWidth: Dp? = GettingStartedCopy.MAX_WIDTH.dp,
) {
    var completedOpen by rememberSaveable { mutableStateOf(false) }
    Column(
        modifier = modifier
            .padding(contentPadding)
            .then(if (maxWidth != null) Modifier.widthIn(max = maxWidth) else Modifier)
            .fillMaxWidth()
            .testTag(GettingStartedCopy.BLOCK_TEST_ID),
    ) {
        SectionBand(
            contentPadding = PaddingValues(start = GettingStartedCopy.ROW_PADDING.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
        ) {
            Text(
                GettingStartedCopy.TITLE,
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
            )
            Spacer(Modifier.width(10.dp))
            // #EXP-2973: no count and no meter without a path.
            if (model.total > 0) {
                Text(
                    model.progress,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                )
                Spacer(Modifier.width(10.dp))
                ProgressMeter(
                    fraction = model.done.toFloat() / model.total,
                    modifier = Modifier.weight(1f, fill = false).width(GettingStartedCopy.METER.dp),
                )
            }
            Spacer(Modifier.weight(1f))
            CircleIconButton(
                ExpIcons.uiDocs,
                contentDescription = GettingStartedCopy.DOCS_LABEL,
                onClick = onDocs,
                modifier = Modifier.testTag(GettingStartedCopy.DOCS_TEST_ID),
                borderless = true,
                glyphSize = 16.dp,
            )
        }
        val groups = model.entries.groupBy { it.group }
        val optional = groups[GettingStartedGroup.Optional].orEmpty()
        val completed = groups[GettingStartedGroup.Done].orEmpty()
        model.work?.let { WorkRow(it, workTitle, onOpenWork) }
        groups[GettingStartedGroup.Path].orEmpty().forEach { entry ->
            RowDivider()
            val onClick = { onTarget(entry.target) }
            if (entry.next) NextRow(entry, onClick) else StepRow(entry, onClick)
        }
        if (optional.isNotEmpty()) {
            SectionHeader(
                GettingStartedCopy.OPTIONAL_LABEL,
                modifier = Modifier.padding(top = 4.dp).testTag(GettingStartedCopy.OPTIONAL_TEST_ID),
            )
            optional.forEachIndexed { index, entry ->
                if (index > 0) RowDivider()
                StepRow(entry) { onTarget(entry.target) }
            }
        }
        if (completed.isNotEmpty()) {
            RowDivider()
            DisclosureHeader(
                title = GettingStartedCopy.completed(completed.size),
                expanded = completedOpen,
                onToggle = { completedOpen = !completedOpen },
                titleStyle = MaterialTheme.typography.bodyLarge,
                titleColor = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                // The rows' icon column: the title starts under theirs.
                chevronSize = GettingStartedCopy.ROW_ICON.dp,
                spacing = 12.dp,
                height = GettingStartedCopy.ROW_HEIGHT_PHONE.dp,
                modifier = Modifier
                    .testTag(GettingStartedCopy.COMPLETED_TEST_ID)
                    .padding(horizontal = GettingStartedCopy.ROW_PADDING.dp),
            )
            if (completedOpen) {
                completed.forEach { entry ->
                    RowDivider()
                    StepRow(entry) { onTarget(entry.target) }
                }
            }
        }
    }
}

@Composable
private fun RowDivider() {
    HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeRow)
}

@Composable
private fun ProgressMeter(fraction: Float, modifier: Modifier = Modifier) {
    Box(
        modifier = modifier
            .height(4.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(GlassTokens.RowFillActive),
    ) {
        Box(
            Modifier
                .fillMaxHeight()
                .fillMaxWidth(fraction.coerceIn(0f, 1f))
                .background(MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)),
        )
    }
}

/** A done row (muted, a green check) or a later one (plain, a quiet chevron). */
@Composable
private fun StepRow(entry: GettingStartedEntry, onClick: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = GettingStartedCopy.ROW_HEIGHT_PHONE.dp)
            .clickable(onClick = onClick)
            .padding(horizontal = GettingStartedCopy.ROW_PADDING.dp)
            .testTag(GettingStartedCopy.rowTestId(entry.key)),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            stepIcon(entry.key),
            contentDescription = null,
            modifier = Modifier.size(GettingStartedCopy.ROW_ICON.dp),
            tint = if (entry.done) muted else MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Spacer(Modifier.width(12.dp))
        Text(
            GettingStarted.step(entry.key).title,
            style = MaterialTheme.typography.bodyLarge,
            color = if (entry.done) muted else MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(12.dp))
        if (entry.done) {
            Icon(
                ExpIcons.uiCheck,
                contentDescription = "Done",
                modifier = Modifier.size(16.dp),
                tint = DesignTokens.Semantic.Green,
            )
        } else {
            Icon(
                ExpIcons.uiChevronRight,
                contentDescription = null,
                modifier = Modifier.size(16.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = LaterChevronAlpha),
            )
        }
    }
}

/** THE expanded next row: the active fill, title + `Next`, the `why` and the `cta` button. */
@Composable
private fun NextRow(entry: GettingStartedEntry, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = GettingStartedCopy.ROW_HEIGHT_PHONE.dp)
            .background(GlassTokens.RowFillActive)
            .clickable(onClick = onClick)
            .padding(
                horizontal = GettingStartedCopy.ROW_PADDING.dp,
                vertical = GettingStartedCopy.ROW_EXPANDED_PADDING.dp,
            )
            .testTag(GettingStartedCopy.rowTestId(entry.key)),
        verticalAlignment = Alignment.Top,
    ) {
        Icon(
            stepIcon(entry.key),
            contentDescription = null,
            // Centred on the title's first line.
            modifier = Modifier.padding(top = 4.dp).size(GettingStartedCopy.ROW_ICON.dp),
            tint = MaterialTheme.colorScheme.onSurface,
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    GettingStarted.step(entry.key).title,
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = FontWeight.Medium,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(12.dp))
                GlassPill(GettingStartedCopy.NEXT_LABEL, size = PillSize.Sm)
            }
            Spacer(Modifier.height(2.dp))
            Text(
                GettingStartedCopy.why(entry.key),
                fontSize = 13.sp,
                lineHeight = 18.sp,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
            Spacer(Modifier.height(10.dp))
            GlassSubmitButton(
                GettingStartedCopy.cta(entry.key),
                onClick = onClick,
                size = SubmitSize.Small,
                // #EXP-2429: outline; the screen's one primary is its own.
                outline = true,
                modifier = Modifier.testTag(GettingStartedCopy.CTA_TEST_ID),
            )
        }
    }
}

/** #EXP-2973: the first session or issue: the green check, its title, the
 *  muted label and the ONE button that opens it (the next row's geometry). */
@Composable
private fun WorkRow(work: GettingStartedWork, title: String?, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(
                horizontal = GettingStartedCopy.ROW_PADDING.dp,
                vertical = GettingStartedCopy.ROW_EXPANDED_PADDING.dp,
            )
            .testTag(GettingStartedCopy.WORK_TEST_ID),
        verticalAlignment = Alignment.Top,
    ) {
        Icon(
            ExpIcons.uiCheck,
            contentDescription = null,
            // Centred on the title's first line.
            modifier = Modifier.padding(top = 4.dp).size(GettingStartedCopy.ROW_ICON.dp),
            tint = DesignTokens.Semantic.Green,
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                title ?: work.label,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (title != null) {
                Spacer(Modifier.height(2.dp))
                Text(
                    work.label,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
            Spacer(Modifier.height(10.dp))
            GlassSubmitButton(
                work.cta,
                onClick = onClick,
                size = SubmitSize.Small,
                outline = true,
                modifier = Modifier.testTag(GettingStartedCopy.CTA_TEST_ID),
            )
        }
    }
}

/** The step's concept glyph (`steps[].icon`). */
internal fun stepIcon(key: GettingStartedStepKey): ImageVector = when (key) {
    GettingStartedStepKey.Board -> ExpIcons.uiFolder
    GettingStartedStepKey.Issue -> ExpIcons.uiAdd
    GettingStartedStepKey.Repository -> ExpIcons.uiRepository
    GettingStartedStepKey.Github -> ExpIcons.uiGithub
    GettingStartedStepKey.Device -> ExpIcons.uiDevice
    GettingStartedStepKey.Push -> ExpIcons.scPush
    GettingStartedStepKey.Run -> ExpIcons.actionRun
    GettingStartedStepKey.Ci -> ExpIcons.navCi
    GettingStartedStepKey.Invite -> ExpIcons.uiInvite
    GettingStartedStepKey.Server -> ExpIcons.uiServer
    GettingStartedStepKey.Mcp -> ExpIcons.uiMcp
    GettingStartedStepKey.Widget -> ExpIcons.uiWidget
}

/**
 * The block WITH its targets bound, for every host (an empty board, the
 * Agent home with no board, the More row's sheet): create-board = the
 * create-board sheet, new-issue = the New composer's Issue tab, new-repository = New › Repository, push = the Push your
 * code sheet (one copyable [CodeBlock]), ci = the CI page, github = the web
 * connect page, add-device / add-server
 * = the ONE device-setup sheet, invite = the invite link, agent = [onOpenAgent]
 * (the Agent page with its composer focused). [onLeave] runs before a target
 * that opens a page of its own, so a sheet around the block closes and never
 * covers it. Renders nothing while loading or once complete.
 */
@Composable
fun GettingStartedSection(
    onOpenAgent: () -> Unit,
    modifier: Modifier = Modifier,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    maxWidth: Dp? = GettingStartedCopy.MAX_WIDTH.dp,
    onLeave: () -> Unit = {},
    viewModel: GettingStartedViewModel = hiltViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val teamId by viewModel.selectedTeamId.collectAsStateWithLifecycle()
    val origin by viewModel.instanceOrigin.collectAsStateWithLifecycle()
    val push by viewModel.pushCommands.collectAsStateWithLifecycle()
    val work by viewModel.work.collectAsStateWithLifecycle()
    val firstBoardId by viewModel.firstBoardId.collectAsStateWithLifecycle()
    val navigator = LocalEntityNavigator.current
    // #EXP-2175: `repositories.hasCode` is re-asked whenever the block
    // re-appears or the app comes back (the push happens in a terminal).
    LifecycleStartEffect(viewModel) {
        viewModel.refreshHasCode()
        onStopOrDispose { }
    }
    val context = LocalContext.current
    fun leaveFor(target: EntityTarget) {
        onLeave()
        navigator.open(target)
    }
    var sheet by remember { mutableStateOf<GettingStartedTarget?>(null) }
    val model = state.model
    if (state.visible && model != null) {
        GettingStartedList(
            model = model,
            onTarget = { target ->
                when (target) {
                    GettingStartedTarget.Agent -> {
                        onLeave()
                        onOpenAgent()
                    }
                    GettingStartedTarget.NewIssue -> leaveFor(EntityTarget.NewIssue(firstBoardId))
                    GettingStartedTarget.NewRepository -> teamId?.let { leaveFor(EntityTarget.NewRepository(it)) }
                    GettingStartedTarget.Ci -> leaveFor(EntityTarget.Ci)
                    // Phones open the web page for the GitHub step (the
                    // contract's phone target).
                    GettingStartedTarget.Github -> origin?.let {
                        context.startActivity(Intent(Intent.ACTION_VIEW, "$it/integrations/github?return=app".toUri()))
                    }
                    else -> sheet = target
                }
            },
            onDocs = {
                context.startActivity(Intent(Intent.ACTION_VIEW, GettingStartedCopy.DOCS_URL.toUri()))
            },
            modifier = modifier,
            contentPadding = contentPadding,
            maxWidth = maxWidth,
            workTitle = work?.title,
            onOpenWork = {
                work?.let { item ->
                    leaveFor(
                        when (item.kind) {
                            GettingStartedWork.Session -> EntityTarget.Session(item.id)
                            GettingStartedWork.Issue -> EntityTarget.Issue(item.id)
                        },
                    )
                }
            },
        )
    }
    when (sheet) {
        GettingStartedTarget.CreateBoard -> CreateBoardSheet(
            teamId = teamId,
            onCreated = { sheet = null },
            onDismiss = { sheet = null },
        )
        GettingStartedTarget.AddDevice, GettingStartedTarget.AddServer ->
            AddDeviceSheet(onDismiss = { sheet = null }, teamId = teamId)
        GettingStartedTarget.Push -> GlassSheet(
            title = GettingStartedCopy.PUSH_TITLE,
            onDismiss = { sheet = null },
        ) {
            CodeBlock(
                code = push.orEmpty(),
                title = GettingStartedCopy.PUSH_LANGUAGE,
                modifier = Modifier
                    .padding(horizontal = GlassSheetDefaults.HorizontalPadding)
                    .padding(bottom = 16.dp)
                    .testTag(GettingStartedCopy.PUSH_TEST_ID),
            )
        }
        GettingStartedTarget.Invite -> teamId?.let { id ->
            GlassSheet(title = GettingStarted.step(GettingStartedStepKey.Invite).title, onDismiss = { sheet = null }) {
                InviteLinkCard(
                    teamId = id,
                    modifier = Modifier.padding(horizontal = GlassSheetDefaults.HorizontalPadding),
                )
            }
        }
        else -> Unit
    }
}

/**
 * The phones' Getting started ENTRY's sheet (the More row): the same block,
 * full width, scrolling vertically in a bottom sheet.
 */
@Composable
fun GettingStartedSheet(onOpenAgent: () -> Unit, onDismiss: () -> Unit) {
    GlassSheet(title = null, onDismiss = onDismiss, modifier = Modifier.testTag("getting-started-sheet")) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            GettingStartedSection(
                onOpenAgent = onOpenAgent,
                maxWidth = null,
                onLeave = onDismiss,
            )
            Spacer(Modifier.height(8.dp))
        }
    }
}

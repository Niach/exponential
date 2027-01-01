package com.exponential.app.ui.apps

import android.net.Uri
import com.exponential.app.ui.theme.ExpMono
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import at.exponential.ui.ffi.validateRecordJson
import at.exponential.ui.json.JsonValue
import com.exponential.app.domain.AppRecords
import com.exponential.app.domain.AppRecords.CsvCopy
import com.exponential.app.domain.AppRecords.CsvImport
import com.exponential.app.domain.AppRecords.CsvTestIds
import com.exponential.app.domain.AppRecords.DataCopy
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.FieldError
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassSubmitButton
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.PickerRow
import com.exponential.app.ui.components.SectionBand
import com.exponential.app.ui.components.SectionBandTitleAlpha
import com.exponential.app.ui.components.SubmitSize
import com.exponential.app.ui.components.SheetHeight
import com.exponential.app.ui.components.SheetPrimaryAction
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// VAPP-228 (X2, fixtures/app-records.json `csvImport`; web
// `components/apps/app-csv-import-dialog.tsx`): the Data tab's CSV import on
// a phone, the app import sheet's pattern: paste or choose a CSV, map the
// columns onto the kind's fields (auto-matched; an OWNER's Author first),
// see the rows left out one by one with their issues (#EXP-2999; the eUI
// schema check appended to a row with none), then the first ready ones, then
// ONE `apps.records.batch` (`via: import`) of the ready rows; the toast's Undo
// deletes them again.

/** The Skip / Me option of a column picker. */
private const val NONE = ""

private val CSV_MIMES = arrayOf("text/csv", "text/comma-separated-values", "text/tab-separated-values", "text/plain")

/** The host's schema check (eUI `validateRecord`, the server's own) as
 *  `row {row}: {path}: {message}`; the core unavailable = no issues. */
private fun schemaIssues(schema: JsonValue?, record: AppRecords.CsvRecord): List<String> {
    if (schema == null) return emptyList()
    val out = runCatching { JsonValue.parse(validateRecordJson(schema.json, JsonValue.Obj(record.data).json)) }.getOrNull()
    return out?.array.orEmpty().map { issue ->
        CsvCopy.ISSUE.replace("{row}", record.row.toString())
            .replace("{field}", (issue["path"]?.string ?: "").removePrefix("/"))
            .replace("{message}", issue["message"]?.string ?: "")
    }
}

@Composable
fun AppCsvImportSheet(
    kind: String,
    schema: JsonValue?,
    viewModel: AppEditorViewModel,
    /** The text each kind's sheet held when it closed; an import drops its own. */
    texts: MutableMap<String, String>,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val me by viewModel.me.collectAsStateWithLifecycle()
    val role by viewModel.myRole.collectAsStateWithLifecycle()
    val options by viewModel.authorOptions.collectAsStateWithLifecycle()
    val users by viewModel.users.collectAsStateWithLifecycle()
    val busy by viewModel.csvImporting.collectAsStateWithLifecycle()
    val error by viewModel.csvError.collectAsStateWithLifecycle()
    val isOwner = role == com.exponential.app.domain.DomainContract.teamRoleOwner
    // An OWNER's team members for the Author column (null = no Author pick).
    val members = remember(isOwner, options, users) {
        if (!isOwner) null else options.map { AppRecords.CsvMember(it.id, users[it.id]?.name ?: "", users[it.id]?.email ?: "") }
    }

    // Plain remember: a pasted CSV may be far past the Binder limit for saved state.
    var field by remember { mutableStateOf(TextFieldValue(texts[kind].orEmpty())) }
    fun type(next: TextFieldValue) {
        field = next
        texts[kind] = next.text
    }
    val text = field.text
    val focus = remember { FocusRequester() }
    val scroll = rememberScrollState()
    var failure by remember { mutableStateOf<FailedAction?>(null) }
    FailedActionToast(failure, onShown = { failure = null })
    LaunchedEffect(Unit) { viewModel.clearCsvError() }

    val fields = remember(schema) { AppRecords.dataColumns(schema) }
    val required = remember(schema) { schema?.get("required")?.array.orEmpty().mapNotNull { it.string } }
    val table = remember(text) { AppRecords.csvParse(text) }
    // A new header = a new first pick.
    var mapping by remember(table.header, fields) { mutableStateOf(AppRecords.csvAutoMap(fields, table.header)) }
    var authorColumn by remember(table.header, members != null) { mutableStateOf(if (members != null) AppRecords.csvAuthorColumn(table.header) else null) }

    val records = remember(schema, table, mapping, authorColumn, members, me) {
        val author = if (members != null && me != null) AppRecords.CsvAuthor(authorColumn, me!!, members) else null
        AppRecords.csvRecords(schema, table.header, table.rows, mapping, author).map { record ->
            if (record.issues.isNotEmpty()) record
            else schemaIssues(schema, record).let { issues -> if (issues.isEmpty()) record else record.copy(issues = issues) }
        }
    }
    val ready = records.filter { it.issues.isEmpty() }
    val counts = AppRecords.csvCounts(records)
    val skipped = AppRecords.csvSkipped(records)
    // The mapping's fold (null = `csvMappingOpen` decides) and the skipped row on the card.
    var mappingFold by remember(table.header, fields) { mutableStateOf<Boolean?>(null) }
    val mappingOpen = mappingFold ?: AppRecords.csvMappingOpen(required, mapping)
    var skippedAt by remember(table.header, fields) { mutableIntStateOf(0) }
    val tooMany = records.size > CsvImport.MAX_ROWS

    val chooser = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            try {
                type(TextFieldValue(withContext(Dispatchers.IO) { readImportFile(context, uri) }))
                viewModel.clearCsvError()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                failure = FailedAction("open", "the file", t.message)
            }
        }
    }

    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)

    GlassSheet(
        title = CsvCopy.TITLE.replace("{kind}", kind),
        onDismiss = { if (!busy) onDismiss() },
        height = SheetHeight.Full,
        modifier = Modifier.testTag(CsvTestIds.DIALOG),
        primaryAction = SheetPrimaryAction(
            label = counts.action,
            onClick = {
                if (!tooMany && ready.isNotEmpty()) {
                    viewModel.importRecords(kind, ready) {
                        texts.remove(kind)
                        onDismiss()
                    }
                }
            },
            enabled = !tooMany && ready.isNotEmpty() && !busy,
            loading = busy,
            testTag = CsvTestIds.CONFIRM,
            note = counts.skipped,
            noteTestTag = CsvTestIds.SKIPPED_COUNT,
        ),
    ) {
        // Read in here: the sheet is its own window.
        val keyboard = LocalSoftwareKeyboardController.current
        Column(
            verticalArrangement = Arrangement.spacedBy(12.dp),
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(scroll)
                .padding(vertical = 4.dp),
        ) {
            Column(
                verticalArrangement = Arrangement.spacedBy(12.dp),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            ) {
                GlassTextField(
                    value = field,
                    onValueChange = {
                        if (it.text != field.text) viewModel.clearCsvError()
                        type(it)
                    },
                    placeholder = CsvCopy.PLACEHOLDER,
                    minLines = 6,
                    maxLines = 10,
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = ExpMono),
                    modifier = Modifier.fillMaxWidth().testTag(CsvTestIds.TEXT).focusRequester(focus),
                )
                Row {
                    // EXP-1676: web's outline `Button size="sm"` (h-8), not a chip.
                    GlassSubmitButton(
                        CsvCopy.CHOOSE_FILE,
                        onClick = { chooser.launch(CSV_MIMES) },
                        size = SubmitSize.Small,
                        outline = true,
                        modifier = Modifier.testTag(CsvTestIds.FILE),
                    )
                }
            }
            if (table.header.isNotEmpty()) {
                val header = table.header
                val columnOptions = header.indices.map { it.toString() }
                fun columnLabel(option: String, none: String): String = option.toIntOrNull()?.let { header.getOrNull(it) } ?: none
                Column(
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier.fillMaxWidth().testTag(CsvTestIds.MAP),
                ) {
                    Column {
                        SectionBand(
                            onClick = { mappingFold = !mappingOpen },
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            modifier = Modifier.padding(horizontal = 16.dp),
                        ) {
                            Icon(
                                if (mappingOpen) ExpIcons.uiChevronDown else ExpIcons.uiChevronRight,
                                contentDescription = if (mappingOpen) "Collapse" else "Expand",
                                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                                modifier = Modifier.size(16.dp),
                            )
                            Text(
                                CsvCopy.MAPPING,
                                style = MaterialTheme.typography.labelLarge,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = SectionBandTitleAlpha),
                                modifier = Modifier.weight(1f),
                            )
                            Text(fields.size.toString(), style = MaterialTheme.typography.labelMedium, color = muted)
                        }
                        if (mappingOpen) {
                            Spacer(Modifier.height(8.dp))
                            OptionGroup {
                                fields.forEachIndexed { index, name ->
                                    if (index > 0) GroupDivider()
                                    val selected = mapping[name]?.toString() ?: NONE
                                    PickerRow(
                                        label = name,
                                        value = columnLabel(selected, CsvCopy.SKIP),
                                        options = columnOptions + NONE,
                                        selected = selected,
                                        optionLabel = { columnLabel(it, CsvCopy.SKIP) },
                                        onSelect = { pick -> mapping = mapping + (name to pick.toIntOrNull()) },
                                        labelHint = if (name in required) null else DataCopy.OPTIONAL,
                                        modifier = Modifier.testTag("app-csv-field-$name"),
                                    )
                                }
                            }
                        }
                    }
                    if (members != null) {
                        OptionGroup {
                            val selected = authorColumn?.toString() ?: NONE
                            PickerRow(
                                label = DataCopy.AUTHOR,
                                value = columnLabel(selected, CsvCopy.ME),
                                options = listOf(NONE) + columnOptions,
                                selected = selected,
                                optionLabel = { columnLabel(it, CsvCopy.ME) },
                                onSelect = { authorColumn = it.toIntOrNull() },
                                modifier = Modifier.testTag(CsvTestIds.AUTHOR),
                            )
                        }
                    }
                }
            }
            if (text.isNotBlank() && records.isEmpty()) {
                Text(CsvCopy.NO_ROWS, color = muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 20.dp))
            }
            if (records.isNotEmpty()) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag(CsvTestIds.PREVIEW),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
                        val line = MaterialTheme.typography.bodyMedium
                        Text(counts.rows, style = line, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
                        Text(counts.ready, style = line, color = DesignTokens.Semantic.Green)
                        counts.skipped?.let { Text(it, style = line, color = MaterialTheme.colorScheme.error) }
                    }
                    if (skipped.isNotEmpty()) {
                        val step = skippedAt.coerceIn(0, skipped.lastIndex)
                        val record = skipped[step]
                        val source = table.rows.firstOrNull { it.row == record.row }
                        SkippedRowCard(
                            title = AppRecords.csvRowTitle(fields, record.data, source?.cells.orEmpty(), mapping),
                            record = record,
                            step = step,
                            total = skipped.size,
                            onStep = { skippedAt = it },
                            onEdit = {
                                // EDIT ROW: the row's own characters in the text,
                                // selected; the field scrolls to its selection.
                                if (source != null) {
                                    field = field.copy(selection = TextRange(source.start, source.end))
                                    focus.requestFocus()
                                    // A field that kept its focus brings no keyboard by itself.
                                    keyboard?.show()
                                    scope.launch { scroll.animateScrollTo(0) }
                                }
                            },
                        )
                    }
                    if (ready.isNotEmpty()) {
                        Column(Modifier.fillMaxWidth().glassGroup()) {
                            ready.take(CsvImport.PREVIEW_ROWS).forEachIndexed { index, record ->
                                if (index > 0) GroupDivider()
                                val title = fields.firstOrNull()?.let { AppRecords.cellText(record.data[it]) }.orEmpty()
                                val subtitle = fields.drop(1).map { AppRecords.cellText(record.data[it]) }.filter { it.isNotEmpty() }.joinToString(" · ")
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                                ) {
                                    Icon(ExpIcons.uiCheck, contentDescription = null, tint = DesignTokens.Semantic.Green, modifier = Modifier.size(16.dp))
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            title.ifEmpty { DataCopy.EMPTY_TITLE },
                                            fontWeight = if (title.isEmpty()) null else FontWeight.Medium,
                                            color = if (title.isEmpty()) muted else MaterialTheme.colorScheme.onSurface,
                                            style = MaterialTheme.typography.bodyMedium,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (subtitle.isNotEmpty()) {
                                            Text(subtitle, color = muted, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (tooMany) {
                        Text(
                            CsvCopy.TOO_MANY.replace("{max}", CsvImport.MAX_ROWS.toString()),
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(horizontal = 4.dp),
                        )
                    }
                }
            }
            FieldError(error, modifier = Modifier.padding(horizontal = 20.dp).testTag(CsvTestIds.ERROR))
            Spacer(Modifier.height(8.dp))
        }
    }
}

/** #EXP-2999: ONE row the import leaves out: what it is, where it sits, why,
 *  and the way to its own line; [onStep] walks the others. */
@Composable
private fun SkippedRowCard(
    title: String,
    record: AppRecords.CsvRecord,
    step: Int,
    total: Int,
    onStep: (Int) -> Unit,
    onEdit: () -> Unit,
) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Column(
        verticalArrangement = Arrangement.spacedBy(6.dp),
        modifier = Modifier.fillMaxWidth().glassGroup().padding(12.dp).testTag(CsvTestIds.SKIPPED),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(ExpIcons.uiError, contentDescription = null, tint = MaterialTheme.colorScheme.error, modifier = Modifier.size(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.weight(1f)) {
                Text(
                    title.ifEmpty { DataCopy.EMPTY_TITLE },
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                Text(CsvCopy.ROW.replace("{n}", record.row.toString()), style = MaterialTheme.typography.labelSmall, color = muted, maxLines = 1)
            }
            GlassSubmitButton(
                CsvCopy.EDIT_ROW,
                onClick = onEdit,
                size = SubmitSize.Small,
                outline = true,
                modifier = Modifier.testTag(CsvTestIds.EDIT_ROW),
            )
        }
        record.issues.take(CsvImport.ISSUES_SHOWN).forEach {
            Text(AppRecords.csvIssueText(record.row, it), style = MaterialTheme.typography.bodySmall)
        }
        if (record.issues.size > CsvImport.ISSUES_SHOWN) {
            Text(
                CsvCopy.MORE_ISSUES.replace("{n}", (record.issues.size - CsvImport.ISSUES_SHOWN).toString()),
                style = MaterialTheme.typography.bodySmall,
                color = muted,
            )
        }
        if (total > 1) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                CircleIconButton(ExpIcons.uiChevronLeft, CsvCopy.PREVIOUS, onClick = { onStep(step - 1) }, enabled = step > 0, borderless = true)
                Text(
                    CsvCopy.STEP.replace("{n}", (step + 1).toString()).replace("{total}", total.toString()),
                    style = MaterialTheme.typography.labelSmall,
                    color = muted,
                )
                CircleIconButton(ExpIcons.uiChevronRight, CsvCopy.NEXT, onClick = { onStep(step + 1) }, enabled = step < total - 1, borderless = true)
            }
        }
    }
}

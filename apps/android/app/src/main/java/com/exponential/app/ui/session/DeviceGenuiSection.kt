package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.GenuiModel
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.ModelPickerRow
import com.exponential.app.ui.components.OptionGroup
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.picker.ModelPickerOption
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2524 (fixtures/genui-model.json, LAYOUT): THE genUI block of a
// device's settings, directly after the Computer use block: a group headed
// `title` with `icon`, the notice as an Alert, the model as ONE row picker
// (the Computer use model row's composable), then the fallback row picker
// (title + subtitle) while the model is not Off. Both controls disable when
// the view says (a teammate's device, a build without the cap).

private fun List<GenuiModel.Choice>.pickerOptions() =
    map { ModelPickerOption(value = it.value, label = it.label, disabled = it.disabled, description = it.description) }

@Composable
fun DeviceGenuiSection(
    view: GenuiModel.View,
    onModelChange: (String) -> Unit,
    onFallbackChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier.fillMaxWidth().testTag(GenuiModel.TestIds.SECTION)) {
        SectionHeader(
            view.title,
            modifier = Modifier.padding(horizontal = 16.dp),
            leading = ExpIcons.byName(view.icon)?.let { glyph ->
                {
                    Icon(
                        glyph,
                        contentDescription = null,
                        modifier = Modifier.size(14.dp),
                        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                }
            },
        )
        view.notice?.let { notice ->
            val tree = remember(notice) {
                buildJsonObject {
                    put("id", GenuiModel.TestIds.NOTICE)
                    put("component", "Alert")
                    putJsonObject("props") {
                        put("type", notice.type)
                        put("title", notice.title)
                        put("message", notice.message)
                    }
                }
            }
            CiSurface(
                surfaceId = GenuiModel.TestIds.NOTICE,
                tree = tree,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, end = 16.dp, bottom = 8.dp)
                    .testTag(GenuiModel.TestIds.NOTICE),
            )
        }
        OptionGroup {
            Column(Modifier.testTag(GenuiModel.TestIds.MODEL)) {
                ModelPickerRow(
                    label = view.model.label,
                    options = view.model.options.pickerOptions(),
                    value = view.model.value,
                    onSelect = onModelChange,
                    enabled = !view.model.disabled,
                )
            }
            view.fallback?.let { fallback ->
                GroupDivider()
                Column(Modifier.testTag(GenuiModel.TestIds.FALLBACK)) {
                    ModelPickerRow(
                        label = fallback.title,
                        subtitle = fallback.subtitle,
                        options = fallback.options.pickerOptions(),
                        value = fallback.value,
                        onSelect = onFallbackChange,
                        enabled = !fallback.disabled,
                    )
                }
            }
        }
    }
}

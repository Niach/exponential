package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import com.exponential.app.domain.Annotation
import com.exponential.app.ui.components.SpecimenSamples
import com.exponential.app.ui.work.AnnotateState
import com.exponential.app.ui.work.AnnotateTarget
import com.exponential.app.ui.work.Annotator
import com.exponential.app.ui.work.PictureViewerItem
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

// #EXP-2740 THE styleguide specimen ×4 (`annotate`, annotation.json
// `specimen`): THE viewer in annotate mode over the committed sample picture
// (sg-1 = editor.png, bundled, never fetched), the specimen's marks drawn,
// tool Note, colour red, the note row of note 2 over the toolbar (phones).
// Web `AnnotateSpecimen`, iOS ChatSpecimens `annotate`, desktop `specimen:annotate`.

const val AnnotateSpecimenTestId = "annotate-specimen"

/** annotation.json `specimen` (without its `$comment`), verbatim. */
private const val SPECIMEN = """{"attachment": "sg-1", "label": "Part A · editor mockup", "width": 960, "height": 600, "tool": "note", "color": "red", "editing": 2, "marks": [{"kind": "pen", "color": "red", "points": [[0.24, 0.08], [0.3, 0.03], [0.5, 0.02], [0.7, 0.04], [0.74, 0.12], [0.72, 0.33], [0.6, 0.37], [0.35, 0.37], [0.25, 0.33], [0.23, 0.2], [0.25, 0.07]]}, {"kind": "arrow", "color": "yellow", "from": [0.54, 0.88], "to": [0.68, 0.88]}, {"kind": "box", "color": "blue", "from": [0.8, 0.18], "to": [0.97, 0.29]}, {"kind": "note", "color": "red", "n": 1, "at": [0.74, 0.04], "text": "Hero half as tall"}, {"kind": "note", "color": "yellow", "n": 2, "at": [0.53, 0.88], "text": "Primary button here"}]}"""

@Composable
fun AnnotateSpecimenScreen() {
    val context = LocalContext.current
    val spec = remember { Json.parseToJsonElement(SPECIMEN).jsonObject }
    val src = "/api/attachments/${spec.getValue("attachment").jsonPrimitive.content}"
    val item = remember {
        PictureViewerItem(
            id = spec.getValue("attachment").jsonPrimitive.content,
            src = src,
            label = spec.getValue("label").jsonPrimitive.content,
            bytes = SpecimenSamples.resolver(context)(src) as? ByteArray,
        )
    }
    val marks = remember { spec.getValue("marks").jsonArray.mapNotNull(Annotation::readMark) }
    val state = remember {
        AnnotateState(emptyList()).apply {
            commit(marks)
            tool = Annotation.Tool.entries.first { it.wire == spec.getValue("tool").jsonPrimitive.content }
            color = spec.getValue("color").jsonPrimitive.content
            editing = spec.getValue("editing").jsonPrimitive.int
            // The still shows the note row, not the keyboard.
            focusNotes = false
        }
    }
    val target = remember { AnnotateTarget(marks = null, name = "annotated-specimen") {} }
    Box(Modifier.fillMaxSize().testTag(AnnotateSpecimenTestId)) {
        Annotator(item, target, onClose = {}, state = state)
    }
}

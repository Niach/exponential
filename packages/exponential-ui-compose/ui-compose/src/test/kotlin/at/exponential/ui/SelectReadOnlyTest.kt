package at.exponential.ui

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.click
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.compose.selectReadOnlyText
import at.exponential.ui.compose.selectTriggerValueIcon
import at.exponential.ui.json.JsonValue
import at.exponential.ui.model.OverlayPresentation
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.press
import at.exponential.ui.theme.ThemeHandle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2668 (select-picker.json (12) SUBTLE and (13) READ-ONLY): the
 * `readOnlyCases` through the Compose rule; a `readOnly` trigger shows no
 * chevron, never opens (a tap, a press), fires nothing and reads as static
 * text named `<label>: <text>` (no button / dropdown role, no click); a
 * `subtle` single Select leads its value with the chosen option's `icon`.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w390dp-h800dp-xhdpi")
class SelectReadOnlyTest {
    @get:Rule
    val compose = createComposeRule()

    @Before
    fun setUp() = Fixtures.require()

    @Test
    fun readOnlyCasesReplayThroughTheComposeRule() {
        val cases = Fixtures.json("select-picker.json")["readOnlyCases"]?.array.orEmpty()
        assertTrue(cases.isNotEmpty())
        for (c in cases) {
            val got = selectReadOnlyText(
                multiple = c["multiple"]?.bool == true,
                options = c["options"]?.array.orEmpty(),
                value = c["value"]?.array.orEmpty().map { it.displayText },
                presets = c["presets"]?.array.orEmpty(),
                countLabel = c["countLabel"]?.string,
                placeholder = c["placeholder"]?.string,
                label = c["label"]?.string,
            )
            val name = c["name"]?.string
            assertEquals("$name: text", c["expected"]?.get("text")?.string, got.text)
            assertEquals("$name: a11yName", c["expected"]?.get("a11yName")?.string, got.a11yName)
        }
    }

    @Test
    fun aSubtleSingleSelectLeadsWithTheChosenIcon() {
        val options = """[{"label":"Claude","value":"a1","icon":"agent-claude","iconColor":"primary"},{"label":"Codex","value":"a2"}]"""
        fun props(extra: String) = JsonValue.parse("""{"triggerVariant":"subtle","options":$options$extra}""").obj!!
        assertEquals("agent-claude" to "primary", selectTriggerValueIcon(props(""","value":"a1"""")))
        assertNull("an option without an icon", selectTriggerValueIcon(props(""","value":"a2"""")))
        assertNull("nothing chosen", selectTriggerValueIcon(props("")))
        assertNull("a multiple Select", selectTriggerValueIcon(props(""","multiple":true,"value":["a1"]""")))
        // A `pill` leads with no option glyph (the `button` and `subtle` rule).
        assertNull(selectTriggerValueIcon(JsonValue.parse("""{"triggerVariant":"pill","options":$options,"value":"a1"}""").obj!!))
    }

    private fun model(host: RecordingHost, props: String, overlays: OverlayPresentation = OverlayPresentation.Native): SurfaceModel {
        val m = makeModel(id = "select-readonly", host = host, options = SurfaceOptions(theme = ThemeHandle.builtin("exponential"), overlays = overlays))
        m.setNested(
            """{"id":"root","component":"Box","children":[{"id":"s","component":"Select","props":{"label":"Runs on","name":"s",""" +
                """"options":[{"label":"Alex's MacBook Pro","value":"d1","icon":"device-laptop"},{"label":"Acme build server","value":"d2"}],"value":"d2"$props},""" +
                """"on":{"change":{"event":{"name":"change"}},"open":{"event":{"name":"open"}}}}]}""",
        )
        return m
    }

    @Test
    fun aReadOnlyTriggerNeverOpensAndReadsAsText() {
        for (overlays in listOf(OverlayPresentation.Native, OverlayPresentation.Painted)) {
            val host = RecordingHost()
            val m = model(host, ""","readOnly":true""", overlays)
            m.press("s.trigger")
            assertNull("$overlays: no M3 menu", m.popup)
            assertTrue("$overlays: no popup layer", m.layers.none { it.owner == "s" })
            assertTrue("$overlays: no open / change fires", host.actions.isEmpty())
        }
        val host = RecordingHost()
        val m = model(host, ""","readOnly":true""")
        compose.setContent { ExponentialSurface(m) }
        compose.waitForIdle()
        val node = compose.onNode(hasContentDescription("Runs on: Acme build server"))
        val config = node.fetchSemanticsNode().config
        assertNull("no button / dropdown role", config.getOrNull(SemanticsProperties.Role))
        assertNull("no click action", config.getOrNull(SemanticsActions.OnClick))
        assertNull("not disabled-looking", config.getOrNull(SemanticsProperties.Disabled))
        node.performTouchInput { click() }
        compose.waitForIdle()
        assertNull("a tap opens nothing", m.popup)
        assertTrue("a tap fires nothing", host.actions.isEmpty())
    }

    @Test
    fun aReadOnlyTriggerShowsNoChevron() {
        // A content-sized `pill` trigger measures its parts: read-only drops the chevron (and its gap).
        fun width(extra: String): Float {
            val m = model(RecordingHost(), ""","triggerVariant":"pill"$extra""")
            return m.frame(m.indexOf("s.trigger") ?: error("the trigger")).width
        }
        val open = width("")
        val fixed = width(""","readOnly":true""")
        assertTrue("read-only ($fixed) narrower than the pressable pill ($open)", fixed + 12f <= open)
    }
}

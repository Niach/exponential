package at.exponential.ui.model

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import at.exponential.ui.ffi.FfiFrame
import at.exponential.ui.ffi.FfiLayer
import at.exponential.ui.ffi.FfiLayout
import at.exponential.ui.ffi.FfiList
import at.exponential.ui.ffi.FfiNode
import at.exponential.ui.json.JsonValue
import at.exponential.ui.json.Props
import at.exponential.ui.json.flag
import at.exponential.ui.json.shownText
import at.exponential.ui.json.str

/** A core frame as a Compose [Rect] in dp, surface coordinates. */
fun FfiFrame.toRect(): Rect = Rect(Offset(x, y), Size(w, h))

/**
 * One placed node of the surface (the facade's `FfiNode`, props parsed):
 * static per structure version, re-read after every interaction (the core
 * may re-resolve props and `hidden` without a version bump).
 */
class NodeInfo(n: FfiNode) {
    val index: Int = n.index.toInt()
    val id: String = n.id
    val component: String = n.component
    val part: String? = n.part
    val owner: String? = n.owner
    val ownerComponent: String? = n.ownerComponent
    val catalogId: String? = n.catalogId
    val extensionKind: String? = n.extensionKind
    val depth: Int = n.depth.toInt()
    val parent: Int? = n.parent?.toInt()

    /** Child indices in paint order (the core's; empty for a freed slot). */
    val children: List<Int> = if (n.children.isEmpty()) emptyList() else n.children.map { it.toInt() }
    val layer: Int = n.layer.toInt()
    val isLeaf: Boolean = n.isLeaf
    val props: Props = JsonValue.parse(n.propsJson).obj ?: emptyMap()
    val lines: Int? = n.lines?.toInt()
    val pressable: Boolean = n.pressable

    /** A freed slot (indices stay stable) paints nothing, like a hidden node. */
    val removed: Boolean = n.removed
    val hidden: Boolean = n.hidden || n.removed

    /** Round 4 motion: a leaving ghost root playing its exit (its subtree takes no input, out of the semantics tree). */
    val exiting: Boolean = n.exiting
    val triggerFor: String? = n.triggerFor

    /** The node restyles under a mouse (a `:hover` style block or a hover recipe rule, the core decides; VAPP-100). */
    val hoverStyled: Boolean = n.hoverStyled
    val accessibility: Props? = n.accessibilityJson?.let { JsonValue.parse(it).obj }

    /** Part states the core resolved (`selected`, `open`, `checked`). */
    val partStates: List<String> = n.partStates

    /** VAPP-162: every state the core resolved for the node (part + own query: a held `hold` Button's `pressed`). */
    val states: List<String> = n.states
    val macroName: String? = n.macroName

    /** A live region (`polite | assertive`; Text `live`, Toast, Form announcements). */
    val live: String? = n.live

    /** The Form this field belongs to. */
    val form: String? = n.form

    /** Not a leaf. */
    val isContainer: Boolean get() = !isLeaf

    /** The component whose recipe this node paints with (the owner of a part). */
    val recipeComponent: String get() = ownerComponent ?: component
    val selected: Boolean get() = partStates.contains("selected")
    val open: Boolean get() = partStates.contains("open")
    val checked: Boolean get() = partStates.contains("checked")
    val disabled: Boolean get() = props.flag("disabled")

    /**
     * Is this a host-owned text field (`Input`/`Textarea` `.field`, the
     * `Composer`, or a one-line inline field: a NumberField / ChipInput
     * `.input`, a searchable Select's `.search`)?
     */
    val isTextField: Boolean
        get() = (component == "Input" && part == "field") || (component == "Textarea" && part == "field") || (component == "Composer" && part == null) || isInlineField

    /** A one-line field inside a control (round 1): its text is the part's `text` prop, not the owner's `value`. */
    val isInlineField: Boolean
        get() = (component == "NumberField" && part == "input") || (component == "ChipInput" && part == "input") || (component == "Select" && part == "search") || (component == "SearchList" && part == "search")

    /** A `Menu` opened by a long press / right click (`openOn: contextmenu`, the old ContextMenu): its ONE child is the target region. */
    val isContextMenu: Boolean
        get() = component == "Menu" && props.str("openOn") == "contextmenu"

    /** A picker trigger (round 1: the core's `trigger` part opens the owner's popup layer; #EXP-1629: a `row` Select's is a container of parts). */
    val isPickerTrigger: Boolean
        get() = part == "trigger" && (component == "Select" || component == "DatePicker" || component == "TimePicker" || component == "DateRangePicker" || isSelectRowTrigger)

    /** #EXP-1629: a `row` Select's trigger, a Box of parts (label, spacer, value, chevron). */
    val isSelectRowTrigger: Boolean
        get() = part == "trigger" && component == "Box" && ownerComponent == "Select"

    /** Keyboard-focusable: pressables, controls, fields, carousel dots. */
    val isFocusable: Boolean
        get() {
            if (hidden || disabled) return false
            // Round 8 (a11y.json): a Canvas's `pointer` adds no focus stop.
            if (component == "Canvas") return false
            if (pressable) return true
            return when (component) {
                "Button", "Link", "Toggle", "Segmented", "Composer" -> true
                "Box" -> part == "indicator" && ownerComponent == "Carousel"
                else -> false
            }
        }

    /** The accessible name: `accessibility.label`, else text / label / alt. */
    val accessibilityLabel: String?
        get() {
            accessibility?.get("label")?.string?.takeIf { it.isNotEmpty() }?.let { return it }
            fun s(k: String): String? = props.shownText(k).ifEmpty { null }
            return when (component) {
                "Image", "Video", "ZoomableImage" -> s("alt") ?: s("title")
                "Avatar" -> s("name")
                "Box", "Extension" -> s("label") ?: s("title")
                "Spinner" -> s("label")
                "Link" -> s("label") ?: s("href")
                "Chart" -> s("title") ?: s("kind")
                "Markdown" -> props.str("text").ifEmpty { null }
                else -> s("text") ?: s("label") ?: s("title") ?: s("placeholder") ?: s("alt")
            }
        }

    /** Everything a view reads (the delta check, [SurfaceModel.verifyDelta]). */
    internal val signature: List<Any?>
        get() = listOf(index, id, component, part, owner, ownerComponent, catalogId, extensionKind, parent, layer, isLeaf, props, lines, pressable, removed, hidden, exiting, triggerFor, hoverStyled, accessibility, partStates, macroName, live, form, children)

    override fun toString(): String = "NodeInfo($index, $id, $component${part?.let { ".$it" } ?: ""})"
}

/** An open overlay layer (the facade's `FfiLayer`); frames in dp, surface coordinates. */
data class LayerInfo(
    val layer: Int,
    /** `Dialog` | `Drawer` | `Popover` | `Tooltip` | `Menu` (a submenu = a second `Menu` layer of the same owner). */
    val kind: String,
    val owner: String,
    val root: Int,
    val anchorFrame: Rect?,
    val placementSide: String?,
    val flipped: Boolean,
    /** `centered`, a viewport edge, the side an anchored layer landed on, `point` or `toast`. */
    val position: String,
    /** The root's frame. */
    val frame: Rect,
    /** `overlay` | `toast` (layers stack base < overlay < toast). */
    val layerClass: String = "overlay",
    /** A scrim under it and the focus trapped inside (Dialog, Drawer, AlertDialog, Sheet). */
    val modal: Boolean = kind == "Dialog" || kind == "Drawer",
    /** Escape / a scrim press / a drag closes it. */
    val dismissible: Boolean = true,
    /** VAPP-281: an anchored layer's alignment along its side, physical (`start | center | end`). */
    val align: String? = null,
    /** VAPP-281: hosted OUTSIDE the surface ([SurfaceSettings.hostedPopups]; [at.exponential.ui.compose.LocalPopupHost]). */
    val hosted: Boolean = false,
) {
    /** From the facade's record. */
    constructor(l: FfiLayer) : this(
        layer = l.layer.toInt(),
        kind = l.kind,
        owner = l.owner,
        root = l.root.toInt(),
        anchorFrame = l.anchorFrame?.toRect(),
        placementSide = l.placement?.side,
        flipped = l.placement?.flipped ?: false,
        position = l.position,
        frame = l.frames.firstOrNull { it.index == l.root }?.toRect() ?: Rect.Zero,
        layerClass = l.`class`,
        modal = l.modal,
        dismissible = l.dismissible,
        align = l.align,
        hosted = l.hosted,
    )

    /** The layer id (= its owner). */
    val id: String get() = owner

    /** A modal layer (the core decides: Dialog, Drawer and the macros on them). */
    val isModal: Boolean get() = modal

    /** A toast (the toast class: painted in the surface, never escaped). */
    val isToast: Boolean get() = layerClass == "toast"
}

/** A windowed list (the facade's `FfiList`). */
data class ListInfo(
    val id: String,
    val node: Int,
    /** The full content height (dp). */
    val contentHeight: Float,
    val start: Int,
    val end: Int,
    val count: Int,
    val windowed: Boolean,
) {
    /** From the facade's record. */
    constructor(l: FfiList) : this(l.id, l.node.toInt(), l.contentHeight, l.start.toInt(), l.end.toInt(), l.count.toInt(), l.windowed)
}

/** What one layout pass cost. */
data class PassStats(
    val layoutNs: Long = 0,
    val wallNs: Long = 0,
    val upcalls: Int = 0,
    val measureRounds: Int = 0,
    val measureCalls: Int = 0,
    val nodes: Int = 0,
    /** Nodes the core restyled this pass (a hover = 1; a theme switch = all). */
    val restyled: Int = 0,
)

/**
 * VAPP-105: what crossed the facade while [SurfaceModel.benchCounters] was
 * set. `calls` = host → core calls (writes, the layout, the reads of nodes,
 * visuals and text styles) plus the measure upcalls the core made;
 * `bytesIn` = JSON the host handed the core (messages, trees, data);
 * `bytesOut` = an ESTIMATE of the records the core handed back (a frame =
 * 20 B, a layer 64, a list 40, a scroll 28, a sticky 12, a toast 24, a delta
 * index 4, a node 64 + its id + its props JSON, a visual 96, a text style
 * 48) — the facade serialises through UniFFI's RustBuffer, whose exact size
 * the binding does not expose.
 */
class BenchCounters {
    var calls: Int = 0
    var bytesIn: Long = 0
    var bytesOut: Long = 0

    /** One call into the core carrying `bytes` of input. */
    fun sent(bytes: Int) {
        calls += 1
        bytesIn += bytes
    }

    /** One read call into the core (`nodes`, `visuals`, a `textStyle`) returning `bytes` of records. */
    fun received(bytes: Int) {
        calls += 1
        bytesOut += bytes
    }

    /** A layout call: the pass itself plus `upcalls` measure callbacks, and the layout record coming back. */
    fun layout(out: FfiLayout, upcalls: Int) {
        calls += 1 + upcalls
        bytesOut += 48L + out.frames.size * 20L + out.layers.size * 64L + out.lists.size * 40L + out.scrolls.size * 28L + out.sticky.size * 12L +
            out.toasts.size * 24L + (out.visualChanges.size + out.delta.added.size + out.delta.removed.size + out.delta.changed.size) * 4L
    }

    fun reset() {
        calls = 0
        bytesIn = 0
        bytesOut = 0
    }
}

/** The interaction states of one node (reported to the core as `states`). */
internal data class InteractionState(val hover: Boolean = false, val pressed: Boolean = false, val focus: Boolean = false, val focusVisible: Boolean = false, val dragover: Boolean = false) {
    val states: List<String>
        get() = buildList {
            if (hover) add("hover")
            if (pressed) add("pressed")
            if (focus) add("focus")
            // Focus from the keyboard (`:focus-visible`, the focus ring).
            if (focusVisible) add("focus-visible")
            // #EXP-2253: a drag carrying files hovers a Composer (composerDrop).
            if (dragover) add("dragover")
        }
}

/**
 * A local mirror of an UNBOUND control value (the core reflects only bound
 * ones): the local value stands while the prop keeps its external value.
 */
internal data class Mirror(val external: JsonValue, val local: JsonValue)

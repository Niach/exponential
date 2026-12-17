import SwiftUI
import ExponentialUICore
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

/// The tooltip / hover-card open delay (the platform's hover delay).
public let tooltipDelay: Duration = .milliseconds(300)
/// The pointer's travel time from a hover trigger to its card when the core
/// closes at once (`hoverCloseMs` 0).
let hoverGrace: Duration = .milliseconds(120)
/// How long a CodeBlock shows `copied`.
let copiedReset: Duration = .milliseconds(2000)

/// Interaction (gpui `view/events.rs`): presses, the OutEvent dispatch to
/// the host (actions, urls, host functions, input edits, focus, announce,
/// copy, file picks, hover timers), interaction states, overlay
/// bookkeeping, controls, scroll, host commands. Control VALUES are the
/// core's: a press / `change` goes in, the props come back on the next
/// pass (bound ones through the data model, unbound ones from the core's
/// local state). Every path ends in a layout pass.
extension SurfaceModel {
    /// Forward the core's OutEvents to the host. `inputRevision` = the
    /// revision of a host-owned text edit (else a per-component counter).
    func dispatch(_ events: [FfiEvent], inputRevision: Int? = nil) {
        func action(_ v: JSONValue) -> SurfaceActionEvent {
            SurfaceActionEvent(surfaceId: id, event: v["event"]?.string ?? "", name: v["name"]?.string ?? "", componentId: v["componentId"]?.string ?? "", context: v["context"] ?? .object([:]), payload: v["payload"], userMessage: v["userMessage"]?.string)
        }
        var next = 0
        while next < events.count {
            let e = events[next]
            next += 1
            let v = JSONValue.parse(e.json)
            switch e.kind {
            case "action":
                host.onAction(action(v))
            case "openUrl":
                openLink(v["url"]?.string ?? "")
            case "functionCall":
                let call = SurfaceFunctionCall(surfaceId: id, componentId: v["componentId"]?.string ?? "", name: v["name"]?.string ?? "", args: v["args"]?.object ?? [:])
                // Round 9 §6.8: the function first, its event only when it did
                // not fail; #VAPP-330: so is a Form submit's overlay close.
                var event: SurfaceActionEvent?
                if next < events.count, events[next].kind == "action" {
                    event = action(JSONValue.parse(events[next].json))
                    next += 1
                }
                var close: String?
                if next < events.count, events[next].kind == "closeAfterCall" {
                    close = JSONValue.parse(events[next].json)["id"]?.string
                    next += 1
                }
                if event == nil, close == nil {
                    host.onFunctionCall(call)
                } else {
                    let plugin = host
                    plugin.onFunctionCallThen(call) { [weak self] in
                        if let event { plugin.onAction(event) }
                        if let close, let self { self.dispatch(self.surface.setOpen(id: close, open: false)) }
                    }
                }
            case "closeAfterCall":
                // A close with no call before it: nothing to wait for.
                if let close = v["id"]?.string { dispatch(surface.setOpen(id: close, open: false)) }
            case "input":
                let component = v["componentId"]?.string ?? ""
                let revision: Int
                if let r = inputRevision {
                    revision = r
                } else {
                    revision = (revisions[component] ?? 0) + 1
                    revisions[component] = revision
                }
                host.onInput(SurfaceInputEvent(surfaceId: id, componentId: component, name: v["name"]?.string ?? "", path: v["path"]?.string, value: v["value"] ?? .null, revision: revision, kind: (v["commit"]?.bool ?? false) ? .commit : .change))
            case "focus":
                // A Form's first invalid field, a `focus` command: keyboard
                // focus, like gpui; #EDE-301: a programmatic focus never rings.
                if let target = v["id"]?.string { requestFocus(target, keyboard: true, visible: false) }
            case "announce":
                announce(v["text"]?.string ?? "", live: v["live"]?.string ?? "polite")
            case "copy":
                copyToPasteboard(v["text"]?.string ?? "")
            case "pickFiles":
                pickFiles(componentId: v["componentId"]?.string ?? "", accept: v["accept"]?.string, multiple: v["multiple"]?.bool ?? false)
            case "hoverTimer":
                scheduleHoverTimeout(owner: v["owner"]?.string ?? "", delayMs: v["delayMs"]?.number ?? 0)
            default:
                // `dataChanged` (the core already wrote it), `relayout`.
                break
            }
        }
        layoutNeeded = true
        pass()
    }

    /// Fire `event` on node `index` through the core and dispatch the result.
    public func fire(_ index: Int, _ event: String, payload: JSONValue? = nil) {
        guard var events = try? surface.event(index: UInt32(index), name: event, payloadJson: payload?.json) else { return }
        let copied = events.contains { $0.kind == "copy" }
        if copied, let text = Self.copyText(node(index)) {
            events = events.map { $0.kind == "copy" ? FfiEvent(kind: "copy", json: JSONValue.object(["text": .string(text)]).json) : $0 }
        }
        dispatch(events)
        if copied { scheduleCopyReset(index) }
    }

    /// EXP-1324: a CodeBlock `copy` part carries `text` = what to copy (the
    /// code with ANSI escapes stripped); nil = the core's (the owner's `code`).
    static func copyText(_ n: NodeInfo?) -> String? {
        guard let n, n.recipeComponent == "CodeBlock", n.part == "copy", let text = n.props["text"]?.string else { return nil }
        return text
    }

    /// Fire `event` on the node with this id.
    public func fire(id: String, _ event: String, payload: JSONValue? = nil) {
        if let i = byId[id] { fire(i, event, payload: payload) }
    }

    /// A CodeBlock copy button shows `copied`, then resets.
    private func scheduleCopyReset(_ index: Int) {
        guard let nid = node(index)?.id else { return }
        copyResets[nid]?.cancel()
        copyResets[nid] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: copiedReset)
            guard !Task.isCancelled, let self else { return }
            self.copyResets[nid] = nil
            if let i = self.byId[nid] { self.fire(i, "reset") }
        }
    }

    /// A full press of node `index` (a tap, Enter / Space).
    public func press(_ index: Int) {
        // #VAPP-288: the focused field's outstanding edit goes out first.
        flushFocusedField()
        // EXP-1832: a List drag's release is no press.
        if swallowsListPress { return }
        guard !isDisabled(index), let n = node(index) else { return }
        // #EXP-2460: the release ending a row's long press is no press (it
        // opened the row's Menu, or the row has none: a long press does nothing).
        if let held = rowLongPressed, held.row == n.id {
            rowLongPressed = nil
            guard let menu = held.menu, !layers.contains(where: { $0.owner == menu }) else { return }
        }
        if let target = n.triggerFor {
            if justDismissed == target {
                justDismissed = nil
                return
            }
            layerReturn[target] = n.id
        }
        switch (n.component, n.part) {
        case ("Slider", "track"), ("Segmented", _):
            return
        default:
            if n.isTextField { return }
        }
        // #EXP-1629: a press elsewhere takes the focus from a recording KeyRecorder.
        keyRecorderBlurOthers(pressing: index)
        // EXP-1605: a Motion's state machine gets the click first.
        motionDrivers[n.id]?.post("click")
        // #EXP-2204: an anchored CodeBlock line number: Shift extends the range.
        if n.recipeComponent == "CodeBlock", n.part == "lineNumber" {
            fire(index, "press", payload: .object(["shift": .bool(CiLook.shift)]))
            return
        }
        fire(index, "press")
    }

    /// Press the node with this id.
    public func press(id: String) {
        if let i = byId[id] { press(i) }
    }

    // MARK: - states

    /// Change a node's interaction states and hand them to the core (which
    /// restyles THAT node, and opens / holds hover overlays).
    @discardableResult
    func setInteraction(_ id: String, _ change: (inout InteractionState) -> Void) -> Bool {
        var s = interaction[id] ?? InteractionState()
        let before = s
        change(&s)
        if s == before { return false }
        interaction[id] = s.states.isEmpty ? nil : s
        if surface.setStates(id: id, states: s.states) {
            layoutNeeded = true
            pass()
        }
        return true
    }

    /// Pointer down on a pressable: the `pressed` state; pointer focus is
    /// not `focus-visible`.
    public func pressDown(_ id: String) {
        keyboardFocus = false
        // #EXP-2460: a new touch: a long press whose release never came is spent.
        rowLongPressed = nil
        if let prev = pressedId, prev != id { setInteraction(prev) { $0.pressed = false } }
        if let i = byId[id], isDisabled(i) { return }
        pressedId = id
        motionDrivers[id]?.post("pointerDown")
        setInteraction(id) {
            $0.pressed = true
            $0.focusVisible = false
        }
    }

    /// Pointer up: clear the state; the press itself is the button's action.
    public func pressUp(_ id: String) {
        if pressedId == id { pressedId = nil }
        motionDrivers[id]?.post("pointerUp")
        setInteraction(id) { $0.pressed = false }
        // A dismissal remembered for the trigger under this press is spent
        // once the press resolved.
    }

    /// A press that left its node (a drag out): no `press`.
    public func pressCancel(_ id: String) {
        if pressedId == id { pressedId = nil }
        motionDrivers[id]?.post("pointerUp")
        setInteraction(id) { $0.pressed = false }
    }

    /// The pointer entered / left a node (macOS, an iPad pointer). A trigger
    /// that opens on hover (Tooltip anchor, `openOn: hover` Popover) takes
    /// its `hover` after the platform delay; the core opens, holds and
    /// closes the overlay from the states (`hoverTimer` closes it late).
    public func setHover(id: String, _ hovered: Bool) {
        if hovered { pointerSeen() }
        // #EXP-1629: the pointer moves a Select's cursor (one highlight;
        // leaving keeps it where it is).
        if let i = byId[id], nodes[i].part == "item", nodes[i].ownerComponent == "Select", let owner = nodes[i].owner {
            if hovered && !isDisabled(i) { moveSelectCursor(owner, to: i) }
            return
        }
        if let i = byId[id], let target = nodes[i].triggerFor, opensOnHover(target) {
            hoverTrigger(id, target: target, hovered)
            return
        }
        // #EXP-1629: a row Select's value button lends its `hover` to the
        // value/placeholder/chevron inside it; theirs alone is never reported.
        if let i = byId[id], nodes[i].ownerComponent == "Select" {
            if ["value", "placeholder", "chevron"].contains(nodes[i].part ?? ""), let p = nodes[i].parent, nodes[p].part == "button" { return }
            if nodes[i].part == "button" {
                for c in nodes[i].children { setInteraction(nodes[c].id) { $0.hover = hovered } }
            }
        }
        setInteraction(id) { $0.hover = hovered }
    }

    /// #EDE-65: the pointer entered a Box: its `on.hover` fires, exactly
    /// like a Motion's (no payload); leaving fires nothing. Pressable or
    /// not; nothing without a handler.
    public func boxHover(id: String, _ inside: Bool) {
        guard inside, let i = byId[id], let n = node(i), n.component == "Box", n.part == nil else { return }
        pointerSeen()
        guard let events = try? surface.event(index: UInt32(i), name: "hover", payloadJson: nil), !events.isEmpty else { return }
        dispatch(events)
    }

    /// A drag with files over a FileUpload drop zone (`dragover`).
    public func setDragover(id: String, _ over: Bool) {
        setInteraction(id) { $0.dragover = over }
    }

    /// Does overlay `target` open on hover (Tooltip, a hover Popover)?
    func opensOnHover(_ target: String) -> Bool {
        guard let t = node(id: target) else { return false }
        return t.component == "Tooltip" || (t.component == "Popover" && t.props.str("openOn") == "hover")
    }

    private func hoverTrigger(_ id: String, target: String, _ hovered: Bool) {
        hoverDelay?.cancel()
        let open = layers.contains { $0.owner == target }
        let delay: Duration = hovered ? (open ? .zero : tooltipDelay) : (settings.hoverCloseMs > 0 ? .zero : hoverGrace)
        if delay == .zero {
            setInteraction(id) { $0.hover = hovered }
            return
        }
        hoverDelay = Task { @MainActor [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self else { return }
            self.setInteraction(id) { $0.hover = hovered }
        }
    }

    /// The pointer over a hover-opened layer (a Tooltip, a hover Popover):
    /// the layer holds itself open (`<owner>.layer` hover) and keeps its
    /// trigger hovered; leaving it closes through the trigger's delay
    /// (gpui `hover_card`).
    public func layerHover(owner: String, _ hovered: Bool) {
        if hovered { pointerSeen() }
        setInteraction("\(owner).layer") { $0.hover = hovered }
        guard let trigger = trigger(of: owner) else { return }
        if hovered {
            hoverDelay?.cancel()
            setInteraction(trigger.id) { $0.hover = true }
        } else {
            hoverTrigger(trigger.id, target: owner, false)
        }
    }

    /// The core asked to re-check a hover overlay after `delayMs` (ONE
    /// timer per owner: a new one restarts it).
    func scheduleHoverTimeout(owner: String, delayMs: Double) {
        guard !owner.isEmpty else { return }
        if let sink = hoverTimerSink {
            hoverCloseTimers[owner]?.cancel()
            sink(owner, delayMs)
            return
        }
        hoverCloseTimers[owner]?.cancel()
        hoverCloseTimers[owner] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(Int(max(0, delayMs))))
            guard !Task.isCancelled, let self else { return }
            self.hoverCloseTimers[owner] = nil
            let events = self.surface.hoverTimeout(owner: owner)
            if !events.isEmpty { self.dispatch(events) }
        }
    }

    // MARK: - overlays

    /// Open or close an overlay owner (Dialog, Drawer, Popover, Tooltip,
    /// Menu, Select, the pickers, Toast).
    public func setOpen(_ owner: String, _ open: Bool) {
        dispatch(surface.setOpen(id: owner, open: open))
    }

    /// Close the overlay `owner` (a swipe, the scrim, an outside press): the
    /// core refuses a non-dismissible one.
    public func dismissLayer(_ owner: String) {
        guard let layer = layers.last(where: { $0.owner == owner }) else { return }
        guard layer.dismissible else { return }
        justDismissed = owner
        fire(layer.root, "dismiss")
        // The remembered dismissal only guards the trigger's own tap.
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(300))
            if self?.justDismissed == owner { self?.justDismissed = nil }
        }
    }

    /// Escape (gpui `escape`): the TOP interactive overlay (dismissible → `dismiss`; an AlertDialog presses
    /// its cancel), else a tooltip, else a focused toast. Returns whether
    /// something handled it.
    @discardableResult
    public func escape() -> Bool {
        if let top = layers.last(where: takesFocus) {
            if top.dismissible {
                justDismissed = nil
                fire(top.root, "dismiss")
            } else if let cancel = top.order.first(where: { i in node(i).map { $0.id.hasSuffix(".cancel") && $0.pressable } ?? false }) {
                press(cancel)
            }
            return true
        }
        if let tip = layers.last(where: { $0.kind == "Tooltip" }) {
            dispatch(surface.setOpen(id: tip.owner, open: false))
            return true
        }
        if let f = focusedId, let toast = toastOwner(of: f) {
            dispatch(surface.dismissToast(id: toast))
            return true
        }
        return false
    }

    /// The modal layers (Dialog / Drawer) open, in order.
    public var modalLayers: [LayerInfo] { layers.filter(\.isModal) }

    /// The node that opens overlay `target` (its trigger).
    public func trigger(of target: String) -> NodeInfo? {
        nodes.first { !$0.removed && $0.triggerFor == target }
    }

    /// Open-layer bookkeeping after a pass (gpui `layers_changed`): focus
    /// into a newly opened interactive layer (its `autoFocus` node, else
    /// the selected option / day, else its first focusable; never a toast
    /// or a tooltip), focus back to the trigger when one closes. #EDE-65: a
    /// typeahead (`isTypeahead`) does neither.
    func layersChanged(from before: [LayerInfo]) {
        let interactive = layers.filter { takesFocus($0) && !isTypeahead($0) }
        let now = interactive.map { "\($0.owner)#\($0.layer)" }
        if now == openLayerKeys {
            layersSettled()
            return
        }
        let opened = interactive.filter { !openLayerKeys.contains("\($0.owner)#\($0.layer)") }
        let closed = openLayerKeys.filter { !now.contains($0) }.map { String($0.split(separator: "#").first ?? "") }
        var target: String?
        if let top = opened.last {
            if layerReturn[top.owner] == nil, let t = trigger(of: top.owner) { layerReturn[top.owner] = t.id }
            let candidates = focusOrder(in: top)
            let auto = top.order.first { i in node(i)?.a11y.autoFocus ?? false }
            let autoTarget = auto.flatMap { a in candidates.first { $0 == a || isDescendant($0, of: a) } ?? a }
            let selected = candidates.first { i in node(i).map { $0.selected && !$0.isTextField } ?? false }
            let first = candidates.first { i in !(node(i)?.isTextField ?? true) }
            target = (autoTarget ?? selected ?? first).flatMap { node($0)?.id }
            // #EXP-1629: a Select opens as the IDE's picker: the cursor on
            // the FIRST enabled option, focus in its search field (if any),
            // else on that option.
            if node(id: top.owner)?.component == "Select" {
                let field = candidates.first { i in node(i).map { $0.ownerComponent == "Select" && $0.part == "search" } ?? false }
                let option = selectItems(top.owner).first { !isDisabled($0) }
                // #EXP-1765: a pointer-opened pill has no cursor to focus.
                target = (field ?? (selectOpensCursorless(top.owner) ? nil : option)).flatMap { node($0)?.id }
            }
        } else if let o = closed.last {
            let inside = focusedId.flatMap { node(id: $0) }.map { $0.layer > 0 } ?? true
            if inside { target = layerReturn[o] }
        }
        openLayerKeys = now
        for o in closed { selectClosed(o) }
        for l in opened where node(id: l.owner)?.component == "Select" { selectOpened(l.owner) }
        let open = Set(layers.map(\.owner))
        for owner in Array(layerReturn.keys) where !open.contains(owner) {
            layerReturn[owner] = nil
        }
        // #EDE-301: an autofocused text field keeps its strokeActive edge
        // and no outline (Tab into it rings).
        if let target { requestFocus(target, keyboard: keyboardFocus, visible: node(id: target)?.isTextField == true ? false : nil) }
    }

    /// The layers did not change: a calendar day paged into view by the
    /// keyboard takes focus now.
    func layersSettled() {
        if let (owner, iso) = pendingDay {
            pendingDay = nil
            if let i = dayNode(owner: owner, iso: iso), let n = node(i) { requestFocus(n.id, keyboard: true) }
        }
    }

    func isDescendant(_ index: Int, of ancestor: Int) -> Bool {
        var cur = node(index)?.parent
        var guardCount = 0
        while let c = cur, guardCount < 4096 {
            if c == ancestor { return true }
            cur = nodes[safe: c]?.parent
            guardCount += 1
        }
        return false
    }

    // MARK: - controls (values are the core's)

    /// A Segmented item press: single = that value, multiple = toggled set.
    public func segmentedSelect(_ index: Int, value: JSONValue) {
        guard let n = node(index), !isDisabled(index) else { return }
        let multiple = n.props.str("type") == "multiple"
        let current = n.props["value"] ?? .null
        let next: JSONValue
        if multiple {
            var set: [JSONValue]
            switch current {
            case let .array(a): set = a
            case let .string(s) where !s.isEmpty: set = s.split(separator: ",").map { .string(String($0)) }
            default: set = []
            }
            if let p = set.firstIndex(of: value) { set.remove(at: p) } else { set.append(value) }
            next = .array(set)
        } else {
            next = value
        }
        let items = n.props.list("items")
        if !multiple, let k = items.firstIndex(where: { $0["value"] == next }) { groupFocus[n.id] = k }
        fire(index, "change", payload: .object(["value": next]))
    }

    /// The values a Segmented shows selected.
    public func segmentedValues(_ index: Int) -> [String] {
        guard let n = node(index) else { return [] }
        let v = n.props["value"] ?? .null
        switch v {
        case let .array(a): return a.map(\.displayText)
        case let .string(s): return s.isEmpty ? [] : s.split(separator: ",").map(String.init)
        case .null: return []
        default: return [v.displayText]
        }
    }

    /// A Segmented's roving item: the one the arrows moved to, else the
    /// first selected, else the first.
    public func segmentedFocusIndex(_ index: Int) -> Int {
        guard let n = node(index) else { return 0 }
        if let i = groupFocus[n.id] { return i }
        let chosen = segmentedValues(index)
        return n.props.list("items").firstIndex { chosen.contains(($0["value"] ?? .null).displayText) } ?? 0
    }

    /// The checked state of a Checkbox / Switch (the owner's resolved prop).
    public func checked(_ index: Int) -> Bool {
        guard let o = owner(of: index) else { return false }
        return o.props["checked"]?.bool ?? o.checked
    }

    /// Round 8: a Checkbox in the mixed state (`indeterminate`, the owner's
    /// resolved prop; an unbound box a press resolved reads false). Mixed
    /// wins over `checked`: the checked look with the dash, a11y "mixed".
    public func indeterminate(_ index: Int) -> Bool {
        guard let n = node(index), let o = owner(of: index), o.component == "Checkbox" || n.component == "Checkbox" else { return false }
        return o.props["indeterminate"]?.bool ?? n.props["indeterminate"]?.bool ?? false
    }

    /// Is this Radio dot / row the chosen one?
    public func radioChecked(_ index: Int) -> Bool {
        guard let n = node(index), let o = owner(of: index) else { return false }
        if n.checked { return true }
        let value = o.props["value"] ?? .null
        let suffix = n.id.split(separator: ".").last.map(String.init) ?? ""
        guard let row = byId["\(o.id).item.\(suffix)"].flatMap({ node($0) }), let rv = row.props["value"] else { return false }
        return !value.isNull && rv.displayText == value.displayText
    }

    /// EXP-1280: whether a ChoiceTiles part's owner picks several values.
    public func choiceTilesMultiple(_ index: Int) -> Bool {
        ownerProps(index).str("type") == "multiple"
    }

    /// EXP-1280: whether a ChoiceTiles tile is picked (the core marks it).
    public func choiceTileSelected(_ index: Int) -> Bool {
        guard let n = node(index) else { return false }
        return n.props["selected"]?.bool ?? n.has("selected")
    }

    /// A Toggle's pressed state.
    public func togglePressed(_ index: Int) -> Bool {
        guard let n = owner(of: index) else { return false }
        return n.props["pressed"]?.bool ?? false
    }

    /// A Select's value.
    public func selectValue(_ index: Int) -> JSONValue {
        owner(of: index)?.props["value"] ?? .null
    }

    /// A Select pick: single = the value, multiple = the toggled set.
    public func selectPick(_ fieldIndex: Int, value: JSONValue) {
        guard let o = owner(of: fieldIndex) else { return }
        let current = o.props["value"] ?? .null
        let next: JSONValue
        if o.props.flag("multiple") {
            var set = current.array ?? (current.isNull ? [] : [current])
            if let p = set.firstIndex(of: value) { set.remove(at: p) } else { set.append(value) }
            next = .array(set)
        } else {
            // VAPP-146: "" is an ordinary value; the option that holds the
            // current one ("" when unseeded) fires nothing.
            if (current.isNull ? "" : current.displayText) == value.displayText { return }
            next = value
        }
        fire(fieldIndex, "change", payload: .object(["value": next]))
    }

    /// The value a slider track shows (an in-flight drag, else the prop, else min).
    public func sliderValue(_ index: Int) -> Double {
        guard let n = node(index) else { return 0 }
        if let d = drags[n.id] { return d }
        return n.props.num("value") ?? owner(of: index)?.props.num("value") ?? n.props.num("min") ?? 0
    }

    public func sliderDrag(_ index: Int, value: Double) {
        guard let n = node(index), !isDisabled(index) else { return }
        if drags[n.id] != value { drags[n.id] = value }
    }

    public func sliderRelease(_ index: Int) {
        guard let n = node(index), let value = drags.removeValue(forKey: n.id) else { return }
        fire(index, "change", payload: .object(["value": .number(value)]))
    }

    /// The platform slider's range and step: the author's real range
    /// (only an empty or inverted one widens to `min...min+1`), and the
    /// platform step ONLY when it divides the range evenly (≤ 1000 stops,
    /// Compose's `sliderRange`); otherwise continuous, the value snapped by
    /// `snap` (which still reaches `max`).
    public static func sliderRange(min: Double, max: Double, step: Double) -> (range: ClosedRange<Double>, step: Double?) {
        let hi = max > min ? max : min + 1
        guard step > 0 else { return (min...hi, nil) }
        let n = (hi - min) / step
        let stops = n.rounded()
        return (min...hi, stops >= 1 && stops <= 1000 && abs(n - stops) < 1e-6 ? step : nil)
    }

    /// `v` clamped and snapped to `min + k·step`; `max` itself when the step
    /// does not divide the range and `v` is nearer to it than to the last
    /// stop (so the end stays reachable).
    public static func snap(_ v: Double, min: Double, max: Double, step: Double) -> Double {
        let lo = Swift.min(min, max), hi = Swift.max(min, max)
        let c = Swift.min(Swift.max(v, lo), hi)
        var x = step > 0 ? min + ((c - min) / step).rounded() * step : c
        x = Swift.min(Swift.max(x, lo), hi)
        if step > 0, abs(hi - x) > 1e-9, abs(c - hi) < abs(c - x) { x = hi }
        return (x * 1e9).rounded() / 1e9
    }

    /// A slider value at pointer `x` (the minimum sits at the right edge in RTL).
    public func sliderValue(at x: CGFloat, trackIndex: Int) -> Double {
        guard let n = node(trackIndex) else { return 0 }
        let f = frame(trackIndex)
        var frac = f.width > 0 ? Double(min(max((x - f.minX) / f.width, 0), 1)) : 0
        if isRTL { frac = 1 - frac }
        let lo = n.props.num("min") ?? 0, hi = n.props.num("max") ?? 100
        return Self.snap(lo + frac * (hi - lo), min: lo, max: hi, step: n.props.num("step") ?? 1)
    }

    /// A Carousel page change (`index` = the carousel or its indicator).
    public func carouselPage(_ index: Int, page: Int) {
        guard let o = owner(of: index) else { return }
        fire(o.index, "change", payload: .object(["page": .number(Double(page))]))
    }

    /// #EXP-2460 (interactions-round1.json `rowLongPress`): the LAST press
    /// Menu inside the Row whose root is `index` (its trailing slot's ⋯;
    /// never a nested Row's), else nil.
    public func rowMenu(_ index: Int) -> String? {
        guard let row = node(index), isRowRoot(row) else { return nil }
        var found: String?
        var stack = Array((children[safe: index] ?? []).reversed())
        var guardCount = 0
        while let i = stack.popLast(), guardCount < 10_000 {
            guardCount += 1
            guard let c = node(i), !c.removed, c.layer == row.layer, !isRowRoot(c) else { continue }
            if c.component == "Menu", c.part == nil, c.props.str("openOn") != "contextmenu" {
                found = c.id
                continue
            }
            stack.append(contentsOf: (children[safe: i] ?? []).reversed())
        }
        return found
    }

    /// #EXP-2460: a Row's ROOT, not one of its parts: the parts carry the
    /// macro's name too, but their ids extend their parent's
    /// (`<row>.trailing`, `<row>.body.title`); a Row nested in a slot has
    /// an id of its own (#EXP-2533: the trailing slot sits in a part).
    public func isRowRoot(_ n: NodeInfo) -> Bool {
        guard n.macroName == "Row", n.owner == nil else { return false }
        guard let p = n.parent.flatMap({ node($0) }), p.macroName == "Row", p.owner == nil else { return true }
        return !n.id.hasPrefix("\(p.id).")
    }

    /// #EXP-2460: a long press on a Row opens the Menu in its trailing slot
    /// (the core's `contextmenu` on the row; a phone: the bottom sheet); a
    /// row without one does nothing (its release presses nothing either).
    public func rowLongPress(_ index: Int) {
        guard let row = node(index), isRowRoot(row) else { return }
        let menu = rowMenu(index)
        rowLongPressed = (row.id, menu)
        if menu != nil { fire(index, "contextmenu", payload: nil) }
    }

    /// A right click / long press (or Shift+F10) inside a context Menu (`openOn: contextmenu`): open
    /// it at `point` (surface coordinates; nil = at the node).
    public func contextMenu(_ index: Int, at point: CGPoint? = nil) {
        let p = point ?? CGPoint(x: frame(index).midX, y: frame(index).midY)
        fire(index, "contextmenu", payload: .object(["x": .number(Double(p.x)), "y": .number(Double(p.y))]))
    }

    /// Submit a Form by id (what a `submit` Button or Enter in a single-line
    /// field does): the checks run; a failure focuses the first invalid
    /// field and announces `invalidFields`; a busy form refuses.
    public func submitForm(id formId: String) {
        dispatch(surface.submitForm(id: formId))
    }

    /// The failing `checks` messages of a field (empty = valid).
    public func failingChecks(_ fieldId: String) -> [String] {
        surface.failingChecks(id: fieldId)
    }

    /// Round 9 §6.6: a field's check state now: every failing `error`, and
    /// the ONE message it shows (`error`, else `warning`, else `info`).
    public func fieldChecks(_ fieldId: String) -> FieldChecks {
        FieldChecks(JSONValue.parse(surface.fieldChecksJson(id: fieldId)))
    }

    /// A Chart's tooltip category / slice (pointer or keyboard).
    public func setChartHover(_ index: Int, _ point: Int?) {
        if chartHover[index] != point { chartHover[index] = point }
    }

    // MARK: - scrolling

    /// Scroll a windowed list to a content offset (relayouts only when the
    /// window moved).
    public func scroll(list id: String, offset: CGFloat) {
        if let i = lists[id]?.node { reportedOffsets[i] = CGPoint(x: 0, y: offset) }
        if surface.scroll(listId: id, offset: Float(offset)) {
            // The window's rows change without a structure-version bump.
            layoutNeeded = true
            pass()
        }
    }

    /// A native scroll view moved container `index` to `offset` (the core
    /// keeps every container's offset: scrollIntoView, windowing).
    public func scrollReported(_ index: Int, offset: CGPoint) {
        guard let n = node(index) else { return }
        let last = reportedOffsets[index] ?? .zero
        reportedOffsets[index] = offset
        if let l = lists[n.id], l.windowed {
            if abs(last.y - offset.y) >= 1 || last == .zero { scroll(list: l.id, offset: offset.y) }
            return
        }
        if surface.scrollTo(id: n.id, x: Float(offset.x), y: Float(offset.y)) {
            layoutNeeded = true
            // An anchored layer inside the container closes (#EXP-1739: the
            // core raises it during the pass) and a `position: sticky` node
            // follows it (VAPP-250).
            if !layers.isEmpty || hasStickyNodes { pass() }
        }
    }

    /// Move container `id` to an offset from the model (keyboard, host):
    /// the core clamps it; a native scroll view follows `scrollJumps`.
    public func scrollTo(id: String, offset: CGPoint) {
        if surface.scrollTo(id: id, x: Float(offset.x), y: Float(offset.y)) {
            layoutNeeded = true
            pass()
        }
    }

    /// Round 2: scroll List / Table `id` so the item at DATA index `index`
    /// shows (`start | center | end | nearest`).
    public func scrollToIndex(id: String, index: Int, align: String? = nil) {
        if layoutNeeded { pass() }
        dispatch(surface.scrollToIndex(id: id, index: UInt32(max(0, index)), align: align))
    }

    /// Round 2: the host viewport's scroll of the whole surface (pt):
    /// unbounded lists window against it, sticky nodes pin against it.
    public func setSurfaceScroll(_ offset: CGPoint) {
        guard offset != surfaceScroll else { return }
        surfaceScroll = offset
        if surface.setSurfaceScroll(x: Float(offset.x), y: Float(offset.y)) {
            nodesDirty = true
            layoutNeeded = true
            pass()
        }
    }

    // MARK: - VAPP-162: Button `hold`

    /// Is `n` a `hold: true` Button (holdStart / holdEnd / holdCancel, never `press`)?
    public func isHoldButton(_ n: NodeInfo) -> Bool {
        n.component == "Button" && n.part == nil && n.props.flag("hold")
    }

    /// Is the hold Button with this id held now (the core's state)?
    public func isHeld(id: String) -> Bool { surface.isHeld(id: id) }

    /// One input on a hold Button through the core (round-5 contract §9):
    /// `{"do": "pointerdown"|"pointermove"|"pointerup", x, y}` (pt from the
    /// button's top-left), `{"do": "pointercancel"}`, `{"do": "keydown",
    /// key, repeat?}`, `{"do": "keyup", key}`, `{"do": "blur"}`. The core
    /// fires the events, owns `pressed` and swaps in `holdingLabel`.
    public func hold(_ index: Int, _ input: JSONValue) {
        guard let events = try? surface.hold(index: UInt32(index), inputJson: input.json) else { return }
        dispatch(events)
    }

    /// A pointer on a hold Button at `point` (its local coordinates).
    public func holdPointer(_ index: Int, _ phase: String, at point: CGPoint) {
        hold(index, .object(["do": .string(phase), "x": .number(Double(point.x)), "y": .number(Double(point.y))]))
    }

    /// A pointer the platform took back (a system gesture, a scroll).
    public func holdPointerCancel(_ index: Int) {
        hold(index, .object(["do": .string("pointercancel")]))
    }

    /// A key on the FOCUSED hold Button (`space`, `enter`, `escape`; model
    /// key names): key down (repeat ignored by the core) / key up. `true` =
    /// the hold took it (Escape only while held).
    public func holdKey(_ key: String, up: Bool, repeat isRepeat: Bool = false) -> Bool {
        guard let i = focusedIndex, let n = node(i), isHoldButton(n) else { return false }
        let names = ["space": " ", "enter": "Enter", "return": "Enter", "escape": "Escape"]
        guard let k = names[key] else { return false }
        if k == "Escape" && (up || !isHeld(id: n.id)) { return false }
        if up {
            hold(i, .object(["do": .string("keyup"), "key": .string(k)]))
        } else {
            var o: [String: JSONValue] = ["do": .string("keydown"), "key": .string(k)]
            if isRepeat { o["repeat"] = .bool(true) }
            hold(i, .object(o))
        }
        return true
    }

    /// VoiceOver's activate on a hold Button: the first starts the hold,
    /// the next ends it (a screen reader cannot press and keep holding).
    public func holdToggle(_ index: Int) {
        guard let n = node(index), isHoldButton(n) else { return }
        hold(index, .object(["do": .string(isHeld(id: n.id) ? "keyup" : "keydown"), "key": .string(" ")]))
    }

    /// A Resizable handle drag (`phase` = start | move | end, `delta` = pt
    /// along the group's axis since the drag STARTED): the core resizes
    /// from the sizes at the start (round 2 §1).
    public func resizeDrag(_ index: Int, phase: String, delta: CGFloat) {
        fire(index, "drag", payload: .object(["phase": .string(phase), "delta": .number(Double(delta))]))
    }

    /// VAPP-279: a `strip` Tabs' tab (it reorders by a long-press drag and
    /// by Cmd+Shift+Arrow on a hardware keyboard).
    public func isStripTab(_ index: Int) -> Bool {
        guard let n = node(index), n.ownerComponent == "Tabs", n.part == "tab", let o = n.owner, let oi = self.index(of: o), let owner = node(oi) else { return false }
        return owner.props.str("variant") == "strip"
    }

    /// VAPP-279: a strip tab's reorder drag (`phase` = start | move | end,
    /// `delta` = pt along the row since the drag STARTED, screen
    /// direction): the core previews the order and fires `reorder`.
    public func tabDrag(_ index: Int, phase: String, delta: CGFloat) {
        fire(index, "drag", payload: .object(["phase": .string(phase), "delta": .number(Double(delta))]))
    }

    /// EXP-1832: a row of a `reorderable` List (a direct child that is no
    /// part of the List): it drags into place after a long press.
    public func isReorderRow(_ index: Int) -> Bool {
        guard let n = node(index), let p = n.parent, let list = node(p) else { return false }
        guard list.component == "List", list.part == nil, list.props["reorderable"]?.bool == true else { return false }
        return !(n.part != nil && n.owner == list.id)
    }

    /// EXP-1832: one drag input on a reorderable List row (`phase` = start |
    /// move | end | cancel; `point` = the pointer in the UNSCROLLED frame
    /// space, nil on cancel). The core keeps the drop, fires `move {id,
    /// before | after | into}` on an end with a slot, and answers what to
    /// paint (`listDragPaints`).
    public func listDrag(_ index: Int, phase: String, at point: CGPoint?) {
        var input: [String: JSONValue] = ["phase": .string(phase)]
        if let point {
            input["x"] = .number(Double(point.x))
            input["y"] = .number(Double(point.y))
        }
        let events = (try? surface.listDrag(index: UInt32(index), inputJson: JSONValue.object(input).json)) ?? []
        if phase == "end" || phase == "cancel" { listDragEndedAt = Date() }
        listDragPaints = surface.listDragPaint()
        dispatch(events)
    }

    /// EXP-1832: a List drag is live, or just ended (its release must not
    /// also press the row).
    var swallowsListPress: Bool {
        if surface.listDragging() { return true }
        guard let ended = listDragEndedAt else { return false }
        return Date().timeIntervalSince(ended) < 0.35
    }

    /// EXP-1832: the dragged row (painted at `listDragStyle().dim`).
    public func isListDragRow(_ index: Int) -> Bool {
        listDragPaints.contains { Int($0.row) == index }
    }

    /// genUI round 4 (fixtures/board-drop.json): a node on the path to the
    /// List a live drag paints over draws above its siblings, so a Board
    /// card lifted into one column is never covered by the next column.
    public func isListDragPath(_ index: Int) -> Bool {
        guard let list = listDragPaints.first.map({ Int($0.listIndex) }) else { return false }
        var cur: Int? = list
        var guard_ = 0
        while let c = cur, guard_ < 4096 {
            if c == index { return true }
            cur = node(c)?.parent
            guard_ += 1
        }
        return false
    }

    /// FEED-200: the `content` part of a `swipeable` Tabs (its panels page
    /// under a horizontal touch drag).
    public func isSwipeContent(_ index: Int) -> Bool {
        guard let n = node(index), n.ownerComponent == "Tabs", n.part == "content" else { return false }
        return ownerProps(index)["swipeable"]?.bool == true
    }

    /// FEED-200: a swipeable Tabs' swipe (`phase` = start | move | end |
    /// cancel, `offset` = SCREEN pt since the touch started, positive =
    /// rightwards, never mirrored; `velocity` = pt/ms at the release). The
    /// core draws the pages and the `thumb` and settles (`fixtures/swipe.json`).
    public func tabSwipe(_ index: Int, phase: String, offset: CGFloat, velocity: CGFloat = 0) {
        fire(index, "swipe", payload: .object(["phase": .string(phase), "offset": .number(Double(offset)), "velocity": .number(Double(velocity))]))
    }

    /// FEED-200: the axis a touch that moved (`dx`, `dy`) commits to
    /// (`pending` | `horizontal` | `vertical`, the core's `swipeLock`).
    public func swipeAxis(dx: CGFloat, dy: CGFloat) -> String {
        ExponentialUICore.swipeLock(dx: Double(dx), dy: Double(dy))
    }

    /// FEED-200: does node `index` pan by itself (`swipeBlocks` of its
    /// component, `direction` prop and resolved `overflowX`)?
    func swipeBlocker(_ index: Int) -> Bool {
        guard let n = node(index) else { return false }
        let s = style(index)
        let scrollsX = s.scrollX || scroll(index)?.scrollsX == true
        let overflowX: String? = scrollsX ? "auto" : (s.clipX ? "hidden" : nil)
        return ExponentialUICore.swipeBlocks(component: n.component, direction: n.props["direction"]?.string, overflowX: overflowX)
    }

    /// FEED-200: is a touch starting at `point` (surface coordinates,
    /// unscrolled like `frame`) inside swipeable content `content` the
    /// touch of a node that scrolls, pans or drags sideways? Walks from the
    /// deepest hit node (topmost in paint order, skipping hidden,
    /// `pointerEvents: none` and invisible boxes, through scroll offsets)
    /// up to the content.
    public func swipeBlocked(_ content: Int, at point: CGPoint) -> Bool {
        var at = content
        var p = point
        var path: [Int] = []
        while path.count < 512 {
            if let s = scroll(at) { p = CGPoint(x: p.x + s.offset.x, y: p.y + s.offset.y) }
            let layer = node(at)?.layer
            let hit = (children[safe: at] ?? []).reversed().first { k in
                guard let n = node(k), !n.hidden, n.layer == layer else { return false }
                let s = style(k)
                return !s.pointerNone && !s.invisible && frame(k).contains(p)
            }
            guard let hit else { break }
            path.append(hit)
            at = hit
        }
        return path.contains { swipeBlocker($0) }
    }

    /// A key on a node the core handles itself (a Resizable handle: the
    /// arrows, Home, End, Enter).
    public func nodeKey(_ index: Int, key: String) {
        fire(index, "key", payload: .object(["key": .string(key)]))
    }

    /// Round 2: pin the clock relative times read (epoch ms; nil = the wall clock).
    public func setClock(nowMs: Double?) {
        surface.setClock(nowMs: nowMs)
        invalidate(structure: false)
    }

    /// Re-bind the clock-dependent text (`formatRelativeTime` without `now`):
    /// `ExponentialSurface` calls it once a minute while `usesClock`.
    public func tick() {
        guard surface.usesClock() else { return }
        surface.tick()
        invalidate(structure: false)
    }

    // MARK: - host → surface commands (`catalog/a11y.json` `commands`)

    /// `focus {id}`, `announce {text, live}`, `scrollIntoView {id}`.
    public func command(_ command: SurfaceCommand) {
        if layoutNeeded { pass() }
        let json: JSONValue
        switch command {
        case let .focus(id): json = .object(["focus": .object(["id": .string(id)])])
        case let .announce(text, live): json = .object(["announce": .object(["text": .string(text), "live": .string(live)])])
        case let .scrollIntoView(id): json = .object(["scrollIntoView": .object(["id": .string(id)])])
        case let .scrollToIndex(id, index, align):
            var o: [String: JSONValue] = ["id": .string(id), "index": .number(Double(index))]
            if let align { o["align"] = .string(align) }
            json = .object(["scrollToIndex": .object(o)])
        }
        guard let events = try? surface.commandJson(commandJson: json.json) else { return }
        dispatch(events)
    }

    // MARK: - platform effects

    /// Speak through the platform's live region (`polite` waits,
    /// `assertive` interrupts) and tell the host.
    func announce(_ text: String, live: String) {
        guard !text.isEmpty else { return }
        focusSerial += 1
        announcement = Announcement(text: text, live: live, serial: focusSerial)
        host.announce(text: text, live: live)
        #if os(iOS)
        var attributed = AttributedString(text)
        attributed.accessibilitySpeechAnnouncementPriority = live == "assertive" ? .high : .default
        AccessibilityNotification.Announcement(attributed).post()
        #else
        AccessibilityNotification.Announcement(text).post()
        #endif
    }

    func copyToPasteboard(_ text: String) {
        if host.copy(text) { return }
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #elseif canImport(AppKit)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #endif
    }

    // MARK: - files

    /// A FileUpload asked for files: the host's picker when it has one, else
    /// `filePickRequest` (`ExponentialSurface` presents `.fileImporter`).
    func pickFiles(componentId: String, accept: String?, multiple: Bool) {
        let request = FilePickRequest(surfaceId: id, componentId: componentId, accept: accept, multiple: multiple)
        if host.pickFiles(request) { return }
        filePickRequest = request
    }

    /// The picker closed (picked or cancelled).
    public func filePickFinished() {
        filePickRequest = nil
    }

    /// Files picked for (or dropped on) FileUpload `componentId`: their
    /// bytes are read (security-scoped), the host gets them (`onUpload`)
    /// and the surface `upload {files: [{name, size, type}]}`.
    public func filesPicked(componentId: String, urls: [URL]) {
        let files: [SurfaceUploadFile] = urls.map { url in
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let data = try? Data(contentsOf: url)
            return SurfaceUploadFile(name: url.lastPathComponent, size: data?.count ?? 0, type: mimeType(of: url), url: url, data: data)
        }
        filesPicked(componentId: componentId, files: files)
    }

    /// Files (already read) for FileUpload `componentId`.
    public func filesPicked(componentId: String, files: [SurfaceUploadFile]) {
        guard !files.isEmpty else { return }
        guard let zone = byId["\(componentId).dropzone"] ?? byId[componentId] else { return }
        let name = node(id: componentId)?.props.str("name") ?? ""
        host.onUpload(SurfaceUploadEvent(surfaceId: id, componentId: componentId, name: name, files: files))
        let meta: [JSONValue] = files.map { .object(["name": .string($0.name), "size": .number(Double($0.size)), "type": .string($0.type)]) }
        fire(zone, "upload", payload: .object(["files": .array(meta)]))
    }

    /// Files dropped on a drop zone node (its owner FileUpload takes them).
    public func filesDropped(on dropzoneId: String, urls: [URL]) {
        let owner = node(id: dropzoneId)?.owner ?? dropzoneId
        setDragover(id: dropzoneId, false)
        filesPicked(componentId: owner, urls: urls)
    }

    /// #EDE-65 R (interactions-round1.json composerPaste): a paste into
    /// Composer `index` carrying `files` (read off the pasteboard,
    /// `ComposerPasteboard`): the images (`image/*`, pasteboard order) go to
    /// the host's `onUpload` (`name` = the Composer's id) and fire `attach`
    /// {files: [{name, size, type}]}. `true` = taken (files present: the
    /// field inserts nothing, also when none is an image); `false` = no
    /// files, the field's own paste.
    @discardableResult
    public func composerPaste(_ index: Int, files: [SurfaceUploadFile]) -> Bool {
        guard !files.isEmpty else { return false }
        let images = files.filter { $0.type.hasPrefix("image/") }
        guard !images.isEmpty, let n = node(index), n.component == "Composer" else { return true }
        host.onUpload(SurfaceUploadEvent(surfaceId: id, componentId: n.id, name: n.id, files: images))
        let meta: [JSONValue] = images.map { .object(["name": .string($0.name), "size": .number(Double($0.size)), "type": .string($0.type)]) }
        fire(index, "attach", payload: .object(["files": .array(meta)]))
        return true
    }

    /// #EXP-2253 (interactions-round1.json composerDrop): is Composer
    /// `index` a drop target (it has `attachments`)?
    public func composerTakesDrops(_ index: Int) -> Bool {
        guard let n = node(index), n.component == "Composer", n.part == nil else { return false }
        return n.props.flag("attachments")
    }

    /// A drag CARRYING FILES entered (`true`) or left (`false`) Composer
    /// `index`: its root reports `dragover` meanwhile. No target = nothing.
    public func composerDragover(_ index: Int, _ over: Bool) {
        guard let n = node(index), composerTakesDrops(index) || !over else { return }
        setInteraction(n.id) { $0.dragover = over }
    }

    /// A drop onto Composer `index` carrying `files` (drop order): `dragover`
    /// clears, EVERY file (images and the rest) goes to the host's `onUpload`
    /// (`name` = the Composer's id) and fires `attach` {files: [{name, size,
    /// type}]}; the field inserts nothing. `true` = taken; `false` = no
    /// target (no `attachments`) or no files (the field's own drop).
    @discardableResult
    public func composerDrop(_ index: Int, files: [SurfaceUploadFile]) -> Bool {
        guard let n = node(index), n.component == "Composer" else { return false }
        setInteraction(n.id) { $0.dragover = false }
        guard composerTakesDrops(index), !files.isEmpty else { return false }
        host.onUpload(SurfaceUploadEvent(surfaceId: id, componentId: n.id, name: n.id, files: files))
        let meta: [JSONValue] = files.map { .object(["name": .string($0.name), "size": .number(Double($0.size)), "type": .string($0.type)]) }
        fire(index, "attach", payload: .object(["files": .array(meta)]))
        return true
    }

    /// The UTTypes a FileUpload's `accept` allows (`image/*`, `.pdf`…; empty = any).
    public static func contentTypes(accept: String?) -> [UTType] {
        guard let accept, !accept.trimmingCharacters(in: .whitespaces).isEmpty else { return [.item] }
        var out: [UTType] = []
        for raw in accept.split(separator: ",") {
            let a = raw.trimmingCharacters(in: .whitespaces).lowercased()
            if a.hasPrefix(".") {
                if let t = UTType(filenameExtension: String(a.dropFirst())) { out.append(t) }
            } else if a.hasSuffix("/*") {
                switch a.dropLast(2) {
                case "image": out.append(.image)
                case "video": out.append(.movie)
                case "audio": out.append(.audio)
                case "text": out.append(.text)
                default: out.append(.item)
                }
            } else if let t = UTType(mimeType: a) {
                out.append(t)
            }
        }
        return out.isEmpty ? [.item] : out
    }
}

/// What a browser would report as a file's MIME type.
func mimeType(of url: URL) -> String {
    let ext = url.pathExtension.lowercased()
    if let t = UTType(filenameExtension: ext), let m = t.preferredMIMEType { return m }
    switch ext {
    case "md", "txt": return "text/plain"
    default: return "application/octet-stream"
    }
}

/// Round 9 §6.6 (`data::field_checks`): what a field's checks say.
public struct FieldChecks: Equatable, Sendable {
    /// The one message a field paints; `severity` = `error` | `warning` | `info`.
    public struct Shown: Equatable, Sendable {
        public let severity: String
        public let message: String
    }

    /// Every failing `error` message, in checks order: what blocks a submit.
    public let errors: [String]
    public let shown: Shown?

    init(_ v: JSONValue) {
        errors = v["errors"]?.array?.compactMap(\.string) ?? []
        shown = v["shown"].flatMap { s in s["severity"]?.string.map { Shown(severity: $0, message: s["message"]?.string ?? "") } }
    }
}

/// What a host may ask of a live surface (`catalog/a11y.json` `commands`).
public enum SurfaceCommand: Sendable, Equatable {
    /// Move keyboard focus to the node (its first focusable descendant).
    case focus(id: String)
    /// Speak through the live region (`polite` | `assertive`).
    case announce(text: String, live: String = "polite")
    /// Scroll every scrolling ancestor so the node is visible.
    case scrollIntoView(id: String)
    /// Round 2: bring item `index` (DATA order) of List / Table `id` into
    /// view; `align` = `start | center | end | nearest` (nil = nearest).
    case scrollToIndex(id: String, index: Int, align: String?)
}

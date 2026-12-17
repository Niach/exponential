import SwiftUI
import Observation
import ExponentialUICore
import ExponentialUIPrimitives

/// Options of a surface model.
public struct SurfaceOptions: Sendable {
    public var catalogId: String
    /// A built-in theme id (`exponential` default); nil = geometry mode.
    public var theme: ThemeHandle?
    /// The colour mode when `settings` is nil (a fixed light / dark).
    public var mode: Mode
    /// Round frames to whole points (off: fractional, like the web).
    public var rounding: Bool
    /// Locale, strings, `system` mode, density, contrast, font scale,
    /// insets, pointer, motion, today. nil = the defaults with `mode` above.
    public var settings: SurfaceSettings?
    /// #VAPP-252: the surface does not paint its modal layers (Dialog, Drawer)
    /// and what opens above them: the host shows them where the scrim should
    /// reach with `ExponentialSurfaceLayers`, while `liftedLayersOpen`. Off =
    /// every layer inside the surface.
    public var liftsLayers = false

    public init(catalogId: String = coreCatalogId(), theme: ThemeHandle? = ThemeHandle.builtin(defaultThemeId()), mode: Mode = .dark, rounding: Bool = false, settings: SurfaceSettings? = nil) {
        self.catalogId = catalogId
        self.theme = theme
        self.mode = mode
        self.rounding = rounding
        self.settings = settings
    }

    /// The settings in force: `settings`, else the defaults pinned to `mode`.
    var resolvedSettings: SurfaceSettings {
        settings ?? SurfaceSettings(mode: mode == .dark ? .dark : .light)
    }
}

/// ONE surface: owns the core `Surface`, runs the layout passes with the
/// painter's measurer, keeps the node slots (patched from each pass's node
/// delta), the per-pass frames, visuals, scroll offsets, layers and toasts,
/// and holds every bit of interaction state (pressed / hover / focus, the
/// keyboard, text fields, timers). The views observe it;
/// `ExponentialSurface` is its SwiftUI face. Control VALUES live in the
/// core (bound ones in the data model, unbound ones in its local state):
/// the model fires `change` and reads the props back.
@MainActor
@Observable
public final class SurfaceModel {
    public let id: String
    @ObservationIgnored public let surface: Surface
    @ObservationIgnored public var host: HostPlugin
    @ObservationIgnored public let options: SurfaceOptions
    @ObservationIgnored let extensions: ExtensionRegistry

    /// The theme painters query (the core's effective theme under a
    /// density / contrast setting).
    public internal(set) var theme: ThemeHandle?
    /// The RESOLVED colour mode (`system` follows the platform).
    public internal(set) var mode: Mode
    /// #EXP-1781: the host's FORCED interaction states (`setForcedStates`).
    public private(set) var forcedStates: [String: [String]] = [:]
    /// The host settings (nil / `system` parts follow `platform`).
    public internal(set) var settings: SurfaceSettings
    /// What the platform reports (the SwiftUI environment).
    public internal(set) var platform = PlatformTraits()
    /// Every node SLOT (`nodes[i].index == i`; removed slots are hidden
    /// tombstones). Paint order is `order`, not the slot order.
    public private(set) var nodes: [NodeInfo] = []
    /// Children per slot in paint order (`nodes[i].children`).
    public private(set) var children: [[Int]] = []
    public private(set) var byId: [String: Int] = [:]
    public private(set) var structureVersion: UInt64 = 0
    /// The main tree's paint order (= accessibility order); `order.first` is the root.
    public private(set) var order: [Int] = []
    /// Frames in SURFACE coordinates by slot (layers included), UNSCROLLED.
    public private(set) var frames: [CGRect] = []
    public private(set) var styles: [PaintStyle] = []
    /// The text colour per node (own, else inherited, else `foreground`).
    public private(set) var inks: [Color] = []
    public private(set) var textStyles: [Int: TextStyle] = [:]
    public private(set) var layers: [LayerInfo] = []
    /// EXP-1676: an open Dialog's first height by owner: a lifted Dialog
    /// holds its bottom edge from then on (`LayerStage.origin`, the core's
    /// rule for one it places itself).
    public private(set) var dialogHolds: [String: CGFloat] = [:]
    public private(set) var lists: [String: ListInfo] = [:]
    /// Scroll containers by slot: the core's offsets and content sizes.
    public private(set) var scrolls: [Int: ScrollInfo] = [:]
    /// Round 2: `position: sticky` nodes and pinned List section headers
    /// this pass, by slot: paint the node and its subtree moved by this.
    public private(set) var sticky: [Int: CGSize] = [:]
    /// The host's scroll of the whole surface (`setSurfaceScroll`).
    @ObservationIgnored public internal(set) var surfaceScroll: CGPoint = .zero
    /// The open toasts (the model runs their timers).
    public private(set) var toasts: [ToastInfo] = []
    /// `ltr` | `rtl` (the locale's, unless the author set `direction`).
    public private(set) var direction = "ltr"
    /// The active breakpoint (`sm`…`xl`; nil = base).
    public private(set) var breakpoint: String?
    public private(set) var surfaceSize: CGSize = .zero
    public private(set) var passCount = 0
    public private(set) var stats = PassStats()
    /// Tokens for the generic primitives under the surface's theme.
    public internal(set) var primitiveTokens = PrimitiveTokens.system

    // MARK: interaction (published: views observe these)

    /// The node holding keyboard focus (the model's view of it).
    public internal(set) var focusedId: String?
    /// The last focus move came from the keyboard (`focus-visible`: the ring).
    public internal(set) var keyboardFocus = false
    /// A request to move platform focus (`@FocusState` /
    /// `@AccessibilityFocusState` / a text field's first responder) to a
    /// node: a Form's first invalid field, a `focus` command, a dialog's
    /// initial focus or its return target, a keyboard move. `serial` grows
    /// with every request (the same id twice still fires `onChange`).
    public internal(set) var focusRequest: FocusRequest?
    /// The last `announce` (Form errors, CodeBlock `copied`, a command):
    /// also posted as an `AccessibilityNotification.Announcement`.
    public internal(set) var announcement: Announcement?
    /// A file picker the surface should present (`pickFiles`).
    public internal(set) var filePickRequest: FilePickRequest?
    /// A programmatic scroll a native scroll view should follow
    /// (scrollIntoView, keyboard scrolling), by container slot.
    public internal(set) var scrollJumps: [Int: ScrollJump] = [:]
    /// The Segmented item the arrows moved to (group id → item index).
    public internal(set) var groupFocus: [String: Int] = [:]
    /// The category / slice a Chart's tooltip shows (chart slot → index).
    public internal(set) var chartHover: [Int: Int] = [:]
    /// EXP-1586: the last zoom key routed to a focused ZoomableImage (by
    /// node index; the painter applies each serial once).
    public internal(set) var zoomCommands: [Int: ZoomCommand] = [:]

    /// #EXP-1926 (image-actions.json `pressMenu`): when a long press on a
    /// rendered picture under a host image menu last began; an enclosing
    /// context Menu's long press stands down while it is recent.
    @ObservationIgnored var imagePressClaimedAt: Date?

    /// The host's width (the view's geometry), visible height and card bound.
    @ObservationIgnored public internal(set) var width: CGFloat = 0
    @ObservationIgnored public internal(set) var viewportHeight: CGFloat = 0
    /// While lifted layers are up, the host's height they replaced.
    @ObservationIgnored private var viewportBeforeOverlay: CGFloat?
    /// #VAPP-253: while lifted layers are up, the stage they hang from.
    @ObservationIgnored private var layerViewport: CGSize?
    /// #EXP-1629: the window around the surface, in surface coordinates:
    /// anchored popups fit into it (web, gpui), not into the surface.
    @ObservationIgnored private var popupWindow: CGRect?
    @ObservationIgnored public internal(set) var maxHeight: CGFloat?
    @ObservationIgnored var nodesDirty = true
    @ObservationIgnored var visualsDirty = true
    @ObservationIgnored var layoutNeeded = true
    @ObservationIgnored var inPass = false
    @ObservationIgnored var passDepth = 0
    /// The offsets the native scroll views reported (by container slot).
    @ObservationIgnored var reportedOffsets: [Int: CGPoint] = [:]
    /// VAPP-250: a `position: sticky` node exists, so a reported scroll lays out.
    @ObservationIgnored var hasStickyNodes = false
    @ObservationIgnored var baseTheme: ThemeHandle?
    @ObservationIgnored var appliedSettings: FfiSettings?
    @ObservationIgnored var interaction: [String: InteractionState] = [:]
    @ObservationIgnored var pressedId: String?
    @ObservationIgnored var revisions: [String: Int] = [:]
    /// The components whose painter failed, by id (`paintError`; cleared
    /// per node when its props change or it leaves the surface).
    @ObservationIgnored var paintFailures: [String: PaintFailure] = [:]
    @ObservationIgnored var fields: [String: FieldState] = [:]
    /// Bumped when a Composer draft flips blank / non-blank (observed: the
    /// send button draws disabled while its composer is empty, web's `:disabled`).
    var composerFillTick = 0
    @ObservationIgnored var layerReturn: [String: String] = [:]
    /// #EXP-1629: the option under each open Select's cursor (by owner id).
    @ObservationIgnored var selectCursor: [String: String] = [:]
    /// #EXP-1765: the open `pill` Select popups the POINTER opened that show
    /// no cursor yet (owner ids).
    @ObservationIgnored var selectCursorless: Set<String> = []
    @ObservationIgnored var openLayerKeys: [String] = []
    @ObservationIgnored var justDismissed: String?
    /// #EXP-2460: the Row a long press held, and the trailing Menu it opened
    /// (nil = none): the Button release ending the long press is no press.
    @ObservationIgnored var rowLongPressed: (row: String, menu: String?)?
    /// EXP-1832: what the live reorderable List drag paints
    /// (`list_drag_paint`, refreshed after every `listDrag`).
    public internal(set) var listDragPaints: [FfiListDragPaint] = []
    /// EXP-1832: when the last List drag ended (the release's press is
    /// swallowed).
    @ObservationIgnored var listDragEndedAt: Date?
    @ObservationIgnored var hoverDelay: Task<Void, Never>?
    @ObservationIgnored var hoverCloseTimers: [String: Task<Void, Never>] = [:]
    /// #EXP-1629: a test's clock for the core's `hoverTimer` (a Menu item
    /// preview's waits): set, it hears (owner, ms) instead of a Task sleeping.
    @ObservationIgnored var hoverTimerSink: ((String, Double) -> Void)?
    @ObservationIgnored var toastTimers: [String: ToastTimer] = [:]
    @ObservationIgnored var toastHeld: [String: Set<String>] = [:]
    @ObservationIgnored var copyResets: [String: Task<Void, Never>] = [:]
    /// EXP-1605: the mounted Motions' state-machine drivers, by node id
    /// (a press, pointer down / up reach the machine through the model).
    @ObservationIgnored var motionDrivers: [String: MotionDriver] = [:]
    @ObservationIgnored var focusTrigger: String?
    @ObservationIgnored var pendingDay: (owner: String, iso: String)?
    @ObservationIgnored var focusSerial = 0
    @ObservationIgnored var measureGeneration: UInt64 = 0
    /// The measurer's answers across passes (`MeasureMemo`, VAPP-142).
    @ObservationIgnored let measureMemo = MeasureMemo()
    /// Tests: measure every leaf the core asks about (no memo), the reference the memo is held to.
    @ObservationIgnored var memoizeMeasures = true
    /// The core's visual records converted (VAPP-142: a template's 10,000
    /// items share a handful; `PaintStyle.init` parses colours, shadows
    /// and gradients). Starts over past 4096 distinct records.
    @ObservationIgnored var paintStyles: [FfiVisual: PaintStyle] = [:]
    @ObservationIgnored var unknownReported: Set<String> = []
    @ObservationIgnored var rank: [Int] = []
    @ObservationIgnored var lastKinds: [String: String] = [:]
    /// The built-in string table (with the overrides it was built from) and
    /// the surface-locale formatters (`Model/Locale.swift`).
    @ObservationIgnored var stringTable: [String: String] = [:]
    @ObservationIgnored var stringsKey: String?
    @ObservationIgnored var numberFormatters: [String: NumberFormatter] = [:]
    @ObservationIgnored var dateFormatters: [String: DateFormatter] = [:]
    /// The surface Formatter the core formats through (`FoundationFormatter`).
    @ObservationIgnored public internal(set) var formatter: FoundationFormatter?
    /// Tests and geometry suites: lay out with the core's fixed fake
    /// measure (8 px per character, 20 px lines) instead of TextKit.
    @ObservationIgnored public var fixedMeasure = false
    /// VAPP-105: DEBUG counters of the facade traffic, for the benchmark
    /// suite only. nil (the default, every release path) costs one `if let`
    /// per facade call; a bench sets `SurfaceModel.benchCounters = .init()`
    /// and reads it back. `calls` = host → core calls from THIS file (apply,
    /// setNested, setComponents, setData, layout, nodes, nodesAt, visual,
    /// visuals, textStyle) plus the measure upcalls a layout made; the
    /// interaction entry points in Events.swift (scrollTo, scrollToIndex,
    /// fire) are not counted. `bytesIn` = UTF-8 bytes of the JSON handed to
    /// the core; `bytesOut` = an ESTIMATE of the records read back: a frame
    /// 20 B, a visual change index 4 B, a list record 32 B, a delta index
    /// 4 B, a node its props JSON + 64 B of fixed fields, a visual 96 B, a
    /// text style 48 B.
    @ObservationIgnored public static var benchCounters: BenchCounters?
    /// #EDE-65: the mounted cards of the Embed nodes, by node id (`Model/Embed.swift`).
    @ObservationIgnored var embeds: [String: EmbedMount] = [:]
    /// Conformance: called with every node index a `NodeView` paints.
    @ObservationIgnored var paintProbe: ((Int) -> Void)?
    /// The text field that has focus.
    var focusedField: String?
    /// Slider drags in flight (track id → value).
    var drags: [String: Double] = [:]

    public init(id: String, options: SurfaceOptions = SurfaceOptions(), host: HostPlugin? = nil) throws {
        self.id = id
        self.options = options
        self.host = host ?? NoHost()
        self.theme = options.theme
        self.baseTheme = options.theme
        self.mode = options.mode
        self.settings = options.resolvedSettings
        self.extensions = ExtensionRegistry.shared
        self.surface = try Surface.withTheme(surfaceId: id, catalogId: options.catalogId, theme: options.theme?.theme, mode: options.mode.rawValue)
        surface.setRounding(on: options.rounding)
        // A registered extension the core refuses fails the surface (the
        // host learns why), never a surface silently missing its components.
        for json in extensions.definitions {
            try surface.registerExtension(extensionJson: json)
        }
        primitiveTokens = theme?.primitiveTokens(mode: mode) ?? .system
        applySettings()
    }

    // MARK: - Content

    /// One A2UI server→client message (`updateComponents`, `updateDataModel`…).
    @discardableResult
    public func apply(_ message: JSONValue) throws -> FfiApplyOutcome {
        try apply(json: message.wireJSON)
    }

    @discardableResult
    public func apply(json: String) throws -> FfiApplyOutcome {
        if var c = Self.benchCounters { c.calls += 1; c.bytesIn += json.utf8.count; Self.benchCounters = c }
        let out = try surface.apply(messageJson: json)
        invalidate(structure: out.structureChanged)
        return out
    }

    /// The nested authoring form (fixtures, MCP templates).
    @discardableResult
    public func setNested(json: String) throws -> FfiApplyOutcome {
        if var c = Self.benchCounters { c.calls += 1; c.bytesIn += json.utf8.count; Self.benchCounters = c }
        let out = try surface.setNested(nestedJson: json)
        componentsJSON = "[]"
        paintFailures.removeAll()
        invalidate(structure: true)
        return out
    }

    /// VAPP-240: the flat component list as set, its props still raw (a
    /// `{path}` binding); empty for a nested surface.
    public var components: [JSONValue] { JSONValue.parse(componentsJSON).array ?? [] }
    private var componentsJSON = "[]"

    /// A flat component list.
    @discardableResult
    public func setComponents(json: String) throws -> FfiApplyOutcome {
        if var c = Self.benchCounters { c.calls += 1; c.bytesIn += json.utf8.count; Self.benchCounters = c }
        let out = try surface.setComponents(componentsJson: json)
        componentsJSON = json
        paintFailures.removeAll()
        invalidate(structure: true)
        return out
    }

    /// #VAPP-300: an Express block is still streaming this surface (the host
    /// sets it from the decoder's `open`): a child not streamed yet renders
    /// as nothing; off again, a child still missing is the Unknown
    /// placeholder.
    public func setStreaming(_ on: Bool) {
        if surface.setStreaming(on: on) { invalidate(structure: true) }
    }

    /// Round 4 motion: the exit of ghost `id` ran to its end: it leaves and
    /// layout closes its gap.
    public func finishExit(_ id: String) {
        if surface.finishExit(id: id) { invalidate(structure: true) }
    }

    /// Write at a JSON pointer (nil removes).
    public func setData(path: String, value: JSONValue?) {
        let json = value?.wireJSON
        if var c = Self.benchCounters { c.calls += 1; c.bytesIn += path.utf8.count + (json?.utf8.count ?? 0); Self.benchCounters = c }
        try? surface.setData(path: path, valueJson: json)
        invalidate(structure: false)
    }

    /// A PROGRAMMATIC write at a JSON pointer (nil removes): an action's
    /// `set`. Bumps the core's write epoch, so a bound field adopts it even
    /// while focused (`setData` is a plain data-model update).
    public func assignData(path: String, value: JSONValue?) {
        let json = value?.wireJSON
        if var c = Self.benchCounters { c.calls += 1; c.bytesIn += path.utf8.count + (json?.utf8.count ?? 0); Self.benchCounters = c }
        try? surface.assignData(path: path, valueJson: json)
        invalidate(structure: false)
    }

    /// Round 9 §6.5: a routed value settled (`HostCalls.takeDirty`): bind again.
    func rebind() {
        surface.rebind()
        nodesDirty = true
        invalidate(structure: true)
    }

    public var data: JSONValue { JSONValue.parse(surface.dataJson()) }
    public var issues: [JSONValue] { JSONValue.parse(surface.issuesJson()).array ?? [] }

    public func setTheme(_ theme: ThemeHandle) {
        baseTheme = theme
        surface.setTheme(theme: theme.theme)
        measureGeneration += 1
        visualsDirty = true
        refreshPaintTheme()
        invalidate(structure: true)
    }

    /// #EXP-1781 (`fixtures/forced-states.json`): FORCED interaction states,
    /// a catalogue specimen's `states`: id (a node or a placed part such as
    /// `tabs.tab.1`; a key covers the node and its parts) → `hover` /
    /// `pressed` / `focus`, the whole map, replacing the last. PAINT ONLY:
    /// they join the style resolution (no event, no hover-opened layer, no
    /// focus move, no accessibility change, no press scale, no platform
    /// focus ring). Returns the refused entries (`<id>:<state>`).
    @discardableResult
    public func setForcedStates(_ forced: [String: [String]]) -> [String] {
        let dropped = surface.setForcedStates(forced: forced)
        if forced != forcedStates { forcedStates = forced }
        invalidate(structure: false)
        return dropped
    }

    /// #EXP-1781: the forced states `id` carries (`focus` = `focus` +
    /// `focus-visible`), for a part a painter draws itself (a Segmented
    /// item `<id>.item.<k>`). Reads `forcedStates`, so the painter repaints
    /// when the map changes.
    public func forcedStates(of id: String) -> [String] {
        forcedStates.isEmpty ? [] : surface.forcedStatesOf(id: id)
    }

    /// A fixed light / dark mode (`setModeSetting(.system)` follows the platform).
    public func setMode(_ mode: Mode) {
        var s = settings
        s.mode = mode == .dark ? .dark : .light
        setSettings(s)
    }

    /// Register an extension on THIS surface (the global registry covers
    /// new models; see `ExponentialUI.register`).
    public func register(extension json: String, painters: [String: ExtensionPainter]) throws {
        try surface.registerExtension(extensionJson: json)
        for (kind, painter) in painters { extensions.register(kind: kind, painter: painter) }
        measureGeneration += 1
        invalidate(structure: true)
    }

    /// #VAPP-258: node `index`'s content changed size outside the tree (a
    /// Markdown block image decoded at a size the host did not know):
    /// measure it again.
    /// #VAPP-258: the type scale in force (Dynamic Type or the host's
    /// `fontScale`); the core scales the node text styles by it.
    var textScale: CGFloat { CGFloat(appliedSettings?.fontScale ?? 1) }

    func remeasure(_ index: Int) {
        guard surface.markDirty(index: UInt32(index)) else { return }
        invalidate(structure: false)
    }

    /// Something changed in the core: relayout (a pass follows at once when
    /// the width is known). `structure` = the host replaced content.
    func invalidate(structure: Bool) {
        if structure { visualsDirty = true }
        layoutNeeded = true
        if width > 0 { pass() }
    }

    // MARK: - Viewport

    /// The host's width (from the view's geometry) and visible height
    /// (dialog centring, windowed lists). `maxHeight` bounds a card.
    public func setViewport(width: CGFloat, height: CGFloat, maxHeight: CGFloat? = nil) {
        var height = height
        if viewportBeforeOverlay != nil, height != viewportHeight {
            viewportBeforeOverlay = height
            height = viewportHeight
        }
        let w = max(0, width.rounded(.down))
        if w == self.width, height == viewportHeight, maxHeight == self.maxHeight, !layoutNeeded { return }
        self.width = w
        viewportHeight = height
        self.maxHeight = maxHeight
        layoutNeeded = true
        if w > 0 { pass() }
    }

    /// #VAPP-252: lifted layers are open and the host should show them.
    public var liftedLayersOpen: Bool {
        options.liftsLayers && layers.contains(where: \.modal)
    }

    /// #VAPP-252: lifted layers hang from the window: its height for the
    /// layout while they are up, nil = back to the host's.
    func overlayViewportHeight(_ height: CGFloat?) {
        if let height {
            if viewportBeforeOverlay == nil { viewportBeforeOverlay = viewportHeight }
            viewportHeight = height
        } else {
            guard let before = viewportBeforeOverlay else { return }
            viewportBeforeOverlay = nil
            viewportHeight = before
        }
        layoutNeeded = true
        if width > 0 { pass() }
    }

    /// #VAPP-253: `overlayViewportHeight` with the stage's width too: a top or
    /// bottom sheet spans it (the core's layer viewport), nil = back to the
    /// surface's width and the host's height.
    func overlayViewport(_ size: CGSize?) {
        layerViewport = size
        overlayViewportHeight(size?.height)
    }

    /// #EXP-1629: the window around the surface (surface coordinates; nil =
    /// the surface's own view). Kept for the next pass, which it only forces
    /// while a layer is open (a scroll moves it on every frame).
    func setPopupWindow(_ rect: CGRect?) {
        guard rect != popupWindow else { return }
        popupWindow = rect
        if !layers.isEmpty, width > 0 { pass() }
    }

    // MARK: - The pass

    /// Run one layout pass (the core, the measurer, the caches), then the
    /// bookkeeping that follows a pass: layers (focus in / back), toasts
    /// (timers), field echoes, and the events the core raised on its own.
    public func pass() {
        guard width > 0, !inPass else { return }
        inPass = true
        let t0 = DispatchTime.now().uptimeNanoseconds
        _ = surface.setViewport(width: Float(width), height: Float(viewportHeight), maxHeight: maxHeight.map { Float($0) })
        _ = surface.setLayerViewport(width: Float(layerViewport?.width ?? 0), height: Float(layerViewport?.height ?? 0))
        _ = surface.setPopupBounds(x: Float(popupWindow?.minX ?? 0), y: Float(popupWindow?.minY ?? 0), width: Float(popupWindow?.width ?? 0), height: Float(popupWindow?.height ?? 0))
        var changed = Set<Int>()
        var calls = 0
        var layoutNs: UInt64 = 0
        var tries = 0
        var out: FfiLayout
        var embedSizes: [String: CGSize] = [:]
        while true {
            let kinds = lastKinds
            if fixedMeasure, let fixed = try? surface.layoutFixed(sizesJson: Self.fixedSizesJson(embedSizes), wrap: true) {
                out = fixed
            } else {
                let measurer = SurfaceMeasurer(theme: theme, mode: mode, extensions: extensions, kinds: kinds, generation: measureGeneration, memo: memoizeMeasures ? measureMemo : nil, mediaAllowed: { [unowned self] src in
                    MainActor.assumeIsolated { self.mediaRequest(src) != nil }
                }, markdownBlocks: { [unowned self] text in
                    MainActor.assumeIsolated { MarkdownPainter.painted(text, model: self) }
                }, markdownOptions: host.markdownOptions, viewportHeight: viewportHeight > 0 ? viewportHeight : nil, fontScale: textScale, embedSize: { [unowned self] id, props, wrap in
                    MainActor.assumeIsolated { self.embedSize(id: id, props: props, wrap: wrap) }
                })
                out = surface.layout(measurer: measurer)
                calls += measurer.calls
            }
            layoutNs += out.layoutNs
            if var c = Self.benchCounters {
                c.calls += 1 + calls
                c.bytesOut += out.frames.count * 20 + out.layers.reduce(0) { $0 + $1.frames.count * 20 } + out.visualChanges.count * 4 + out.lists.count * 32 + (out.delta.added.count + out.delta.removed.count + out.delta.changed.count) * 4
                Self.benchCounters = c
            }
            for i in out.visualChanges { changed.insert(Int(i)) }
            for i in out.delta.added { changed.insert(Int(i)) }
            for i in out.delta.changed { changed.insert(Int(i)) }
            if nodes.isEmpty || nodesDirty || out.delta.renumbered {
                readNodes()
                visualsDirty = true
            } else {
                patchNodes(out.delta)
            }
            tries += 1
            // #EDE-65: the fixed measure knows no nested surface: each Embed's
            // card lays out at the frame it got, the pass runs again with it.
            if fixedMeasure, tries < 3 {
                let sizes = fixedEmbedSizes(out)
                if sizes != embedSizes {
                    embedSizes = sizes
                    for id in sizes.keys { if let i = byId[id] { _ = surface.markDirty(index: UInt32(i)) } }
                    continue
                }
            }
            // An extension leaf measured before its kind was known: measure
            // it again now that the slots know it.
            let unknown = fixedMeasure ? [] : nodes.filter { n in !n.removed && n.extensionKind != nil && kinds[n.id] == nil }.map(\.index)
            if unknown.isEmpty || tries >= 3 { break }
            for i in unknown { _ = surface.markDirty(index: UInt32(i)) }
        }
        order = out.frames.map { Int($0.index) }
        var f = [CGRect](repeating: .zero, count: nodes.count)
        for fr in out.frames where Int(fr.index) < f.count { f[Int(fr.index)] = CGRect(fr) }
        for l in out.layers {
            for fr in l.frames where Int(fr.index) < f.count { f[Int(fr.index)] = CGRect(fr) }
        }
        frames = f
        var r = [Int](repeating: Int.max, count: nodes.count)
        var k = 0
        for i in order where i < r.count { r[i] = k; k += 1 }
        for l in out.layers { for fr in l.frames where Int(fr.index) < r.count { r[Int(fr.index)] = k; k += 1 } }
        rank = r
        let newLayers = out.layers.map(LayerInfo.init)
        var ls: [String: ListInfo] = [:]
        for l in out.lists { ls[l.id] = ListInfo(l) }
        if ls != lists { lists = ls }
        var sc: [Int: ScrollInfo] = [:]
        for s in out.scrolls { sc[Int(s.index)] = ScrollInfo(s) }
        if sc != scrolls { scrolls = sc }
        var pins: [Int: CGSize] = [:]
        for p in out.sticky { pins[Int(p.index)] = CGSize(width: CGFloat(p.dx), height: CGFloat(p.dy)) }
        if pins != sticky { sticky = pins }
        publishScrollJumps()
        if out.direction != direction { direction = out.direction }
        if out.breakpoint != breakpoint { breakpoint = out.breakpoint }
        readVisuals(visualsDirty || styles.count != nodes.count ? nil : changed)
        visualsDirty = false
        let size = CGSize(width: CGFloat(out.surfaceWidth), height: CGFloat(out.surfaceHeight))
        if size != surfaceSize { surfaceSize = size }
        stats = PassStats(layoutNs: layoutNs, wallNs: DispatchTime.now().uptimeNanoseconds - t0, upcalls: Int(out.upcalls), measureRounds: Int(out.measureRounds), measureCalls: calls, nodes: nodes.lazy.filter { !$0.removed }.count, restyled: Int(out.restyled), builtNodes: Int(out.builtNodes), rebuilt: out.rebuilt)
        layoutNeeded = false
        passCount += 1
        let newToasts = out.toasts.map(ToastInfo.init)
        if newToasts != toasts { toasts = newToasts }
        if newLayers != layers {
            let before = layers
            layers = newLayers
            layersChanged(from: before)
        } else {
            layersSettled()
        }
        let open = newLayers.filter { $0.modal && $0.position == "centered" && $0.frame.height > 0 }
        var holds = dialogHolds.filter { held in open.contains { $0.owner == held.key } }
        for l in open where holds[l.owner] == nil { holds[l.owner] = l.frame.height }
        if holds != dialogHolds { dialogHolds = holds }
        syncToasts()
        reportUnknowns()
        echoFields()
        inPass = false
        // Bookkeeping above may have changed states (focus into a layer):
        // the core raised events or needs another pass. Bounded.
        passDepth += 1
        defer {
            passDepth -= 1
            if passDepth == 0 { host.afterLayout(surfaceId: id) }
        }
        guard passDepth < 6 else { return }
        let late = surface.takeEvents()
        if !late.isEmpty {
            dispatch(late)
        } else if layoutNeeded {
            pass()
        }
    }

    /// The core moved a scroll offset the native scroll view did not report
    /// (scrollIntoView, the keyboard, clamping): the view should follow.
    private func publishScrollJumps() {
        for (i, s) in scrolls {
            let r = reportedOffsets[i] ?? .zero
            if abs(r.x - s.offset.x) > 0.5 || abs(r.y - s.offset.y) > 0.5 {
                reportedOffsets[i] = s.offset
                focusSerial += 1
                scrollJumps[i] = ScrollJump(offset: s.offset, serial: focusSerial)
            }
        }
    }

    /// Every slot from the core (first pass, a compaction, a host edit).
    private func readNodes() {
        let raw = surface.nodes()
        if var c = Self.benchCounters { c.calls += 1; c.bytesOut += raw.reduce(0) { $0 + $1.propsJson.utf8.count + 64 }; Self.benchCounters = c }
        var list: [NodeInfo] = []
        list.reserveCapacity(raw.count)
        for n in raw { list.append(NodeInfo(n)) }
        // `nodes()[i].index == i`; guard a sparse answer anyway.
        list.sort { $0.index < $1.index }
        nodes = list
        rebuildIndex()
        nodesDirty = false
    }

    /// Apply a pass's node delta: tombstone `removed`, refetch `added` +
    /// `changed` (growing the slot list once).
    private func patchNodes(_ delta: FfiDelta) {
        if delta.added.isEmpty && delta.removed.isEmpty && delta.changed.isEmpty {
            if structureVersion != surface.structureVersion() { structureVersion = surface.structureVersion() }
            return
        }
        var list = nodes
        var fetch = Set(delta.added.map(Int.init))
        fetch.formUnion(delta.changed.map(Int.init))
        let removed = Set(delta.removed.map(Int.init)).subtracting(fetch)
        // A freed slot becomes a tombstone here: the core's answer for it
        // carries nothing the live record did not (VAPP-131: one facade
        // call and every removed row's bytes per scroll step).
        for i in removed where i < list.count && !list[i].removed { list[i] = NodeInfo(tombstoneOf: list[i]) }
        if !fetch.isEmpty {
            let fresh = surface.nodesAt(indices: fetch.sorted().map(UInt32.init))
            if var c = Self.benchCounters { c.calls += 1; c.bytesOut += fresh.reduce(0) { $0 + $1.propsJson.utf8.count + 64 }; Self.benchCounters = c }
            if let maxIndex = fresh.map({ Int($0.index) }).max(), maxIndex >= list.count {
                // New slots past the end: tombstones until fetched (rare gap).
                let missing = (list.count...maxIndex).map(UInt32.init)
                let pad = surface.nodesAt(indices: missing)
                if var c = Self.benchCounters { c.calls += 1; c.bytesOut += pad.reduce(0) { $0 + $1.propsJson.utf8.count + 64 }; Self.benchCounters = c }
                var byIndex: [Int: NodeInfo] = [:]
                for n in pad { byIndex[Int(n.index)] = NodeInfo(n) }
                for i in list.count...maxIndex {
                    guard let n = byIndex[i] else { readNodes(); return }
                    list.append(n)
                }
            }
            for n in fresh where Int(n.index) < list.count { list[Int(n.index)] = NodeInfo(n) }
        }
        nodes = list
        rebuildIndex()
    }

    private func rebuildIndex() {
        var ids: [String: Int] = [:]
        var kinds: [String: String] = [:]
        ids.reserveCapacity(nodes.count)
        for n in nodes where !n.removed {
            ids[n.id] = n.index
            if let k = n.extensionKind { kinds[n.id] = k }
        }
        byId = ids
        lastKinds = kinds
        children = nodes.map(\.children)
        structureVersion = surface.structureVersion()
        pruneFields()
        pruneInteraction()
        prunePaintFailures()
        pruneEmbeds()
    }

    /// The resolved visuals and text styles: every slot (`nil`) or the
    /// changed ones, in ONE `paintAt` per step (VAPP-151: was a `visual`
    /// plus a `textStyle` call per slot); then the inherited text colours.
    private func readVisuals(_ changed: Set<Int>?) {
        var st = styles
        var ts = textStyles
        // Observable reads once, not per slot.
        let ns = nodes
        let family = theme?.sansFamily
        if let changed {
            let slots = changed.filter { $0 < st.count }.sorted()
            let paints = surface.paintAt(indices: slots.map { UInt32($0) })
            countPaint(paints)
            // `paints` is `slots` in order minus the slots without a visual,
            // which paint the default.
            var p = 0
            for i in slots {
                if p < paints.count, Int(paints[p].index) == i {
                    st[i] = paintStyle(paints[p].visual)
                    if ns[i].isLeaf, let t = paints[p].textStyle { ts[i] = TextStyle(t, defaultFamily: family).forPart(owner: ns[i].ownerComponent, part: ns[i].part, id: ns[i].id) } else { ts[i] = nil }
                    p += 1
                } else {
                    st[i] = PaintStyle()
                    ts[i] = nil
                }
            }
        } else {
            // The core resolves a leaf's text style DURING the pass (the
            // recipe's font): read after it, never from pre-pass nodes.
            let paints = surface.paintAt(indices: (0..<ns.count).map { UInt32($0) })
            countPaint(paints)
            st = [PaintStyle](repeating: PaintStyle(), count: ns.count)
            ts = [:]
            for p in paints where Int(p.index) < ns.count {
                let i = Int(p.index)
                st[i] = paintStyle(p.visual)
                if ns[i].isLeaf && !ns[i].removed, let t = p.textStyle { ts[i] = TextStyle(t, defaultFamily: family).forPart(owner: ns[i].ownerComponent, part: ns[i].part, id: ns[i].id) }
            }
        }
        if changed == nil || changed?.isEmpty == false || inks.count != nodes.count {
            styles = st
            hasStickyNodes = st.contains { $0.sticky }
            if ts != textStyles { textStyles = ts }
            computeInks()
        }
    }

    /// One facade call per `paintAt`: 100 bytes a visual, 48 a text style.
    private func countPaint(_ paints: [FfiPaint]) {
        guard var c = Self.benchCounters else { return }
        c.calls += 1
        c.bytesOut += paints.reduce(0) { $0 + 100 + ($1.textStyle == nil ? 0 : 48) }
        Self.benchCounters = c
    }

    private func paintStyle(_ v: FfiVisual) -> PaintStyle {
        if let hit = paintStyles[v] { return hit }
        if paintStyles.count >= 4096 { paintStyles.removeAll(keepingCapacity: true) }
        let style = PaintStyle(v)
        paintStyles[v] = style
        return style
    }

    /// Text colour inheritance in TREE order (slots are not pre-order).
    private func computeInks() {
        let fallback = theme?.ink(mode: mode) ?? (mode == .dark ? Color.white : Color.black)
        var ink = [Color](repeating: fallback, count: nodes.count)
        var roots: [Int] = order.first.map { [$0] } ?? []
        roots += layers.map(\.root)
        // Layer roots are found by the frames; a parentless slot is a root too.
        var stack: [(Int, Color)] = roots.map { ($0, fallback) }
        var seen = Set<Int>()
        while let (i, inherited) = stack.popLast() {
            guard i < nodes.count, seen.insert(i).inserted else { continue }
            let own = styles[safe: i]?.color ?? inherited
            ink[i] = own
            for c in nodes[i].children { stack.append((c, own)) }
        }
        for n in nodes where !seen.contains(n.index) && !n.removed {
            // Not reachable from a painted root this pass (a closed layer's
            // nodes): own colour, else the parent's as computed.
            if let c = styles[safe: n.index]?.color { ink[n.index] = c } else if let p = n.parent, p < ink.count { ink[n.index] = ink[p] }
        }
        inks = ink
    }

    private func reportUnknowns() {
        for n in nodes where !n.removed && n.component == "Unknown" && !unknownReported.contains(n.id) {
            unknownReported.insert(n.id)
            host.onUnknown(component: n.props.str("component").isEmpty ? n.component : n.props.str("component"), catalogId: n.catalogId ?? n.props.str("catalogId"), id: n.id)
        }
    }

    private func pruneInteraction() {
        for id in Array(interaction.keys) where byId[id] == nil && !id.hasSuffix(".layer") {
            interaction[id] = nil
        }
        if let f = focusedId, byId[f] == nil { focusedId = nil }
    }

    // MARK: - Lookups

    public func index(of id: String) -> Int? { byId[id] }

    /// A live node (tombstones answer nil).
    public func node(_ index: Int) -> NodeInfo? {
        guard index >= 0 && index < nodes.count, !nodes[index].removed else { return nil }
        return nodes[index]
    }

    public func node(id: String) -> NodeInfo? { byId[id].flatMap(node) }

    /// The main tree's root slot.
    public var rootIndex: Int? { order.first }

    public func frame(_ index: Int) -> CGRect { index >= 0 && index < frames.count ? frames[index] : .zero }

    public func style(_ index: Int) -> PaintStyle { index >= 0 && index < styles.count ? styles[index] : PaintStyle() }

    public func ink(_ index: Int) -> Color { index >= 0 && index < inks.count ? inks[index] : (theme?.ink(mode: mode) ?? .primary) }

    public func textStyle(_ index: Int) -> TextStyle { textStyles[index] ?? .body }

    /// A node's position in paint (= reading) order: the main tree, then
    /// each layer in stacking order.
    public func paintRank(_ index: Int) -> Int { index >= 0 && index < rank.count ? rank[index] : Int.max }

    /// The `accessibilitySortPriority` that makes VoiceOver read in paint
    /// order (higher reads first).
    public func accessibilityPriority(_ index: Int) -> Double {
        let r = paintRank(index)
        return r == Int.max ? 0 : Double(rank.count - r)
    }

    /// The scroll container at a slot (nil = it does not scroll).
    public func scroll(_ index: Int) -> ScrollInfo? { scrolls[index] }

    /// The owner node of a synthetic part (else the node itself).
    public func owner(of index: Int) -> NodeInfo? {
        guard let n = node(index) else { return nil }
        if let o = n.owner, let oi = byId[o] { return nodes[oi] }
        return n
    }

    public func ownerProps(_ index: Int) -> Props { owner(of: index)?.props ?? [:] }

    /// A part's look under the surface's theme (empty in geometry mode).
    public func part(_ component: String, _ part: String, props: Props, states: [String] = []) -> PartStyle {
        theme?.part(component, part, props: props, states: states, mode: mode) ?? .empty
    }

    public func color(_ name: String) -> Color? { theme?.color(name, mode: mode) }

    public func spacing(_ name: String) -> CGFloat { theme?.spacing(name) ?? GeometrySpacing.value(name) }

    public func control(_ name: String, _ fallback: CGFloat) -> CGFloat { theme?.control(name, fallback) ?? fallback }

    /// The interaction states the painter set on a node (`hover`,
    /// `pressed`, `focus`, `focus-visible`, `dragover`).
    public func states(of id: String) -> [String] { interaction[id]?.states ?? [] }

    /// Does this node show the keyboard focus ring (`focus-visible`,
    /// contract §2: keyboard focus only, never a press)?
    public func focusVisible(_ id: String) -> Bool { interaction[id]?.focusVisible ?? false }

    /// #EDE-301: is this a Row root marked `selected` (its active marker)?
    func rowSelected(_ n: NodeInfo) -> Bool {
        isRowRoot(n) && (n.selected || n.a11y.selected == true || n.props.flag("selected"))
    }

    /// Is a node (or its owner, label parts aside) disabled?
    func isDisabled(_ index: Int) -> Bool {
        guard let n = node(index) else { return true }
        // #EXP-1765: a `loading` Select stays live (its popup shows the
        // skeleton rows while the options load); `loading` freezes the rest.
        if n.disabled || (n.props.flag("loading") && n.component != "Select") { return true }
        if n.part != "label", let o = owner(of: index), o.index != n.index, o.disabled || (o.props.flag("loading") && o.component != "Select") { return true }
        return false
    }

    /// The content height a scrolling container shows (its children's extent).
    public func contentHeight(_ index: Int) -> CGFloat {
        if let n = node(index), let l = lists[n.id], l.windowed, !l.horizontal { return l.contentHeight }
        if let s = scrolls[index] { return s.contentSize.height }
        let origin = frame(index).origin
        return (children[safe: index] ?? []).map { frame($0).maxY - origin.y }.max() ?? 0
    }

    /// The content width a scrolling container shows.
    public func contentWidth(_ index: Int) -> CGFloat {
        // A horizontal windowed list (round 2): the core's content extent is its width.
        if let n = node(index), let l = lists[n.id], l.windowed, l.horizontal { return l.contentHeight }
        if let s = scrolls[index] { return s.contentSize.width }
        let origin = frame(index).origin
        return (children[safe: index] ?? []).map { frame($0).maxX - origin.x }.max() ?? 0
    }
}

/// A request to move platform focus to a node.
public struct FocusRequest: Equatable, Sendable {
    public let id: String
    public let index: Int
    /// From the keyboard (show the ring) or programmatic (a dialog opening,
    /// a failed submit, a command).
    public let keyboard: Bool
    public let serial: Int
}

/// An `announce` for the platform's live region.
public struct Announcement: Equatable, Sendable {
    public let text: String
    /// `polite` | `assertive`.
    public let live: String
    public let serial: Int
}

/// A file picker request (`pickFiles`, a FileUpload drop zone pressed).
public struct FilePickRequest: Equatable, Sendable, Identifiable {
    public var id: String { componentId }
    public let surfaceId: String
    /// The FileUpload's id.
    public let componentId: String
    /// The `accept` prop (MIME types / extensions, comma-separated).
    public let accept: String?
    public let multiple: Bool
}

/// A programmatic scroll of one container (the core moved its offset).
public struct ScrollJump: Equatable, Sendable {
    public let offset: CGPoint
    public let serial: Int
}

extension Array {
    subscript(safe i: Int) -> Element? { i >= 0 && i < count ? self[i] : nil }
}

/// VAPP-105: what crossed the facade while `SurfaceModel.benchCounters`
/// was set (the benchmark suite's `ffiCalls*` / `ffiBytes*` metrics).
public struct BenchCounters: Sendable, Equatable {
    public var calls = 0
    public var bytesIn = 0
    public var bytesOut = 0
    public init() {}
}

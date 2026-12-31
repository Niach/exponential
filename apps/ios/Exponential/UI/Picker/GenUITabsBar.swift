import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI

/// #EXP-2696 (Danny's rule): every app-built tab bar IS THE genUI Tabs. One
/// surface holding one Tabs node; a pick reaches `onSelect` as the option.
///
/// - `fill: false` hugs its labels (the surface lays out wide and is clipped
///   to the Tabs' own frame): a caller wraps it in a horizontal ScrollView
///   where the row may overflow.
/// - `fill: true` spans the width it is given (equal headers).
/// - `variant: .quiet` spans the width it is given too and scrolls itself
///   sideways past it (no caller ScrollView).
///
/// Each tab keeps its accessibility identifier: genUI's own tab elements are
/// hidden from accessibility and an element per tab (label, count, selected
/// trait, identifier, activate = pick) stands over each header, never taking
/// touches, so a UI test's tap lands on the genUI tab under it.
struct GenUITabsBar<Option: Hashable>: View {
    enum Variant: String {
        case pill, strip, quiet
    }

    static var tabsId: String { "tabs" }
    static var changeEvent: String { "tabs.change" }
    /// The picked tab in the surface's data: a bound value follows a
    /// selection the app moves itself after a tap (an unbound one keeps the
    /// tapped tab).
    private static var valuePath: String { "/value" }

    let surfaceId: String
    let options: [Option]
    let selection: Option
    var variant: Variant = .pill
    var fill = false
    let label: (Option) -> String
    var identifier: (Option) -> String? = { _ in nil }
    /// A glyph (an app icon, concept or `agent-<cli>` brand mark).
    var icon: (Option) -> String? = { _ in nil }
    /// The count badge after the label (nil = none).
    var count: (Option) -> Int? = { _ in nil }
    /// A disabled option: picking it is ignored (the selection stays).
    var disabled: (Option) -> Bool = { _ in false }
    let onSelect: (Option) -> Void

    @Environment(AppDependencies.self) private var deps: AppDependencies?
    @Environment(\.accountId) private var accountId
    @State private var box = TabsHandlerBox()
    @State private var model: SurfaceModel?
    @State private var tabsFrame = CGRect(x: 0, y: 0, width: 0, height: 36)
    @State private var tabFrames: [CGRect] = []
    @State private var width: CGFloat = 0

    /// The room a hugging bar lays out in (its labels never wrap).
    private static var hugRoom: CGFloat { 1600 }

    /// The bar takes the width it is given (equal headers, or a quiet row
    /// that scrolls itself), else it hugs its labels.
    private var spans: Bool { fill || variant == .quiet }

    private var layoutWidth: CGFloat { spans ? max(width, 1) : Self.hugRoom }

    private func key(_ index: Int) -> String { "\(index)" }

    private var selectedKey: String {
        options.firstIndex(of: selection).map(key) ?? ""
    }

    private var tree: CardJSON {
        let items: [CardJSON] = options.enumerated().map { index, option in
            var fields: [String: CardJSON] = ["label": .string(label(option)), "value": .string(key(index))]
            if let icon = icon(option) { fields["icon"] = .string(icon) }
            if let count = count(option) { fields["count"] = .number(Double(count)) }
            // genUI `tab.disabled`: muted, refuses presses (the core's state).
            if disabled(option) { fields["disabled"] = .bool(true) }
            return .object(fields)
        }
        var props: [String: CardJSON] = [
            "tabs": .array(items),
            "value": .object(["@path": .string(Self.valuePath)]),
            "variant": .string(variant.rawValue),
        ]
        if fill { props["fill"] = .bool(true) }
        return .object([
            "id": .string("\(surfaceId)_root"),
            "component": .string("Stack"),
            "props": .object([
                "direction": .string(spans ? "vertical" : "horizontal"),
                "align": .string(spans ? "stretch" : "start"),
            ]),
            "children": .array([
                .object([
                    "id": .string(Self.tabsId),
                    "component": .string("Tabs"),
                    "props": .object(props),
                    "on": .object(["change": .object(["event": .object(["name": .string(Self.changeEvent)])])]),
                ]),
            ]),
        ])
    }

    var body: some View {
        // The latest handler, read when an event fires.
        let _ = { box.onPick = pick }()
        let current = tree
        Color.clear
            .frame(width: spans ? nil : tabsFrame.width, height: tabsFrame.height)
            .frame(maxWidth: spans ? .infinity : nil)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .overlay(alignment: .topLeading) {
                if let model {
                    ExponentialSurface(model: model)
                        .tabTextSize(narrow: fill && options.count > 2)
                        .frame(width: layoutWidth)
                        .offset(x: -tabsFrame.minX, y: -tabsFrame.minY)
                        .onChange(of: model.passCount, initial: true) { measure(model) }
                        .accessibilityHidden(true)
                }
            }
            .clipped()
            .overlay(alignment: .topLeading) { tabElements }
            // A spanning bar waits for its width: a first layout in too little
            // room would leave a quiet row scrolled.
            .onChange(of: width, initial: true) { _, now in
                if !spans || now > 0 { build(current) }
            }
            .onChange(of: current) { _, next in _ = try? model?.setNested(json: next.compactString) }
            .onChange(of: selectedKey) { _, _ in model.map(showSelection) }
    }

    /// One accessibility element per tab, over its header.
    private var tabElements: some View {
        ZStack(alignment: .topLeading) {
            ForEach(Array(zip(options.indices, tabFrames)), id: \.0) { index, frame in
                let option = options[index]
                let spoken = count(option).map { "\(label(option)) \($0)" } ?? label(option)
                Color.clear
                    .frame(width: frame.width, height: frame.height)
                    .contentShape(Rectangle())
                    .accessibilityElement()
                    .accessibilityLabel(Text(spoken))
                    .accessibilityAddTraits(option == selection ? [.isButton, .isSelected] : .isButton)
                    .accessibilityIdentifier(identifier(option) ?? "")
                    .accessibilityAction { pick(key(index)) }
                    .offset(x: frame.minX - tabsFrame.minX, y: frame.minY - tabsFrame.minY)
            }
        }
        .allowsHitTesting(false)
    }

    private func pick(_ raw: String) {
        guard let index = Int(raw), options.indices.contains(index) else { return }
        let option = options[index]
        if disabled(option) {
            // The Tabs moved its own value: put the selection back.
            model.map(showSelection)
            return
        }
        if option != selection { onSelect(option) }
    }

    private func showSelection(_ model: SurfaceModel) {
        model.setData(path: Self.valuePath, value: .string(selectedKey))
    }

    private func measure(_ model: SurfaceModel) {
        guard let index = model.index(of: Self.tabsId) else { return }
        let frame = model.frame(index)
        if frame.width > 0, frame.height > 0, frame != tabsFrame { tabsFrame = frame }
        let parts = model.nodes.filter { !$0.hidden && $0.owner == Self.tabsId && $0.ownerComponent == "Tabs" }
        // A quiet row scrolls: its headers sit at their unscrolled frames.
        let scrolled = parts.first { $0.part == "list" }.flatMap { model.scroll($0.index)?.offset.x } ?? 0
        let tabs = parts
            .filter { $0.part == "tab" }
            .sorted { $0.index < $1.index }
            .map { model.frame($0.index).offsetBy(dx: -scrolled, dy: 0) }
        if tabs != tabFrames { tabFrames = tabs }
    }

    private func build(_ tree: CardJSON) {
        guard model == nil else { return }
        let target = box
        let host = SelectSurfaceHost(
            baseURL: deps.flatMap { $0.auth.instanceBaseURL(forAccountId: accountId) },
            accountId: accountId,
            httpClient: deps?.httpClient
        ) { event in
            guard event.name == Self.changeEvent, let value = event.payload?.object?["value"], !value.isNull else { return }
            target.onPick(value.displayText)
        }
        let options = SurfaceOptions(theme: ThemeHandle.builtin("exponential"), mode: .dark)
        guard let next = try? SurfaceModel(id: surfaceId, options: options, host: host) else { return }
        showSelection(next)
        _ = try? next.setNested(json: tree.compactString)
        model = next
    }
}

extension View {
    /// #EXP-3011: genUI's tabs have a fixed height, so their labels grow with
    /// the text size only as far as a line still fits in it. `narrow`: tabs
    /// sharing a phone's width in three or more keep their size, a larger
    /// label would be cut short.
    func tabTextSize(narrow: Bool = false) -> some View {
        dynamicTypeSize(...(narrow ? DynamicTypeSize.large : .xxxLarge))
    }
}

/// The latest pick handler, read when the Tabs fire.
@MainActor
private final class TabsHandlerBox {
    var onPick: (String) -> Void = { _ in }
}

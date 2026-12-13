import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI
import UIKit

/// #EXP-2625 / #EXP-2628: THE genUI Select host every iOS picker mounts (the
/// ScopePicker, Status, Priority, Estimate): a genUI surface holding one
/// Select node (`selectId`) whose `change {value}` reaches `onChange` as the
/// raw value (a multiple's comma list). The trigger shows at its own size
/// (the surface lays out at `layoutWidth`, clipped to the trigger's frame)
/// or not at all (`hideTrigger`: a host-drawn trigger or a menu item drives
/// `open`); the popup (the phone's bottom sheet, its `title`) is lifted over
/// the window in a clear cover.
struct GenUISelectSurface: View {
    static let selectId = "select"
    static let changeEvent = "select.change"
    /// The width the surface lays its row out in (the trigger hugs its
    /// label, truncating past it).
    static let defaultLayoutWidth: CGFloat = 320

    /// The surface's id (one per kind of pick).
    var surfaceId = "select"
    /// #EXP-2696: the room the trigger may take (a bottom row's value
    /// ellipsizes past it); the surface lays its row out at this width.
    var layoutWidth: CGFloat = Self.defaultLayoutWidth
    let tree: CardJSON
    let open: Binding<Bool>?
    let hideTrigger: Bool
    let onDismiss: (() -> Void)?
    let onChange: (String) -> Void

    @Environment(AppDependencies.self) private var deps: AppDependencies?
    @Environment(\.accountId) private var accountId
    @State private var box = SelectHandlerBox()
    @State private var model: SurfaceModel?
    @State private var triggerSize = CGSize(width: 0, height: 28)
    @State private var coverShown = false
    @State private var wasOpen = false

    private var layersOpen: Bool { model?.liftedLayersOpen ?? false }

    var body: some View {
        // The latest handler, read when an event fires.
        let _ = { box.onChange = onChange }()
        Color.clear
            .frame(width: hideTrigger ? 0 : triggerSize.width, height: hideTrigger ? 0 : triggerSize.height)
            .overlay(alignment: .topLeading) {
                if let model {
                    ExponentialSurface(model: model)
                        .frame(width: layoutWidth)
                        .onChange(of: model.passCount, initial: true) { measure(model) }
                }
            }
            .clipped()
            .opacity(hideTrigger ? 0 : 1)
            .task { build() }
            .onChange(of: tree) { _, next in _ = try? model?.setNested(json: next.compactString) }
            .onChange(of: open?.wrappedValue ?? false, initial: true) { _, wanted in
                guard wanted, let model, !layersOpen else { return }
                model.setOpen(Self.selectId, true)
            }
            .onChange(of: layersOpen) { _, isOpen in
                if isOpen {
                    wasOpen = true
                    setCover(true)
                    return
                }
                // The cover stays for the layers' exit.
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(140))
                    guard !layersOpen else { return }
                    setCover(false)
                    guard wasOpen else { return }
                    wasOpen = false
                    if open?.wrappedValue == true { open?.wrappedValue = false }
                    onDismiss?()
                }
            }
            .fullScreenCover(isPresented: Binding(get: { coverShown }, set: { setCover($0) })) {
                Group {
                    if let model { ExponentialSurfaceLayers(model: model) }
                }
                .presentationBackground(.clear)
            }
            .transaction(value: coverShown) { $0.disablesAnimations = true }
    }

    private func setCover(_ value: Bool) {
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) { coverShown = value }
    }

    private func measure(_ model: SurfaceModel) {
        guard let index = model.index(of: Self.selectId) else { return }
        let size = model.frame(index).size
        if size.width > 0, size.height > 0, size != triggerSize { triggerSize = size }
    }

    private func build() {
        guard model == nil else { return }
        let target = box
        let host = SelectSurfaceHost(
            baseURL: deps.flatMap { $0.auth.instanceBaseURL(forAccountId: accountId) },
            accountId: accountId,
            httpClient: deps?.httpClient
        ) { event in
            guard event.name == Self.changeEvent, let value = event.payload?.object?["value"] else { return }
            // A multiple Select's value: the comma list (or the toggled set).
            let raw = value.array.map { $0.map(\.displayText).joined(separator: ",") } ?? (value.isNull ? "" : value.displayText)
            target.onChange(raw)
        }
        var options = SurfaceOptions(theme: ThemeHandle.builtin("exponential"), mode: .dark)
        options.liftsLayers = true
        guard let next = try? SurfaceModel(id: surfaceId, options: options, host: host) else { return }
        _ = try? next.setNested(json: tree.compactString)
        model = next
        if open?.wrappedValue == true { next.setOpen(Self.selectId, true) }
    }
}

/// The latest change handler, read when the Select fires.
@MainActor
private final class SelectHandlerBox {
    var onChange: (String) -> Void = { _ in }
}

/// The Select's (and `GenUITabsBar`'s) host: the app's icons, the change event, team
/// pictures (`/api/attachments/*` with the account's auth, else https).
@MainActor
final class SelectSurfaceHost: HostPlugin {
    let baseURL: URL?
    let accountId: String
    let httpClient: HTTPClient?
    let actions: (SurfaceActionEvent) -> Void

    init(baseURL: URL?, accountId: String, httpClient: HTTPClient?, actions: @escaping (SurfaceActionEvent) -> Void) {
        self.baseURL = baseURL
        self.accountId = accountId
        self.httpClient = httpClient
        self.actions = actions
    }

    private var base: String? {
        baseURL.map { $0.absoluteString.hasSuffix("/") ? String($0.absoluteString.dropLast()) : $0.absoluteString }
    }

    func icon(_ name: String, size: CGFloat) -> AnyView? {
        // #EXP-2696: a login's brand mark (`agent-<cli>`, the bottom row's
        // account values).
        if name.hasPrefix("agent-"), let mark = AgentBrandMark.image(String(name.dropFirst(6))) {
            return AnyView(mark.resizable().scaledToFit().frame(width: size, height: size))
        }
        guard let resolved = AppIcons.conceptOrName(name) else { return nil }
        return AnyView(AppIcon(resolved, size: size))
    }

    func onAction(_ event: SurfaceActionEvent) { actions(event) }

    var mediaOptions: MediaOptions? {
        MediaOptions(
            baseUrl: base,
            schemes: ["https"] + (baseURL?.scheme == "http" ? ["http"] : []),
            allowPrivate: baseURL?.host().map { [$0] }
        )
    }

    func mediaRequest(_ src: String) -> URLRequest? {
        if let base, let httpClient, src.hasPrefix("/api/attachments/") || src.hasPrefix("\(base)/api/attachments/") {
            guard let url = URL(string: src.hasPrefix("/") ? base + src : src) else { return nil }
            return httpClient.request(url, accountId: accountId, contentType: nil)
        }
        guard src.lowercased().hasPrefix("https://") else { return nil }
        return policyMediaRequest(src, options: MediaOptions(schemes: ["https"]))
    }
}

/// #EXP-2628 (`issue-property-select.json`): an issue's Status, Priority or
/// Estimate pick IS THE genUI Select, mounted from the props
/// `IssuePropertySelect` builds; `onChange` gets the picked value as is
/// (estimate: map it through `IssuePropertySelect.estimateChange`). Every
/// iOS host opens it from its own chip, row or menu item (`open`, the
/// trigger hidden) or lets it draw its own trigger.
struct PropertySelectControl: View {
    let props: CardJSON
    var open: Binding<Bool>? = nil
    var hideTrigger = false
    var disabled = false
    /// #EXP-2696: the trigger's variant (nil = the props' own) and room.
    var triggerVariant: String? = nil
    var layoutWidth: CGFloat = GenUISelectSurface.defaultLayoutWidth
    var onDismiss: (() -> Void)? = nil
    let onChange: (String) -> Void

    private var tree: CardJSON {
        var fields = props.objectValue ?? [:]
        if disabled { fields["disabled"] = .bool(true) }
        if let triggerVariant { fields["triggerVariant"] = .string(triggerVariant) }
        return .object([
            "id": .string("property_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([
                .object([
                    "id": .string(GenUISelectSurface.selectId),
                    "component": .string("Select"),
                    "props": .object(fields),
                    "on": .object(["change": .object(["event": .object(["name": .string(GenUISelectSurface.changeEvent)])])]),
                ]),
            ]),
        ])
    }

    var body: some View {
        GenUISelectSurface(
            surfaceId: "property-select",
            layoutWidth: layoutWidth,
            tree: tree,
            open: open,
            hideTrigger: hideTrigger,
            onDismiss: onDismiss,
            onChange: onChange
        )
    }
}

import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI
import UIKit

/// #EXP-2249 / #EXP-2263 (scope-picker.json): THE ScopePicker on iOS, the
/// one control every place a team or a team › board is picked (the
/// composer's controls row, the New issue page, Move to board). #EXP-2625
/// (`select`): its popup IS the genUI Select ×4, never a hand-built list:
/// ONE genUI surface holds the Select node `ScopePicker.selectProps` builds
/// (team pictures as `image`, else initials; multi = `presets` + the
/// `countLabel`), and the Select's `change {value}` maps through
/// `ScopePicker.selectChange` to `onPick`. The core paints the trigger, the
/// search past 8 options and the phone's bottom sheet (Done on a multi);
/// the sheet is lifted over the window (`ExponentialSurfaceLayers` in a
/// clear cover). #EXP-2275: each bump of `flash` (a live cue moved the pick)
/// paints the trigger `primary` for `ScopePicker.flashMs` and announces the
/// reason to VoiceOver. The resolved default's reason hint (`Last used`) is
/// the picked option's muted description in the popup (`select` REASON),
/// read with that row.
public struct ScopePickerControl: View {
    public let world: ScopePicker.World
    public let mode: ScopePicker.Mode
    /// The Assistant's (and an existing plain chat's) checkboxes.
    public let multi: Bool
    public let value: ScopePicker.Value
    /// The resolved default's reason while its pick is on show (nil = a hand
    /// pick): its hint is the picked option's description.
    public let reason: String?
    /// The teams' images (`teams.icon_url`).
    public let teamIcons: [String: String]
    /// Multi: the team that always stays checked (a plain root's own).
    public let lockedTeamId: String?
    /// Multi: the `Only {team}` preset's team; nil = disabled.
    public let currentTeamId: String?
    public let disabled: Bool
    /// Counts the cues that moved the pick: each makes the trigger flash.
    public let flash: Int
    /// A trigger mounted mid-flash (its host rebuilt it) flashes until then.
    public let flashUntil: Date?
    /// Host-driven: true opens the Select's popup; it closing sets false.
    public let open: Binding<Bool>?
    public let hideTrigger: Bool
    /// The popup finished closing (a host-driven picker promotes its pick).
    public let onDismiss: (() -> Void)?
    /// Single: the picked {teamId, boardId}; multi: `teamIds` in sidebar
    /// order (every team = nil).
    public let onPick: (ScopePicker.Value) -> Void

    @State private var flashing = false
    @State private var flashSeen: Int?

    public init(
        world: ScopePicker.World,
        mode: ScopePicker.Mode,
        multi: Bool = false,
        value: ScopePicker.Value,
        reason: String? = nil,
        teamIcons: [String: String] = [:],
        lockedTeamId: String? = nil,
        currentTeamId: String? = nil,
        disabled: Bool = false,
        flash: Int = 0,
        flashUntil: Date? = nil,
        open: Binding<Bool>? = nil,
        hideTrigger: Bool = false,
        onDismiss: (() -> Void)? = nil,
        onPick: @escaping (ScopePicker.Value) -> Void
    ) {
        self.world = world
        self.mode = mode
        self.multi = multi
        self.value = value
        self.reason = reason
        self.teamIcons = teamIcons
        self.lockedTeamId = lockedTeamId
        self.currentTeamId = currentTeamId
        self.disabled = disabled
        self.flash = flash
        self.flashUntil = flashUntil
        self.open = open
        self.hideTrigger = hideTrigger
        self.onDismiss = onDismiss
        self.onPick = onPick
    }

    private var hint: String? { reason.flatMap { ScopePicker.reasonHints[$0] ?? nil } }

    public var label: String { ScopePicker.pillLabel(world: world, mode: mode, value: value, multi: multi) }

    /// The trigger's accessibility label: multi = the checked teams' names.
    private var spokenLabel: String {
        multi ? ScopePicker.multiNames(teams: world.teams, teamIds: value.teamIds).joined(separator: ", ") : label
    }

    /// The surface's tree: the Select alone, start-aligned in a row so its
    /// trigger keeps its own width.
    private var tree: CardJSON {
        var props = ScopePicker.selectProps(
            world: world, mode: mode, multi: multi, value: value, current: currentTeamId, images: teamIcons, reason: reason
        ).objectValue ?? [:]
        if disabled { props["disabled"] = .bool(true) }
        var select: [String: CardJSON] = [
            "id": .string(ScopeSelectSurface.selectId),
            "component": .string("Select"),
            "props": .object(props),
            "on": .object(["change": .object(["event": .object(["name": .string(ScopeSelectSurface.changeEvent)])])]),
        ]
        if flashing {
            select["style"] = .object([
                "backgroundColor": .string("$color.primary"),
                "color": .string("$color.primaryForeground"),
                "borderRadius": .number(999),
            ])
        }
        return .object([
            "id": .string("scope_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([.object(select)]),
        ])
    }

    public var body: some View {
        ScopeSelectSurface(
            tree: tree,
            open: open,
            hideTrigger: hideTrigger,
            onDismiss: onDismiss,
            onChange: change
        )
        .accessibilityElement(children: .contain)
        .accessibilityLabel(spokenLabel)
        // The fixture's test id on the trigger.
        .accessibilityIdentifier(ScopePicker.TestIds.pill)
        .task(id: flash) {
            // A trigger mounting on a count flashes only for what is left of
            // a flash its host started; else only a change does.
            var duration = Double(ScopePicker.flashMs) / 1000
            if let seen = flashSeen {
                guard flash != seen else { flashing = false; return }
            } else {
                let left = flashUntil?.timeIntervalSinceNow ?? 0
                guard left > 0 else { flashSeen = flash; return }
                duration = left
            }
            flashSeen = flash
            flashing = true
            if let hint { UIAccessibility.post(notification: .announcement, argument: "\(label), \(hint)") }
            try? await Task.sleep(for: .seconds(duration))
            flashing = false
        }
    }

    private func change(_ raw: String) {
        let next = ScopePicker.selectChange(world: world, mode: mode, multi: multi, value: raw, locked: lockedTeamId)
        if multi {
            if next.teamIds != value.teamIds { onPick(next) }
        } else if next.teamId != nil, next != value {
            onPick(next)
        }
    }
}

/// The scope Select's genUI surface: the trigger at its own size (the
/// surface lays out at `layoutWidth`, clipped to the trigger's frame), the
/// popup lifted over the window in a clear cover.
private struct ScopeSelectSurface: View {
    static let selectId = "scope"
    static let changeEvent = "scope.change"
    /// The width the surface lays its row out in (the trigger hugs its
    /// label, truncating past it).
    static let layoutWidth: CGFloat = 320

    let tree: CardJSON
    let open: Binding<Bool>?
    let hideTrigger: Bool
    let onDismiss: (() -> Void)?
    let onChange: (String) -> Void

    @Environment(AppDependencies.self) private var deps: AppDependencies?
    @Environment(\.accountId) private var accountId
    @State private var box = ScopeSelectBox()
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
                        .frame(width: Self.layoutWidth)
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
        let host = ScopeSelectHost(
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
        guard let next = try? SurfaceModel(id: "scope-select", options: options, host: host) else { return }
        _ = try? next.setNested(json: tree.compactString)
        model = next
        if open?.wrappedValue == true { next.setOpen(Self.selectId, true) }
    }
}

/// The latest change handler, read when the Select fires.
@MainActor
private final class ScopeSelectBox {
    var onChange: (String) -> Void = { _ in }
}

/// The scope Select's host: the app's icons, the change event, team
/// pictures (`/api/attachments/*` with the account's auth, else https).
@MainActor
private final class ScopeSelectHost: HostPlugin {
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

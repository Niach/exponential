import ExpCore
import ExpUI
import ExponentialUI
import SwiftUI

/// #EXP-2668 (composer-context-row.json): the composer's CONTEXT ROW, a quiet
/// line UNDER the card. WHERE the message goes on the left (`start`: THE scope
/// pill, or the agent's team read-only), WHERE it runs on the right (the
/// device, then the login). Every value is THE genUI Select with the `subtle`
/// trigger; a value the composer cannot change is the same Select `readOnly`
/// (`ComposerContextRow.contextRow` says which). The team keeps its label,
/// the right values ellipsize; each trigger's hit box is 44pt tall.
struct ComposerContextRowView: View {
    let row: ComposerContextRow.Row
    /// `start == .teams`: THE scope pill (its trigger turned subtle here).
    var scope: ComposerScopePill?
    /// `start == .teamRead`: the agent's team.
    var team: Team?
    let device: DeviceValue
    let account: AccountValue

    struct Team {
        let id: String
        let name: String
        var iconUrl: String?
    }

    /// The device value: THE device picker's rows (pick / move), or what
    /// it reads (read).
    struct DeviceValue {
        var rows: [DevicePickerDevice] = []
        var current: String?
        /// The read-only text (nil = the fixture's `noDevice`).
        var label: String?
        /// The read-only glyph (an app icon name).
        var icon: String?
        var disabled = false
        var onPick: (String) -> Void = { _ in }
    }

    /// The login value: THE account picker's logins (pick / switch: the
    /// refused ones disabled), or what it reads (read).
    struct AccountValue {
        var options: [AccountOption] = []
        /// The current option's `AccountOption.key`.
        var current: String?
        var disabledKeys: Set<String> = []
        /// The read-only text (nil = `placeholder`).
        var label: String?
        /// The read-only brand (`agent-<cli>`).
        var agent: String?
        /// What reads when no login is known (the CLI's name for one).
        var placeholder = ComposerContextRow.Copy.chooseAccount
        var disabled = false
        var onPick: (String) -> Void = { _ in }
    }

    @State private var width: CGFloat = 0
    @State private var startWidth: CGFloat = 0
    @State private var openStart = false
    @State private var openDevice = false
    @State private var openAccount = false

    /// Fixture LAYOUT: one line, `gap` between the halves.
    private static let gap: CGFloat = 8
    private static let hitHeight: CGFloat = 44

    /// The room each right value may take before it ellipsizes.
    private var valueWidth: CGFloat {
        guard width > 0 else { return 160 }
        return max(64, (width - startWidth - Self.gap * 2) / 2)
    }

    var body: some View {
        HStack(spacing: Self.gap) {
            start
                .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { startWidth = $0 }
            Spacer(minLength: 0)
            hit($openDevice, enabled: row.device != .read) { deviceSelect }
                .accessibilityIdentifier(ComposerContextRow.TestIds.device)
            hit($openAccount, enabled: row.account != .read) { accountSelect }
                .accessibilityIdentifier(ComposerContextRow.TestIds.account)
        }
        .frame(maxWidth: .infinity)
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { width = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(ComposerContextRow.TestIds.row)
    }

    // MARK: - Start

    @ViewBuilder private var start: some View {
        switch row.start {
        case .teams?:
            if let scope {
                hit($openStart, enabled: !scope.disabled) { scope.inContextRow(open: $openStart) }
                    .accessibilityIdentifier(ComposerContextRow.TestIds.start)
            }
        case .teamRead?:
            if let team {
                ContextSelect(
                    surfaceId: "context-team",
                    props: Self.props(
                        title: ComposerContextRow.Copy.teamTitle,
                        options: [Self.option(label: team.name, value: team.id, image: team.iconUrl ?? "")],
                        value: team.id,
                        placeholder: team.name,
                        readOnly: true
                    ),
                    layoutWidth: max(width, 120),
                    open: nil
                )
                .frame(minHeight: Self.hitHeight)
                .accessibilityIdentifier(ComposerContextRow.TestIds.start)
            }
        case nil:
            EmptyView()
        }
    }

    // MARK: - Device · account

    private var deviceSelect: some View {
        let read = row.device == .read
        let options: [CardJSON] = read
            ? [Self.option(label: device.label ?? ComposerContextRow.Copy.noDevice, value: device.current ?? "", icon: device.icon)]
            : device.rows.map { row in
                Self.option(
                    label: row.name, value: row.id, icon: row.icon, hint: row.description, disabled: row.disabled
                )
            }
        return ContextSelect(
            surfaceId: "context-device",
            props: Self.props(
                title: ComposerContextRow.Copy.deviceTitle,
                options: read && device.label == nil ? [] : options,
                value: device.current ?? "",
                placeholder: read ? ComposerContextRow.Copy.noDevice
                    : device.rows.isEmpty ? ComposerContextRow.Copy.noDevice : ComposerContextRow.Copy.chooseDevice,
                readOnly: read,
                disabled: !read && (device.disabled || device.rows.isEmpty)
            ),
            layoutWidth: valueWidth,
            open: $openDevice
        ) { picked in
            if !picked.isEmpty, picked != device.current { device.onPick(picked) }
        }
    }

    private var accountSelect: some View {
        let read = row.account == .read
        let options: [CardJSON] = read
            ? account.label.map { [Self.option(label: $0, value: account.current ?? "read", icon: account.agent.map { "agent-\($0)" })] } ?? []
            : account.options.map { option in
                Self.option(
                    label: option.email, value: option.key, icon: "agent-\(option.agent)",
                    disabled: account.disabledKeys.contains(option.key)
                )
            }
        return ContextSelect(
            surfaceId: "context-account",
            props: Self.props(
                title: ComposerContextRow.Copy.accountTitle,
                options: options,
                value: read ? (account.label == nil ? "" : account.current ?? "read") : account.current ?? "",
                placeholder: account.placeholder,
                readOnly: read,
                disabled: !read && (account.disabled || account.options.isEmpty)
            ),
            layoutWidth: valueWidth,
            open: $openAccount
        ) { picked in
            if !picked.isEmpty, picked != account.current { account.onPick(picked) }
        }
    }

    /// A trigger's 44pt hit box: a tap beside the (smaller) trigger opens it.
    private func hit<Content: View>(
        _ open: Binding<Bool>, enabled: Bool, @ViewBuilder content: () -> Content
    ) -> some View {
        content()
            .frame(minHeight: Self.hitHeight)
            .contentShape(Rectangle())
            .onTapGesture { if enabled { open.wrappedValue = true } }
    }

    // MARK: - Select props

    static func option(
        label: String, value: String, icon: String? = nil, image: String? = nil, hint: String? = nil, disabled: Bool = false
    ) -> CardJSON {
        var option: [String: CardJSON] = ["label": .string(label), "value": .string(value)]
        if let icon { option["icon"] = .string(icon) }
        if let image { option["image"] = .string(image) }
        if let hint, !hint.isEmpty { option["hint"] = .string(hint) }
        if disabled { option["disabled"] = .bool(true) }
        return .object(option)
    }

    static func props(
        title: String, options: [CardJSON], value: String, placeholder: String, readOnly: Bool, disabled: Bool = false
    ) -> CardJSON {
        var props: [String: CardJSON] = [
            "triggerVariant": .string("subtle"),
            "name": .string(title.lowercased()),
            "label": .string(title),
            "title": .string(title),
            "placeholder": .string(placeholder),
            "options": .array(options),
            "value": .string(value),
        ]
        if options.count > ComposerContextRow.searchFrom { props["searchable"] = .bool(true) }
        if readOnly { props["readOnly"] = .bool(true) }
        if disabled { props["disabled"] = .bool(true) }
        return .object(props)
    }
}

/// One context-row value: THE genUI Select (`GenUISelectSurface`) mounted
/// from `props`, its trigger hugging its text up to `layoutWidth`.
private struct ContextSelect: View {
    let surfaceId: String
    let props: CardJSON
    let layoutWidth: CGFloat
    let open: Binding<Bool>?
    var onChange: (String) -> Void = { _ in }

    private var tree: CardJSON {
        .object([
            "id": .string("\(surfaceId)_root"),
            "component": .string("Stack"),
            "props": .object(["direction": .string("horizontal"), "align": .string("center")]),
            "children": .array([
                .object([
                    "id": .string(GenUISelectSurface.selectId),
                    "component": .string("Select"),
                    "props": props,
                    "on": .object(["change": .object(["event": .object(["name": .string(GenUISelectSurface.changeEvent)])])]),
                ]),
            ]),
        ])
    }

    var body: some View {
        GenUISelectSurface(
            surfaceId: surfaceId,
            layoutWidth: layoutWidth,
            tree: tree,
            open: open,
            hideTrigger: false,
            onDismiss: nil,
            onChange: onChange
        )
    }
}
